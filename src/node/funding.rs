//! Optional evidence, local to this node. A missing attachment, cache
//! eviction or failed check never changes consensus or the halt state.
use super::*;
use crate::codec::{Decode, Reader};
use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId};
use crate::transaction::FundingProof;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FundingMode {
    Off,
    Relay,
    Miner,
}

impl Encode for FundingMode {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Self::Off => 0,
            Self::Relay => 1,
            Self::Miner => 3,
        });
    }
}

impl Decode for FundingMode {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Off),
            1 => Ok(Self::Relay),
            3 => Ok(Self::Miner),
            _ => Err(Error("unknown funding capability")),
        }
    }
}

pub(super) struct Checked {
    proof: FundingProof,
    outputs: u32,
}

#[derive(Default)]
pub(super) struct FundingCache {
    records: BTreeSet<OutputId>,
    confirmed: BTreeMap<Hash, (u64, FundingProof)>,
}

const MAX_PENDING: usize = 32;
const MAX_CONFIRMED: usize = 1024;
const MAX_CACHE_BYTES: usize = 48 * 1024 * 1024;

impl FundingCache {
    fn retain_history(&mut self, height: u64, ancestor: u64, replaced: bool) {
        use crate::protocol::{distance, first_retained};
        let first = first_retained(height);
        if !replaced && first == first_retained(ancestor) {
            return;
        }
        // Compare ages from the new tip. An extension may already have
        // confirmed a payment at the cut. A reorg invalidates the suffix.
        let oldest = height.saturating_sub(first);
        let newest = if replaced {
            distance(ancestor, height).unwrap_or(u64::MAX)
        } else {
            0
        };
        let retained = |h| distance(h, height).is_some_and(|age| (newest..=oldest).contains(&age));
        self.records.retain(|id| retained(id.height));
        self.confirmed.retain(|_, (h, _)| retained(*h));
    }

    fn confirm(&mut self, height: u64, first: u32, id: Hash, checked: Checked) {
        self.confirmed.remove(&id);
        let mut bytes = self
            .confirmed
            .values()
            .map(|(_, p)| p.as_bytes().len())
            .sum::<usize>();
        while self.confirmed.len() >= MAX_CONFIRMED
            || bytes + checked.proof.as_bytes().len() > MAX_CACHE_BYTES
        {
            let oldest = self
                .confirmed
                .iter()
                .min_by_key(|(_, (h, _))| *h)
                .map(|(id, _)| *id)
                .unwrap();
            bytes -= self.confirmed.remove(&oldest).unwrap().1.as_bytes().len();
        }
        self.confirmed.insert(id, (height, checked.proof));
        for index in first..first + checked.outputs {
            self.records.insert(OutputId { height, index });
        }
    }
}

impl Node {
    pub fn funding_mode(&self) -> FundingMode {
        self.funding_mode
    }

    pub fn set_funding_mode(&mut self, mode: FundingMode) {
        self.funding_mode = mode;
        if mode == FundingMode::Off {
            self.funding = Default::default();
            for pool in &mut self.pools {
                for p in pool.entries.values_mut() {
                    p.funding = None;
                }
            }
        }
    }

    pub(crate) fn funding_records(&self, strand: Strand) -> Result<&BTreeSet<OutputId>> {
        require(
            self.funding_mode != FundingMode::Off,
            "funding verification disabled",
        )?;
        Ok(&self.funding[strand.index()].records)
    }

    pub fn check_funding(&self, tx: &Transaction, proof: &FundingProof) -> Result<()> {
        self.funding_records(tx.strand())?;
        let chain = self.ledger(tx.strand());
        chain.validate_transaction(tx)?;
        proof.verify(chain, tx)
    }

    pub fn submit_funded(
        &mut self,
        tx: Transaction,
        proof: FundingProof,
        now: u64,
    ) -> Result<Option<Dispatch>> {
        let strand = tx.strand();
        let id = tx.id();
        let pool = &self.pools[strand.index()];
        if !pool.entries.contains_key(&id) {
            pool.preflight(self.ledger(strand), &tx, tx.submission_bytes().len())?;
        }
        let checked = self.check_attachment(&tx, proof)?;
        let dispatch = self.submit(tx, now)?;
        self.pools[strand.index()]
            .entries
            .get_mut(&id)
            .expect("accepted payment")
            .funding = Some(checked);
        Ok(dispatch)
    }

    fn check_attachment(&self, tx: &Transaction, proof: FundingProof) -> Result<Checked> {
        let strand = tx.strand();
        self.funding_records(strand)?;
        let pool = &self.pools[strand.index()];
        require(
            pool.entries
                .values()
                .filter(|p| p.funding.is_some())
                .count()
                < MAX_PENDING,
            "pending funding proof limit",
        )?;
        tx.check_sender_work()?;
        proof.verify(self.ledger(strand), tx)?;
        Ok(Checked {
            proof,
            outputs: tx.outputs().len() as u32,
        })
    }

    pub(crate) fn attach_pending(
        &mut self,
        strand: Strand,
        id: Hash,
        proof: FundingProof,
    ) -> Result<()> {
        let pending = self.pools[strand.index()]
            .entries
            .get(&id)
            .ok_or(Error("unknown payment"))?;
        if pending.funding.is_some() {
            return Ok(());
        }
        let checked = self.check_attachment(&pending.tx, proof)?;
        self.pools[strand.index()]
            .entries
            .get_mut(&id)
            .unwrap()
            .funding = Some(checked);
        Ok(())
    }

    pub(crate) fn attachment(&self, strand: Strand, id: &Hash) -> Option<&FundingProof> {
        Some(
            &self.pools[strand.index()]
                .entries
                .get(id)?
                .funding
                .as_ref()?
                .proof,
        )
    }

    /// Only confirmed extras may be fetched independently of Dandelion.
    pub fn confirmed_funding(&self, strand: Strand, id: &Hash) -> Option<&FundingProof> {
        Some(&self.funding[strand.index()].confirmed.get(id)?.1)
    }

    /// Import independently. A retained body supplies the exact signed
    /// transaction and output positions, never the peer's interpretation.
    pub fn import_funding(
        &mut self,
        strand: Strand,
        height: u64,
        id: Hash,
        proof: FundingProof,
    ) -> Result<()> {
        self.funding_records(strand)?;
        let chain = self.history.ledger(strand);
        let block = chain
            .payment_block(height)
            .ok_or(Error("need full payment block"))?;
        let mut first = FIRST_PAYMENT_INDEX;
        for tx in block.transactions() {
            if tx.id() == id {
                proof.verify(chain, tx)?;
                self.funding[strand.index()].confirm(
                    height,
                    first,
                    id,
                    Checked {
                        proof,
                        outputs: tx.outputs().len() as u32,
                    },
                );
                return Ok(());
            }
            first += tx.outputs().len() as u32;
        }
        Err(Error("payment not in block"))
    }

    // Capture only known transaction positions before a zero-height
    // storage window can prune the body. Apply only after acceptance.
    pub(super) fn pending_positions(&self, block: &Block) -> Vec<(Hash, u32)> {
        let pool = &self.pools[block.strand().index()];
        if self.funding_mode == FundingMode::Off
            || !pool.entries.values().any(|p| p.funding.is_some())
        {
            return Vec::new();
        }
        let mut positions = Vec::new();
        let mut first = FIRST_PAYMENT_INDEX;
        for tx in block.transactions() {
            let id = tx.id();
            // The txid is only a lookup hint. Certify the exact checked bytes.
            if pool
                .entries
                .get(&id)
                .is_some_and(|p| p.funding.is_some() && p.tx.bytes() == tx.bytes())
            {
                positions.push((id, first));
            }
            first += tx.outputs().len() as u32;
        }
        positions
    }

    pub(super) fn confirm_positions(&mut self, strand: Strand, positions: Vec<(Hash, u32)>) {
        let height = self.ledger(strand).height();
        let pool = &mut self.pools[strand.index()];
        for (id, first) in positions {
            if let Some(checked) = pool.entries.get_mut(&id).and_then(|p| p.funding.take()) {
                self.funding[strand.index()].confirm(height, first, id, checked);
            }
        }
    }

    pub(super) fn refresh_funding(&mut self, strand: Strand, ancestor: u64, replaced: bool) {
        if self.funding_mode == FundingMode::Off {
            return;
        }
        let chain = self.history.ledger(strand);
        let cache = &mut self.funding[strand.index()];
        let pool = &mut self.pools[strand.index()];
        cache.retain_history(chain.height(), ancestor, replaced);
        if replaced {
            // Even unchanged references could name different records.
            for p in pool.entries.values_mut() {
                p.funding = None;
            }
            return;
        }
        for (&id, pending) in &mut pool.entries {
            if pending.funding.is_none() {
                continue;
            }
            let image = pending.tx.images().next().expect("verified input");
            let Some(height) = chain.spend_height(&image) else {
                continue;
            };
            let Some(block) = chain.payment_block(height) else {
                continue;
            };
            let mut first = FIRST_PAYMENT_INDEX;
            for tx in block.transactions() {
                if tx.id() == id && pending.tx.bytes() == tx.bytes() {
                    cache.confirm(height, first, id, pending.funding.take().unwrap());
                    break;
                }
                first += tx.outputs().len() as u32;
            }
        }
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/node/funding.rs");

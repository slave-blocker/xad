//! Retained-history revalidation and transactional branch replacement.
use super::{Boundary, Ledger, Stored};
use crate::block::{Block, SignedMaster};
use crate::codec::{Decode, Encode, Reader};
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::output::RingRecord;
use crate::protocol::{HISTORY_LIMIT, RETAIN, Strand, last_cutoff};
use crate::ticket::{RandomX, VerifyWork};
use crate::{Error, Hash, Result, require};
use std::sync::Arc;

/// A peer can supply this entire structure. It cannot supply its own trust
/// anchor. A receiver must already know the expected parent independently.
#[derive(Clone)]
pub struct Replay {
    strand: Strand,
    boundary: Option<Arc<Boundary>>,
    blocks: Vec<Arc<Block>>,
}

/// Evidence for the part of a history that can still be checked in full.
/// A report alone never installs ledger state or authenticates earlier work.
pub struct SegmentReport {
    pub strand: Strand,
    pub parent: Hash,
    pub parent_height: u64,
    pub tip: Hash,
    pub verified_blocks: usize,
    pub verified_transactions: usize,
    pub verified_work: u128,
}

impl Encode for Replay {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        if let Some(boundary) = &self.boundary {
            1u8.encode(out);
            boundary.encode(out);
        } else {
            0u8.encode(out);
        }
        (self.blocks.len() as u32).encode(out);
        for block in &self.blocks {
            let bytes = block.bytes();
            (bytes.len() as u32).encode(out);
            out.extend_from_slice(&bytes);
        }
    }
}

impl Decode for Replay {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let strand = Strand::decode(input)?;
        let boundary = match u8::decode(input)? {
            0 => None,
            1 => Some(Arc::new(Boundary::decode(input)?)),
            _ => return Err(Error("invalid replay type")),
        };
        let count = u32::decode(input)? as u64;
        require(count < HISTORY_LIMIT, "too much retained history")?;
        let mut blocks = Vec::new();
        for _ in 0..count {
            let size = u32::decode(input)? as usize;
            require(size <= MAX_BLOCK_BYTES, "oversized replay block")?;
            blocks.push(Arc::new(Block::from_bytes(input.take(size)?)?));
        }
        Ok(Self {
            strand,
            boundary,
            blocks,
        })
    }
}

impl Replay {
    pub fn audit(&self, now: u64, engine: &mut RandomX) -> Result<SegmentReport> {
        self.audit_with(now, engine)
    }

    pub(crate) fn audit_with(
        &self,
        now: u64,
        engine: &mut impl VerifyWork,
    ) -> Result<SegmentReport> {
        let (parent, parent_height, prior_work) = match &self.boundary {
            Some(b) => (b.seal(), b.height, b.work),
            None => (Ledger::genesis(self.strand), 0, 0),
        };
        let ledger = self.verify_with(parent, now, engine)?;
        Ok(SegmentReport {
            strand: self.strand,
            parent,
            parent_height,
            tip: ledger.tip(),
            verified_blocks: self.blocks.len(),
            verified_transactions: self.blocks.iter().map(|b| b.transaction_count()).sum(),
            verified_work: ledger.work() - prior_work,
        })
    }

    pub fn verify(&self, expected_parent: Hash, now: u64, engine: &mut RandomX) -> Result<Ledger> {
        self.verify_with(expected_parent, now, engine)
    }

    pub(crate) fn verify_with(
        &self,
        expected_parent: Hash,
        now: u64,
        engine: &mut impl VerifyWork,
    ) -> Result<Ledger> {
        let mut ledger = Ledger::start_replay(
            self.strand,
            self.boundary.clone(),
            expected_parent,
            self.blocks.len(),
        )?;
        for block in &self.blocks {
            ledger.append_stored(Stored::Full(block.clone()), engine, now)?;
        }
        require(!ledger.replaying, "incomplete replay")?;
        ledger.check_supply()?;
        Ok(ledger)
    }
}

impl Ledger {
    pub(super) fn start_replay(
        strand: Strand,
        boundary: Option<Arc<Boundary>>,
        expected_parent: Hash,
        count: usize,
    ) -> Result<Self> {
        let mut ledger = Ledger::new(strand);
        require(count < HISTORY_LIMIT as usize, "too much retained history")?;
        if let Some(boundary) = boundary {
            require(boundary.strand == strand, "wrong boundary strand")?;
            require(count >= RETAIN as usize, "invalid retained segment")?;
            ledger.tip = boundary.seal();
            ledger.height = boundary.height;
            ledger.work = boundary.work;
            ledger.history = boundary.history.clone();
            ledger.pools = boundary.pools.clone();
            ledger.pending = Some(boundary);
            ledger.replaying = true;
        }
        require(ledger.tip == expected_parent, "unrecognized boundary")?;
        Ok(ledger)
    }
}

impl Ledger {
    /// An independent replay always includes every slave and proof.
    pub fn replay(&self) -> Result<Replay> {
        let blocks = self
            .entries
            .iter()
            .map(|entry| {
                entry
                    .block
                    .full()
                    .cloned()
                    .ok_or(Error("replay requires pruned slaves"))
            })
            .collect::<Result<_>>()?;
        Ok(Replay {
            strand: self.strand,
            boundary: self.retained.clone(),
            blocks,
        })
    }

    /// Check the entire retained segment with full proofs, holding at most
    /// one fetched master and its slaves at a time.
    pub(crate) fn audit_stream(
        &self,
        mut fetch: impl FnMut(&SignedMaster) -> Result<Block>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<SegmentReport> {
        let parent = self.replay_anchor();
        let mut check = Self::start_replay(
            self.strand,
            self.retained.clone(),
            parent,
            self.entries.len(),
        )?;
        check.window = 0;
        let parent_height = check.height;
        let prior_work = check.work;
        let mut verified_transactions = 0;
        for entry in &self.entries {
            let block = match &entry.block {
                Stored::Full(b) => b.clone(),
                Stored::Compact(record) => {
                    let recovered = fetch(entry.block.master())?;
                    record.check_recovered(&recovered)?;
                    Arc::new(recovered)
                }
            };
            verified_transactions += block.transaction_count();
            check.append_stored(Stored::Full(block), engine, now)?;
            require(check.tip == entry.id, "audit master mismatch")?;
        }
        require(
            check.check_supply()? == self.check_supply()?,
            "audit supply mismatch",
        )?;
        require(
            !check.replaying && check.work == self.work,
            "incomplete audit",
        )?;
        Ok(SegmentReport {
            strand: self.strand,
            parent,
            parent_height,
            tip: check.tip,
            verified_blocks: check.entries.len(),
            verified_transactions,
            verified_work: check.work - prior_work,
        })
    }

    pub fn replay_anchor(&self) -> Hash {
        match &self.retained {
            Some(boundary) => boundary.seal(),
            None => Self::genesis(self.strand),
        }
    }

    // A replacement may need old ring members that our own retained
    // history never used. Authenticate those against our own boundary.
    pub(crate) fn recover_witnesses(&mut self, peer: &Ledger, block: &Block) -> Result<()> {
        if !self.replaying {
            return Ok(());
        }
        let local = self
            .pending
            .as_mut()
            .ok_or(Error("missing fork boundary"))?;
        for id in block.transactions().flat_map(|tx| tx.references()) {
            if id.height > local.height || local.witnesses.contains_key(&id) {
                continue;
            }
            let record = peer
                .retained
                .as_ref()
                .and_then(|b| b.witnesses.get(&id))
                .ok_or(Error("missing branch witness"))?;
            let record = RingRecord::from_bytes(&record.bytes())?;
            local.check_witness(id, record)?;
            Arc::make_mut(local).witnesses.insert(id, record);
        }
        Ok(())
    }

    pub(crate) fn begin_branch(&mut self, ancestor: u64, new_tip: u64) -> Result<()> {
        require(
            ancestor <= self.height && ancestor <= new_tip,
            "invalid branch length",
        )?;
        require(
            new_tip >= last_cutoff(self.height),
            "cannot restore expired outputs",
        )?;
        if ancestor < self.height {
            self.rewind(ancestor)?;
        }
        Ok(())
    }

    pub(crate) fn finish_branch(&self, new_tip: u64) -> Result<()> {
        require(
            self.height == new_tip && !self.replaying,
            "incomplete branch",
        )
    }

    // Only the private candidate is rewound. No caller can spend from it
    // until the replacement reaches at least the last completed cutoff.
    fn rewind(&mut self, height: u64) -> Result<()> {
        let floor = self.retained.as_ref().map_or(0, |p| p.height);
        require(height >= floor, "fork predates retained boundary")?;
        while self.height > height {
            let removed = self
                .entries
                .pop_back()
                .ok_or(Error("missing branch history"))?;
            self.positions.remove(&removed.id);
            self.work -= u128::from(removed.sample.difficulty);
            self.height -= 1;
        }
        self.tip = self
            .entries
            .back()
            .map_or_else(|| self.replay_anchor(), |e| e.id);
        self.history = self
            .retained
            .as_ref()
            .map_or_else(Default::default, |b| b.history.clone());
        self.pools = self
            .retained
            .as_ref()
            .map_or_else(Default::default, |b| b.pools.clone());
        self.trail = super::trail::Trail::default();
        for entry in &self.entries {
            self.history.record(entry.sample);
            let trail = self.trail.prepare(&entry.block, &self.pools)?;
            self.pools.apply(&entry.block)?;
            self.trail.commit(trail);
        }
        self.keys.retain(|_, h| *h <= height);
        self.images.retain(|_, h| *h <= height);
        self.locks.retain(|_, h| *h <= height);
        if self.pending.as_ref().is_some_and(|p| p.height > height) {
            self.pending = None;
        }
        if self.retained.is_some() && height < floor + RETAIN {
            self.pending = self.retained.take();
            self.replaying = true;
            // Locks created before the boundary may have been settled in
            // the retained prefix. Restore their consumption for replay only.
            for entry in &self.entries {
                for action in entry.block.settlements() {
                    if let Some(id) = action.lock() {
                        self.locks.insert(id, entry.block.master().height());
                    }
                }
            }
        }
        Ok(())
    }
}

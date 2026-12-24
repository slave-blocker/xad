//! Local storage of already validated blocks. Only full blocks can enter
//! from the network. A compact record is also usable after a local restart
//! when its exact bytes are authenticated by the node's separate pins.
use super::trail::Transfer;
use super::{Entry, Ledger};
use crate::block::{Block, SLAVE_TARGET_BYTES, SignedMaster, Slave};
use crate::codec::{Decode, Encode, Reader, put_list};
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::output::Output;
use crate::protocol::{FIRST_PAYMENT_INDEX, HISTORY_LIMIT, OutputId, RETAIN};
use crate::transaction::fail_stop::funding::serial::Serial;
use crate::transaction::{Action, Effects, PAYMENT_LIMIT, Transaction, View};
use crate::{Error, Hash, RING_SIZE, Result, require};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Clone)]
pub(super) enum Stored {
    Full(Arc<Block>),
    Compact(Arc<Compact>),
}

pub(super) struct Compact {
    master: SignedMaster,
    // These deliveries and output keys remain necessary for every wallet.
    coinbase: Slave,
    // Use the original consensus weight for future difficulty history.
    weight: u32,
    fees: u64,
    // Keep encrypted deliveries for wallet rescans. Only conditional
    // outputs need their originating transaction ID, in output order.
    outputs: Vec<Output>,
    funding: Vec<Hash>,
    settlements: Vec<Action>,
    serials: Vec<Serial>,
    // Only IDs that will require witnesses at the next consensus cut.
    references: Vec<OutputId>,
    // Keep the public inputs and credits needed to rebuild the trail.
    pub(super) trail: Arc<[Transfer]>,
}

impl Compact {
    /// Old pins only attest to the former transaction-count limit. We can
    /// still prove the byte rule if all omitted bodies together fit it.
    pub(super) fn check_legacy_size(&self) -> Result<()> {
        let omitted = (self.weight as usize)
            .checked_sub(self.master.bytes().len() + self.coinbase.bytes().len());
        require(
            omitted.is_some_and(|n| (1..=SLAVE_TARGET_BYTES).contains(&n)),
            "legacy slave sizes unknown, restore full blocks",
        )
    }

    pub(super) fn check_recovered(&self, block: &Block) -> Result<()> {
        let weight = block.bytes().len();
        require(
            weight == self.weight as usize && self.bytes() == Self::project(block, weight).bytes(),
            "recovered block disagrees with local records",
        )
    }

    fn project(block: &Block, weight: usize) -> Self {
        let boundary = (block.height() - 1) / RETAIN * RETAIN;
        let mut fees = 0;
        let mut outputs = Vec::new();
        let mut funding = Vec::new();
        let mut settlements = Vec::new();
        let mut references = BTreeSet::new();
        for tx in block.transactions() {
            fees += tx.fee();
            for output in tx.outputs() {
                if output.terms().is_some() {
                    funding.push(tx.id());
                }
                outputs.push(output.clone());
            }
            settlements.extend(tx.actions().filter(|a| a.lock().is_some()));
            references.extend(
                tx.references()
                    .filter(|id| crate::protocol::previous_period(id.height) != boundary),
            );
        }
        Self {
            master: block.master().clone(),
            coinbase: block.miner_slave().clone(),
            weight: weight as u32,
            fees,
            outputs,
            funding,
            settlements,
            serials: block
                .transactions()
                .flat_map(Transaction::serials)
                .collect(),
            references: references.into_iter().collect(),
            trail: block.transactions().map(Transfer::project).collect(),
        }
    }

    /// Rebuild indexes from pinned state. Missing proofs cannot be rechecked
    /// here. A fresh audit fetches the original slaves and validates them.
    fn restore_effects(&self, view: &Ledger) -> Result<Effects> {
        let mut effects = Effects::default();
        for image in self.master.images() {
            require(
                !view.spent(&image) && effects.images.insert(image),
                "spent key image",
            )?;
        }
        for serial in &self.serials {
            let marker = serial.marker();
            require(
                !view.spent(&marker) && effects.images.insert(marker),
                "spent debit serial",
            )?;
        }
        self.master
            .pool()
            .check_balance(self.master.height(), self.fees)?;
        self.master
            .check_slave(self.master.slave_count() - 1, &self.coinbase)?;
        self.coinbase.add_coinbase_outputs(view, &mut effects)?;
        for output in &self.outputs {
            effects.add_output(view, output)?;
        }
        for action in &self.settlements {
            let id = action.lock().ok_or(Error("missing settlement"))?;
            require(
                !view.consumed(id) && effects.locks.insert(id),
                "spent swap lock",
            )?;
        }
        for id in &self.references {
            require(
                id.eligible_with(view.next_height(), view.next_payment_age())
                    && view.record(*id).is_some(),
                "missing compact ring member",
            )?;
        }
        Ok(effects)
    }
}

impl Encode for Compact {
    fn encode(&self, out: &mut Vec<u8>) {
        self.master.encode(out);
        self.coinbase.encode(out);
        self.weight.encode(out);
        self.fees.encode(out);
        put_list(&self.outputs, out);
        put_list(&self.funding, out);
        put_list(&self.settlements, out);
        put_list(&self.serials, out);
        put_list(&self.references, out);
        put_list(&self.trail, out);
    }
}

impl Decode for Compact {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let master = SignedMaster::decode(input)?;
        let coinbase = Slave::decode(input)?;
        let images = master.images().count();
        let weight = u32::decode(input)?;
        require(
            images > 0 && (1..=MAX_BLOCK_BYTES).contains(&(weight as usize)),
            "invalid compact master",
        )?;
        let fees = u64::decode(input)?;
        let outputs: Vec<Output> = input.list(images * PAYMENT_LIMIT)?;
        master.check_output_count(outputs.len())?;
        let locked = outputs.iter().filter(|o| o.terms().is_some()).count();
        let funding = input.list(locked)?;
        require(
            !outputs.is_empty()
                && outputs.iter().all(|o| o.bounds.is_some())
                && funding.len() == locked,
            "invalid compact outputs",
        )?;
        let settlements = input.list(images)?;
        let serials = input.list(images)?;
        require(
            serials.len() + settlements.len() == images,
            "wrong compact serial count",
        )?;
        let references = input.list(images * RING_SIZE)?;
        require(
            input.remaining() != 0,
            "missing local trail, restore full blocks",
        )?;
        let trail: Vec<Transfer> = input.list(master.payment_count())?;
        require(
            trail.len() == master.payment_count()
                && trail.iter().map(Transfer::output_count).sum::<usize>() == outputs.len(),
            "missing local payment",
        )?;
        Ok(Self {
            master,
            coinbase,
            weight,
            fees,
            outputs,
            funding,
            settlements,
            serials,
            references,
            trail: trail.into(),
        })
    }
}

impl Stored {
    pub fn full(&self) -> Option<&Arc<Block>> {
        match self {
            Self::Full(block) => Some(block),
            Self::Compact(_) => None,
        }
    }

    pub fn compact(&self) -> Option<&Compact> {
        match self {
            Self::Full(_) => None,
            Self::Compact(record) => Some(record),
        }
    }

    pub fn master(&self) -> &SignedMaster {
        match self {
            Self::Full(block) => block.master(),
            Self::Compact(record) => &record.master,
        }
    }

    pub fn weight(&self) -> usize {
        match self {
            Self::Full(block) => block.bytes().len(),
            Self::Compact(record) => record.weight as usize,
        }
    }

    pub fn effects(&self, view: &Ledger) -> Result<Effects> {
        match self {
            Self::Full(block) => block.verify_payments(view),
            Self::Compact(record) => record.restore_effects(view),
        }
    }

    pub fn miner_slave(&self) -> &Slave {
        match self {
            Self::Full(block) => block.miner_slave(),
            Self::Compact(record) => &record.coinbase,
        }
    }

    pub fn outputs(&self) -> impl Iterator<Item = (u32, &Output)> {
        let rewards = self
            .miner_slave()
            .coinbase()
            .expect("validated coinbase")
            .outputs()
            .iter()
            .enumerate()
            .map(|(i, output)| (i as u32, output));
        let payments = self
            .full()
            .into_iter()
            .flat_map(|b| b.transactions())
            .flat_map(Transaction::outputs)
            .chain(self.compact().into_iter().flat_map(|r| &r.outputs))
            .enumerate()
            .map(|(i, output)| (FIRST_PAYMENT_INDEX + i as u32, output));
        rewards.chain(payments)
    }

    pub fn settlements(&self) -> impl Iterator<Item = Action> + '_ {
        self.full()
            .into_iter()
            .flat_map(|b| b.transactions())
            .flat_map(Transaction::actions)
            .filter(|a| a.lock().is_some())
            .chain(
                self.compact()
                    .into_iter()
                    .flat_map(|r| r.settlements.iter().copied()),
            )
    }

    pub fn references(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.full()
            .into_iter()
            .flat_map(|b| b.transactions())
            .flat_map(Transaction::references)
            .chain(
                self.compact()
                    .into_iter()
                    .flat_map(|r| r.references.iter().copied()),
            )
    }
}

impl Entry {
    fn prune(&mut self, trail: &mut super::trail::Trail) {
        if let Stored::Full(block) = &self.block {
            if block.slave_count() > 1 {
                self.block = Stored::Compact(Arc::new(Compact::project(block, self.sample.bytes)));
                trail.release_body(&self.block);
            }
        }
    }
}

/// Sizes count encoded ledger records, excluding snapshot framing and pins.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct StorageStats {
    pub masters: usize,
    pub compact_masters: usize,
    pub local_slaves: usize,
    pub pruned_slaves: usize,
    pub original_bytes: u64,
    pub stored_bytes: u64,
}

impl Ledger {
    pub(crate) fn refill(&mut self, block: Block) -> Result<()> {
        let height = block.height();
        require(
            crate::protocol::distance(height, self.height).is_some_and(|age| age < self.window),
            "outside slave window",
        )?;
        let entry = self.entry(height).ok_or(Error("unknown master"))?;
        let record = entry
            .block
            .compact()
            .ok_or(Error("slaves already present"))?;
        record.check_recovered(&block)?;
        let position = crate::protocol::distance(self.first_height(), height)
            .ok_or(Error("unknown height"))? as usize;
        self.entries[position].block = Stored::Full(Arc::new(block));
        Ok(())
    }

    pub fn slave_window(&self) -> u64 {
        self.window
    }

    /// Measured in master heights. Zero discards bodies after validation.
    /// Raising the limit retains future bodies and never fabricates old ones.
    pub fn set_slave_window(&mut self, heights: u64) -> Result<()> {
        require(
            heights <= HISTORY_LIMIT,
            "slave window exceeds history limit",
        )?;
        self.window = heights;
        let old = self.entries.len().saturating_sub(heights as usize);
        for entry in self.entries.iter_mut().take(old) {
            entry.prune(&mut self.trail);
        }
        Ok(())
    }

    pub(super) fn prune_next(&mut self) {
        if let Some(i) = self.entries.len().checked_sub(self.window as usize + 1) {
            self.entries[i].prune(&mut self.trail);
        }
    }

    pub fn storage_stats(&self) -> StorageStats {
        let mut stats = StorageStats::default();
        for entry in &self.entries {
            stats.masters += 1;
            stats.original_bytes += entry.sample.bytes as u64;
            match &entry.block {
                Stored::Full(b) => {
                    stats.local_slaves += b.slave_count();
                    stats.stored_bytes += entry.sample.bytes as u64;
                }
                Stored::Compact(record) => {
                    stats.compact_masters += 1;
                    stats.local_slaves += 1;
                    stats.pruned_slaves += record.master.slave_count() - 1;
                    stats.stored_bytes += record.bytes().len() as u64;
                }
            }
        }
        stats
    }

    /// Pruning discards payment boundaries but preserves every delivery.
    pub(crate) fn payment_output_count(&self, height: u64) -> Option<usize> {
        Some(match &self.entry(height)?.block {
            Stored::Full(block) => block.transactions().map(|tx| tx.outputs().len()).sum(),
            Stored::Compact(record) => record.outputs.len(),
        })
    }

    pub(crate) fn swap_funding(&self, id: OutputId) -> Option<Hash> {
        let position = id.index.checked_sub(FIRST_PAYMENT_INDEX)? as usize;
        match &self.entry(id.height)?.block {
            Stored::Full(block) => {
                let mut index = position;
                for tx in block.transactions() {
                    if index < tx.outputs().len() {
                        return Some(tx.id());
                    }
                    index -= tx.outputs().len();
                }
                None
            }
            Stored::Compact(record) => {
                record.outputs.get(position)?.terms()?;
                let count = record.outputs[..position]
                    .iter()
                    .filter(|o| o.terms().is_some())
                    .count();
                record.funding.get(count).copied()
            }
        }
    }

    pub(crate) fn settlements(&self) -> impl Iterator<Item = Action> + '_ {
        self.entries
            .iter()
            .flat_map(|entry| entry.block.settlements())
    }
}

#[cfg(test)]
pub(crate) fn check_pruned_batch(block: &Block) -> Result<()> {
    let record = Compact::project(block, block.bytes().len());
    let restored = Compact::from_bytes(&record.bytes())?;
    restored.check_recovered(block)?;
    require(
        restored.references.len() == crate::transaction::BATCH_SIZE
            && restored.trail.len() == 1
            && restored.trail[0].output_count() == crate::transaction::BATCH_SIZE,
        "pruned renewal lost its group or sources",
    )
}

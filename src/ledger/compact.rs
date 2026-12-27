//! Local storage of already validated blocks. Only full blocks can enter
//! from the network. A compact record is also usable after a local restart
//! when its exact bytes are authenticated by the node's separate pins.
use super::trail::Transfer;
use super::{Entry, Ledger};
use crate::block::{Block, SignedMaster, Slave};
use crate::codec::{Decode, Encode, Reader, put_list};
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::output::Output;
use crate::protocol::{FIRST_PAYMENT_INDEX, HISTORY_LIMIT, OutputId};
use crate::transaction::fail_stop::funding::serial::Serial;
use crate::transaction::{
    Action, BATCH_SIZE, Effects, FerryState, PAYMENT_LIMIT, RENEWAL_FEE, Transaction, View,
};
use crate::{Error, Hash, Result, require};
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
    // Keep encrypted deliveries for wallet rescans.
    outputs: Vec<Output>,
    // Swap funding IDs in output order, followed by one transaction ID
    // per confirmed ferry. Both counts are recoverable from the record.
    tracked_ids: Vec<Hash>,
    settlements: Vec<Action>,
    serials: Vec<Serial>,
    // These are also exactly the old references needing cutoff witnesses.
    registrations: Vec<OutputId>,
    redemptions: Vec<OutputId>,
    // Keep the public inputs and credits needed to rebuild the trail.
    pub(super) trail: Arc<[Transfer]>,
}

impl Compact {
    pub(super) fn check_recovered(&self, block: &Block) -> Result<()> {
        let weight = block.bytes().len();
        require(
            weight == self.weight as usize && self.bytes() == Self::project(block, weight).bytes(),
            "recovered block disagrees with local records",
        )
    }

    fn project(block: &Block, weight: usize) -> Self {
        let mut fees = 0;
        let mut outputs = Vec::new();
        let mut tracked_ids = Vec::new();
        let mut settlements = Vec::new();
        let mut registrations = Vec::new();
        let mut redemptions = Vec::new();
        for tx in block.transactions() {
            fees += tx.fee();
            for output in tx.outputs() {
                if output.terms().is_some() {
                    tracked_ids.push(tx.id());
                }
                outputs.push(output.clone());
            }
            settlements.extend(tx.actions().filter(|a| a.lock().is_some()));
            for (id, state) in tx.ferry_changes() {
                match state {
                    FerryState::Registered => registrations.push(id),
                    FerryState::Redeemed => redemptions.push(id),
                }
            }
        }
        tracked_ids.extend(
            block
                .transactions()
                .filter(|tx| tx.renewal_commitment().is_some())
                .map(Transaction::id),
        );
        Self {
            master: block.master().clone(),
            coinbase: block.miner_slave().clone(),
            weight: weight as u32,
            fees,
            outputs,
            tracked_ids,
            settlements,
            serials: block
                .transactions()
                .flat_map(Transaction::serials)
                .collect(),
            registrations,
            redemptions,
            trail: block.transactions().map(Transfer::project).collect(),
        }
    }

    fn ferry_changes(&self) -> impl Iterator<Item = (OutputId, FerryState)> + '_ {
        self.registrations
            .iter()
            .map(|&id| (id, FerryState::Registered))
            .chain(
                self.redemptions
                    .iter()
                    .map(|&id| (id, FerryState::Redeemed)),
            )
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
        for (id, state) in self.ferry_changes() {
            require(
                effects.seats.insert(id, state).is_none(),
                "duplicate compact ferry seat",
            )?;
            require(
                id.eligible_with(view.next_height(), view.next_spend_ages())
                    && view.record(id).is_some(),
                "missing compact ring member",
            )?;
        }
        effects.check_seats(view)?;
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
        put_list(&self.tracked_ids, out);
        put_list(&self.settlements, out);
        put_list(&self.serials, out);
        put_list(&self.registrations, out);
        put_list(&self.redemptions, out);
        put_list(&self.trail, out);
        // The local pin covers these bytes. A pruned trail retains the total
        // but loses the individual bids, so bind the rule used to check them.
        if !self.redemptions.is_empty() {
            crate::codec::write_varint(RENEWAL_FEE, out);
        }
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
        let tracked = locked + master.renewal_batches();
        let tracked_ids = input.list(tracked)?;
        require(
            tracked_ids.len() == tracked,
            "missing compact transaction IDs, restore full blocks",
        )?;
        require(
            !outputs.is_empty() && outputs.iter().all(|o| o.bounds.is_some()),
            "invalid compact outputs",
        )?;
        let settlements = input.list(images)?;
        let serials = input.list(images)?;
        require(
            serials.len() + settlements.len() == images,
            "wrong compact serial count",
        )?;
        let registrations = input.list(images * BATCH_SIZE)?;
        let redemptions = input.list(images)?;
        require(
            redemptions.len() == master.renewal_batches() * BATCH_SIZE,
            "wrong compact ferry redemption count",
        )?;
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
        if !redemptions.is_empty() {
            require(
                input.remaining() != 0 && crate::codec::read_varint(input)? == RENEWAL_FEE,
                "incompatible renewal fee rule, restore full blocks",
            )?;
        }
        Ok(Self {
            master,
            coinbase,
            weight,
            fees,
            outputs,
            tracked_ids,
            settlements,
            serials,
            registrations,
            redemptions,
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

    pub fn ferry_changes(&self) -> impl Iterator<Item = (OutputId, FerryState)> + '_ {
        self.full()
            .into_iter()
            .flat_map(|b| b.transactions())
            .flat_map(Transaction::ferry_changes)
            .chain(self.compact().into_iter().flat_map(Compact::ferry_changes))
    }

    pub fn references(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.full()
            .into_iter()
            .flat_map(|b| b.transactions())
            .flat_map(Transaction::references)
            .chain(
                self.compact()
                    .into_iter()
                    .flat_map(|r| r.registrations.iter().chain(&r.redemptions).copied()),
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
                record.tracked_ids.get(count).copied()
            }
        }
    }

    /// Check only the master at the observed closure's target height.
    /// Reorganizations replace that entry. A ticket commitment or a
    /// different batch spending the same seats is insufficient evidence.
    pub fn ferry_confirmed_at(&self, height: u64, txid: &Hash) -> bool {
        let Some(entry) = self.entry(height) else {
            return false;
        };
        let count = entry.block.master().renewal_batches();
        if count == 0 {
            return false;
        }
        match &entry.block {
            Stored::Full(block) => block
                .transactions()
                .any(|tx| tx.renewal_commitment().is_some() && tx.id() == *txid),
            Stored::Compact(record) => {
                let first = record.tracked_ids.len() - count;
                record.tracked_ids[first..].contains(txid)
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
    let mut record = Compact::project(block, block.bytes().len());
    let mut bytes = record.bytes();
    let restored = Compact::from_bytes(&bytes)?;
    assert_eq!(bytes.pop(), Some(2));
    assert!(Compact::from_bytes(&bytes).is_err());
    bytes.push(1);
    assert!(Compact::from_bytes(&bytes).is_err());
    restored.check_recovered(block)?;
    assert_eq!(
        restored.tracked_ids,
        vec![block.transactions().next().unwrap().id()]
    );
    record.tracked_ids.clear();
    assert!(Compact::from_bytes(&record.bytes()).is_err());
    require(
        restored.redemptions.len() == crate::transaction::BATCH_SIZE
            && restored.trail.len() == 1
            && restored.trail[0].output_count() == crate::transaction::BATCH_SIZE,
        "pruned renewal lost its group or sources",
    )
}

#[cfg(test)]
pub(crate) fn check_pruned_registration(block: &Block, view: &Ledger, count: usize) -> Result<()> {
    let compact = Compact::project(block, block.bytes().len());
    let restored = Compact::from_bytes(&compact.bytes())?;
    restored.check_recovered(block)?;
    assert_eq!(restored.registrations.len(), count);
    assert!(restored.redemptions.is_empty());
    assert_eq!(
        restored.restore_effects(view)?.seats,
        block.verify_payments(view)?.seats
    );
    Ok(())
}

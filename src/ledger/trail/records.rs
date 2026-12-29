//! Public payment facts. Full blocks are shared, including the original
//! ring arrays. Only the local projection stores a separate copy.
use super::super::Stored;
use crate::block::Block;
use crate::codec::{Decode, Encode, Reader, put_list};
use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId, coinbase_outputs, reward_share};
use crate::transaction::{
    BATCH_SIZE, MIN_BATCH_FEE, PAYMENT_LIMIT, RENEWAL_FEE, Transaction, check_fee_bounds,
    check_payment_fee,
};
use crate::{Error, RING_SIZE, Result, require};
use std::sync::Arc;

/// A pending payment or the local copy of an already checked payment.
pub(in crate::ledger) struct Transfer {
    pub(super) fee: u64,
    pub(super) moved: u64,
    pub(super) outputs: u8,
    pub(super) rows: Vec<Vec<OutputId>>,
}

impl Transfer {
    pub(in crate::ledger) fn output_count(&self) -> usize {
        usize::from(self.outputs)
    }

    pub(in crate::ledger) fn solo_ring(&self) -> Option<&[OutputId]> {
        (self.moved > 0 && self.rows.len() == 1).then(|| self.rows[0].as_slice())
    }

    pub(in crate::ledger) fn project(tx: &Transaction) -> Self {
        Self {
            fee: tx.fee(),
            moved: tx.migration(),
            outputs: tx.outputs().len() as u8,
            rows: (0..tx.rings().count())
                .map(|i| tx.possible_sources(i).to_vec())
                .collect(),
        }
    }
}

impl Encode for Transfer {
    fn encode(&self, out: &mut Vec<u8>) {
        self.fee.encode(out);
        self.moved.encode(out);
        self.outputs.encode(out);
        (self.rows.len() as u8).encode(out);
        for row in &self.rows {
            put_list(row, out);
        }
    }
}

impl Decode for Transfer {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let fee = u64::decode(input)?;
        let moved = u64::decode(input)?;
        let outputs = u8::decode(input)?;
        let count = u8::decode(input)?;
        require(
            match (moved, usize::from(count), usize::from(outputs)) {
                (0, 1..=PAYMENT_LIMIT, 1..=PAYMENT_LIMIT) => check_payment_fee(fee, 1).is_ok(),
                (1.., 1, 1) => {
                    check_fee_bounds(fee, RENEWAL_FEE).is_ok()
                        && moved > fee
                        && moved <= crate::amount::CAPACITY
                }
                (1.., BATCH_SIZE, BATCH_SIZE) => {
                    check_fee_bounds(fee, MIN_BATCH_FEE).is_ok() && moved > fee
                }
                _ => false,
            },
            "invalid payment trail counts",
        )?;
        let mut rows = Vec::new();
        for _ in 0..count {
            let ids: Vec<OutputId> = input.list(RING_SIZE)?;
            require(
                (ids.len() == RING_SIZE || (moved == 0 && ids.len() == 1))
                    && ids.windows(2).all(|p| p[0] < p[1]),
                "invalid payment trail references",
            )?;
            rows.push(ids);
        }
        Ok(Self {
            fee,
            moved,
            outputs,
            rows,
        })
    }
}

/// A payment's outputs share a single source of funds, independent of
/// delivery order. The upper limit is derived, never supplied by a sender.
#[derive(Clone, Default)]
pub(super) struct Group {
    pub end: u32,
    pub available: u64,
    // Minimum value already withdrawn for this payment. A single
    // remaining output inherits the whole minimum.
    pub prepaid: u64,
    pub unreserved: u8,
    pub widened: bool,
    // Disjoint possible totals for all unreserved outputs taken together.
    pub runs: Option<Box<[super::support::Span]>>,
    pub slave: u16,
    pub transaction: u16,
}

#[derive(Clone)]
pub(super) enum Bodies {
    Full(Arc<Block>),
    Local(Arc<[Transfer]>),
}

#[derive(Clone, Copy)]
pub(super) enum Payment<'a> {
    Full(&'a Transaction),
    Local(&'a Transfer),
}

impl<'a> Payment<'a> {
    pub fn moved(self) -> u64 {
        match self {
            Self::Full(tx) => tx.migration(),
            Self::Local(tx) => tx.moved,
        }
    }

    pub fn fee(self) -> u64 {
        match self {
            Self::Full(tx) => tx.fee(),
            Self::Local(tx) => tx.fee,
        }
    }

    pub fn count(self) -> usize {
        match self {
            Self::Full(tx) => tx.rings().count(),
            Self::Local(tx) => tx.rows.len(),
        }
    }

    pub fn row(self, index: usize) -> &'a [OutputId] {
        match self {
            Self::Full(tx) => tx.possible_sources(index),
            Self::Local(tx) => &tx.rows[index],
        }
    }
}

#[derive(Clone)]
pub(super) struct Frame {
    pub height: u64,
    pub reward: u64,
    pub prover: u64,
    pub ages: crate::protocol::SpendAges,
    pub bodies: Bodies,
    pub groups: Vec<Group>,
    pub debit: super::Spend,
}

impl Frame {
    pub fn pending<'a>(
        height: u64,
        ages: crate::protocol::SpendAges,
        txs: impl IntoIterator<Item = &'a Transaction>,
    ) -> Result<Self> {
        let mut end = FIRST_PAYMENT_INDEX;
        let mut reward = crate::protocol::subsidy(height);
        let mut groups = Vec::new();
        let mut entries = Vec::new();
        for tx in txs {
            end = end
                .checked_add(tx.outputs().len() as u32)
                .ok_or(Error("payment slot overflow"))?;
            reward = reward
                .checked_add(tx.miner_fee())
                .ok_or(Error("miner fee overflow"))?;
            groups.push(Group {
                end,
                ..Default::default()
            });
            entries.push(Transfer::project(tx));
        }
        Ok(Self {
            height,
            ages,
            reward,
            prover: 0,
            bodies: Bodies::Local(entries.into()),
            groups,
            debit: super::Spend::default(),
        })
    }

    pub fn read(stored: &Stored) -> Result<Self> {
        let master = stored.master();
        let mut groups = Vec::with_capacity(master.payment_count());
        let mut end = FIRST_PAYMENT_INDEX;
        let mut add = |count, slave, transaction| -> Result<()> {
            end = end
                .checked_add(count)
                .ok_or(Error("payment slot overflow"))?;
            groups.push(Group {
                end,
                slave,
                transaction,
                ..Group::default()
            });
            Ok(())
        };
        let bodies = match stored {
            Stored::Full(block) => {
                for s in 0..block.slave_count() {
                    let slave = block.slave(s).expect("existing slave");
                    for (t, tx) in slave.transactions().iter().enumerate() {
                        add(tx.outputs().len() as u32, s as u16, t as u16)?;
                    }
                }
                Bodies::Full(block.clone())
            }
            Stored::Compact(record) => {
                for tx in record.trail.iter() {
                    add(u32::from(tx.outputs), 0, 0)?;
                }
                Bodies::Local(record.trail.clone())
            }
        };
        require(
            groups.len() == master.payment_count(),
            "incomplete payment trail",
        )?;
        let frame = Self {
            height: master.height(),
            reward: master.reward(),
            prover: master.prover_reward(),
            ages: master.spend_ages(),
            bodies,
            groups,
            debit: super::Spend::default(),
        };
        frame.check_totals(master)?;
        Ok(frame)
    }

    fn check_totals(&self, master: &crate::block::SignedMaster) -> Result<()> {
        let mut fees = 0u64;
        let mut migrated = 0u64;
        let mut count = 0usize;
        let mut solos = 0;
        let mut batches = 0;
        for ordinal in 0..self.groups.len() {
            let tx = self.payment(ordinal);
            fees = fees
                .checked_add(tx.fee())
                .ok_or(Error("payment fee overflow"))?;
            migrated = migrated
                .checked_add(tx.moved())
                .ok_or(Error("migration overflow"))?;
            count += tx.count();
            if tx.moved() > 0 {
                if tx.count() == 1 {
                    solos += 1;
                } else {
                    batches += 1;
                }
            }
        }
        let boundary = crate::protocol::previous_period(self.height);
        let previous = master
            .pool()
            .deductions()
            .find(|&(source, _)| source == boundary)
            .map_or(0, |(_, amount)| amount);
        require(
            previous == migrated
                && solos == master.public_renewals()
                && batches == master.renewal_batches(),
            "payment trail differs from master migration",
        )?;
        require(
            count == master.images().count(),
            "payment trail differs from master input count",
        )?;
        master.check_output_count(self.payment_outputs() as usize)?;
        require(
            crate::protocol::subsidy(self.height).checked_add(master.pool().miner_fees())
                == Some(self.reward),
            "payment trail differs from miner allocation",
        )?;
        master.pool().check_balance(self.height, fees)
    }

    pub fn payment(&self, ordinal: usize) -> Payment<'_> {
        match &self.bodies {
            Bodies::Full(block) => {
                let group = &self.groups[ordinal];
                let slave = block
                    .slave(usize::from(group.slave))
                    .expect("indexed slave");
                Payment::Full(&slave.transactions()[usize::from(group.transaction)])
            }
            Bodies::Local(transfers) => Payment::Local(&transfers[ordinal]),
        }
    }

    pub fn payment_outputs(&self) -> u32 {
        self.groups
            .last()
            .map_or(0, |g| g.end - FIRST_PAYMENT_INDEX)
    }

    pub fn reward_outputs(&self) -> usize {
        coinbase_outputs(self.payment_outputs() as usize)
    }

    pub fn miner(&self, slot: u32) -> Option<u64> {
        if slot == crate::protocol::PROVER_INDEX && self.prover > 0 {
            return Some(self.prover);
        }
        reward_share(self.reward, self.reward_outputs(), slot)
    }

    pub fn group(&self, slot: u32) -> Option<usize> {
        let index = self.groups.partition_point(|g| g.end <= slot);
        (slot >= FIRST_PAYMENT_INDEX && index < self.groups.len()).then_some(index)
    }
}

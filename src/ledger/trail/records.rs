//! Public payment facts. Full blocks are shared, including the original
//! ring arrays. Only the local projection stores a separate copy.
use super::super::Stored;
use crate::block::Block;
use crate::codec::{Decode, Encode, Reader, put_list};
use crate::pool::Source;
use crate::protocol::{FIRST_PAYMENT_INDEX, MIN_BLOCK_OUTPUTS, OutputId, RingPolicy, reward_share};
use crate::transaction::Transaction;
use crate::{Error, RING_SIZE, Result, require};
use std::sync::Arc;

/// A pending payment or the local copy of an already checked payment.
pub(in crate::ledger) struct Transfer {
    pub(in crate::ledger) fee: u64,
    pub(super) policy: RingPolicy,
    pub(super) outputs: u8,
    pub(super) rows: Vec<Vec<OutputId>>,
}

impl Transfer {
    pub(in crate::ledger) fn output_count(&self) -> usize {
        usize::from(self.outputs)
    }

    pub(in crate::ledger) fn solo_ring(&self) -> Option<&[OutputId]> {
        (self.policy == RingPolicy::Renewal && self.rows.len() == 1)
            .then(|| self.rows[0].as_slice())
    }

    pub(in crate::ledger) fn project(tx: &Transaction) -> Self {
        Self {
            fee: tx.fee(),
            policy: tx.ring_policy(),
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
        self.policy.encode(out);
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
        let policy = RingPolicy::decode(input)?;
        let outputs = u8::decode(input)?;
        let count = u8::decode(input)?;
        policy.check_counts(usize::from(count), usize::from(outputs))?;
        policy.check_fee(fee)?;
        let mut rows = Vec::new();
        for _ in 0..count {
            let ids: Vec<OutputId> = input.list(RING_SIZE)?;
            require(
                (ids.len() == RING_SIZE || (policy == RingPolicy::Payment && ids.len() == 1))
                    && ids.windows(2).all(|p| p[0] < p[1]),
                "invalid payment trail references",
            )?;
            rows.push(ids);
        }
        Ok(Self {
            fee,
            policy,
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
    // Set only for a hidden solo. Derived from the 16 public records even
    // when the body has been replaced by a compact local transfer.
    pub private_max: u64,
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
    fn policy(self) -> RingPolicy {
        match self {
            Self::Full(tx) => tx.ring_policy(),
            Self::Local(tx) => tx.policy,
        }
    }

    pub fn is_renewal(self) -> bool {
        self.policy() == RingPolicy::Renewal
    }

    pub fn minimum_renewal_debit(self) -> u64 {
        self.policy().minimum_renewal_debit(self.fee())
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

    // At most two inputs. Check every possible distinct pair directly.
    // Siblings share their parent's total even across different rings.
    fn input_limit(self, mut source: impl FnMut(OutputId) -> Option<Source>) -> Result<u64> {
        require(
            (1..=2).contains(&self.count()),
            "invalid payment input count",
        )?;
        let mut read = |id| source(id).ok_or(Error("missing payment parent"));
        let mut second = Vec::new();
        if self.count() == 2 {
            for &id in self.row(1) {
                second.push((id, read(id)?));
            }
        }
        let mut high = 0;
        for &id in self.row(0) {
            let left = read(id)?;
            if self.count() == 1 {
                high = high.max(left.total);
            }
            for &(other, right) in &second {
                if id != other {
                    high = high.max(left.joint_limit(right));
                }
            }
        }
        Ok(high)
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
                .checked_add(tx.fee())
                .ok_or(Error("miner fee overflow"))?;
            groups.push(Group {
                end,
                private_max: tx.limit.as_ref().map_or(0, |p| p.upper),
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

    // The graph can reject impossible payments. A limit reused in a later
    // renewal must also cover the direct calculation from the parent.
    pub fn check_sources(&self, mut source: impl FnMut(OutputId) -> Option<Source>) -> Result<()> {
        for (i, group) in self.groups.iter().enumerate() {
            let tx = self.payment(i);
            let gross = if tx.is_renewal() {
                group.private_max
            } else {
                tx.input_limit(&mut source)?
            };
            require(
                group.available >= gross.saturating_sub(tx.fee()).min(crate::amount::CAPACITY),
                "payment limit excludes a possible input",
            )?;
        }
        Ok(())
    }

    pub fn limits(
        &mut self,
        scale: crate::amount::DecimalScale,
        mut source: impl FnMut(OutputId) -> Option<crate::pool::Source>,
    ) -> Result<crate::pool::Ceilings> {
        let mut totals = crate::pool::Ceilings::default();
        for ordinal in 0..self.groups.len() {
            let tx = self.payment(ordinal);
            if tx.is_renewal() {
                require(tx.count() == 1, "invalid renewal input count")?;
                let limit = self.groups[ordinal].private_max;
                self.groups[ordinal].private_max = totals.include(
                    tx.row(0),
                    tx.fee(),
                    (limit != 0).then_some(limit),
                    scale,
                    &mut source,
                )?;
            }
        }
        Ok(totals)
    }

    pub fn read(
        stored: &Stored,
        scale: crate::amount::DecimalScale,
        source: impl FnMut(OutputId) -> Option<crate::pool::Source>,
    ) -> Result<Self> {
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
        let mut frame = Self {
            height: master.height(),
            reward: master.reward(),
            prover: master.prover_reward(),
            ages: master.spend_ages(),
            bodies,
            groups,
            debit: super::Spend::default(),
        };
        let mut limits = master.pool().limits().iter();
        for i in 0..frame.groups.len() {
            if frame.payment(i).is_renewal() {
                let proof = limits.next().ok_or(Error("missing renewal slot"))?;
                frame.groups[i].private_max = proof.as_ref().map_or(0, |p| p.upper);
            }
        }
        let totals = frame.limits(scale, source)?;
        require(
            limits.next().is_none()
                && totals.minimum() == master.pool().renewal_minimum()
                && totals.upper(scale)? == master.pool().renewal_ceiling(),
            "payment trail differs from master renewal bounds",
        )?;
        frame.check_totals(master)?;
        Ok(frame)
    }

    fn check_totals(&self, master: &crate::block::SignedMaster) -> Result<()> {
        let mut fees = 0u64;
        let mut count = 0usize;
        let mut solos = 0;
        for ordinal in 0..self.groups.len() {
            let tx = self.payment(ordinal);
            fees = fees
                .checked_add(tx.fee())
                .ok_or(Error("payment fee overflow"))?;
            count += tx.count();
            solos += usize::from(tx.is_renewal());
        }
        require(solos == master.renewal_count(), "wrong renewal count")?;
        require(
            count == master.images().count(),
            "payment trail differs from master input count",
        )?;
        master.check_output_count(self.payment_outputs() as usize)?;
        require(
            crate::protocol::subsidy(self.height).checked_add(master.pool().fees())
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
        MIN_BLOCK_OUTPUTS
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

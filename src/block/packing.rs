//! Pack whole transactions in priority order, charging the exact wire cost
//! of the signed master and every slave against a single block budget.
use super::{MAX_SLAVES, Slave, minimum_payments};
use crate::amount::DecimalScale;
use crate::crypto::curve::WIDTH;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::pool::{HEADER_BYTES, SLOT_BYTES};
use crate::protocol::{STRANDS, coinbase_outputs, subsidy};
use crate::transaction::Transaction;
use crate::{Hash, Result, require};

pub const SLAVE_TARGET_BYTES: usize = 64 * 1024;
const SLAVE_HEADER: usize = 8 + 2 + 2; // height, transaction count, reserved
const SUMMARY_HEADER: usize = size_of::<Hash>() + 2 + 4; // hash, payments, image count
const TICKET: usize = STRANDS * size_of::<Hash>() + WIDTH + 8;
const REWARD_OUTPUT: usize = 3 * WIDTH + 76 + 8 + 1 + 48; // commitment, delivery, epoch, tag and debit key
// Coinbase total and the mandatory final slave summary are on the master.
const EMPTY_MASTER: usize = 1 + 8 + 8 + TICKET + 8 + HEADER_BYTES + 4 + SUMMARY_HEADER + 2 * WIDTH;
const COINBASE_HEADER: usize = 1 + 8 + 8 + 1; // strand, height, amount, outputs
fn coinbase_bytes(height: u64, scale: DecimalScale) -> usize {
    let extra = if scale.shortfall() == 0 { 0 } else { 8 };
    SLAVE_HEADER + COINBASE_HEADER + coinbase_outputs(height) * (REWARD_OUTPUT + extra)
}

pub(super) fn check_size(count: usize, bytes: usize) -> Result<()> {
    require(count > 0, "empty slave block")?;
    require(
        bytes <= SLAVE_TARGET_BYTES || (count == 1 && bytes <= MAX_BLOCK_BYTES),
        "oversized slave",
    )
}

pub(crate) struct Packing {
    pub(super) height: u64,
    pub(super) scale: DecimalScale,
    pub(super) carry: u64,
    pub(super) bodies: Vec<Slave>,
    fee_budget: u64,
    has_migration: bool,
    remaining: usize,
    batch_extra: usize,
    priority_left: usize,
    current_bytes: usize,
    target: usize,
}

impl Packing {
    pub(crate) fn for_chain(chain: &crate::ledger::Ledger, limit: usize) -> Self {
        let height = crate::protocol::next_height(chain.height());
        let carry = if height - 1 == crate::protocol::previous_period(height) {
            0
        } else {
            chain.pool_balance(chain.height()).expect("retained tip")
        };
        Self::new(
            height,
            limit,
            chain.weight_limit(),
            chain.next_scale(),
            carry,
        )
    }

    #[cfg(test)]
    pub(crate) fn at_rollover(height: u64, scale: DecimalScale) -> Self {
        let limit = crate::difficulty::History::default().weight_limit();
        Self::new(height, limit, limit, scale, 0)
    }

    fn new(height: u64, limit: usize, standard: usize, scale: DecimalScale, carry: u64) -> Self {
        let carry_bytes = usize::from(carry > 0) * SLOT_BYTES;
        let remaining = limit
            .min(MAX_BLOCK_BYTES)
            .saturating_sub(EMPTY_MASTER + carry_bytes + coinbase_bytes(height, scale));
        Self {
            height,
            scale,
            bodies: Vec::new(),
            has_migration: false,
            carry,
            fee_budget: u64::MAX - subsidy(height),
            remaining,
            batch_extra: super::BATCH_BLOCK_FLOOR.saturating_sub(standard),
            priority_left: remaining / 4,
            current_bytes: 0,
            target: SLAVE_TARGET_BYTES,
        }
    }

    pub(crate) fn missing_payments(&self) -> usize {
        let count = self
            .bodies
            .iter()
            .flat_map(Slave::transactions)
            .map(Transaction::signed_payments)
            .sum::<usize>();
        minimum_payments(self.height).saturating_sub(count)
    }

    /// Keep room for one current self-payment per unfilled slot.
    pub(crate) fn push_public(&mut self, tx: &Transaction, bytes: usize) -> bool {
        if self.push_with_limit(tx, bytes, self.remaining) {
            return true;
        }
        // Exceed the standard limit only for an indivisible batch alone.
        // Never spend the priority reservation or merge-mining allowance.
        if self.batch_extra == 0
            || !self.bodies.is_empty()
            || tx.signed_payments() != crate::transaction::BATCH_SIZE
        {
            return false;
        }
        let prior = self.remaining;
        self.remaining += self.batch_extra;
        let accepted = self.push(tx, bytes);
        self.remaining = if accepted { 0 } else { prior };
        accepted
    }

    /// The reserved pass runs first. Charge its exact incremental wire cost.
    /// Unused space stays available to the ordinary fee pass.
    pub(crate) fn push_priority(&mut self, tx: &Transaction, bytes: usize) -> bool {
        let before = self.remaining;
        let accepted = self.push_with_limit(tx, bytes, self.priority_left);
        self.priority_left -= before - self.remaining;
        accepted
    }

    fn push_with_limit(&mut self, tx: &Transaction, bytes: usize, limit: usize) -> bool {
        const SELF_TRANSFER: usize = 7 * 1024 + WIDTH + SLOT_BYTES + SLAVE_HEADER + SUMMARY_HEADER;
        let reserve = (self.missing_payments().saturating_sub(tx.signed_payments())
            * SELF_TRANSFER)
            .max(self.remaining.saturating_sub(limit));
        if self.remaining < reserve {
            return false;
        }
        self.remaining -= reserve;
        let accepted = self.push(tx, bytes);
        self.remaining += reserve;
        accepted
    }

    /// The caller supplies the cached length of the canonical transaction.
    /// A failed placement leaves space available for smaller candidates.
    pub(crate) fn push(&mut self, tx: &Transaction, bytes: usize) -> bool {
        if tx.scale() != self.scale || tx.fee() > self.fee_budget {
            return false;
        }
        let additional = usize::from(!self.has_migration && tx.migration() > 0);
        let start = self.bodies.is_empty() || self.current_bytes + bytes > self.target;
        let mut cost = bytes + WIDTH * tx.images().count() + additional * SLOT_BYTES;
        if start {
            if self.bodies.len() + 1 == MAX_SLAVES {
                return false;
            }
            cost += SLAVE_HEADER + SUMMARY_HEADER;
        }
        if cost > self.remaining {
            return false;
        }
        if start {
            self.bodies.push(Slave {
                height: self.height,
                transactions: Vec::new(),
                coinbase: None,
            });
            self.current_bytes = SLAVE_HEADER;
        }
        let last = self.bodies.last_mut().expect("started a slave");
        self.has_migration |= tx.migration() > 0;
        last.transactions.push(tx.clone());
        self.current_bytes += bytes;
        self.remaining -= cost;
        self.fee_budget -= tx.fee();
        true
    }
}

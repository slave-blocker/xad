//! Pack whole transactions in priority order, charging the exact wire cost
//! of the signed master and every slave against a single block budget.
use super::{MAX_SLAVES, Slave, minimum_payments};
use crate::amount::DecimalScale;
use crate::crypto::curve::WIDTH;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::pool::{HEADER_BYTES, SLOT_BYTES};
use crate::protocol::{SPEND_AGE, STRANDS, coinbase_outputs, previous_period, subsidy};
use crate::transaction::{BATCH_SIZE, Transaction};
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
    batches: usize,
    batch_limit: usize,
    remaining: usize,
    batch_extra: usize,
    priority_left: usize,
    current_bytes: usize,
    target: usize,
}

impl Packing {
    pub(crate) fn for_chain(chain: &crate::ledger::Ledger, limit: usize) -> Self {
        let height = chain.next_height();
        let carry = if height - 1 == previous_period(height) {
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
    pub(crate) fn at_rollover(height: u64, scale: DecimalScale, limit: usize) -> Self {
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
            batches: 0,
            batch_limit: usize::MAX,
            carry,
            fee_budget: u64::MAX - subsidy(height),
            remaining,
            batch_extra: super::BATCH_BLOCK_FLOOR.saturating_sub(standard),
            priority_left: remaining / 4,
            current_bytes: 0,
            target: SLAVE_TARGET_BYTES,
        }
    }

    /// Including this master, how many more blocks need a complete batch
    /// before the first current-period payments can mature?
    pub(crate) fn mandatory_batch_blocks(&self) -> usize {
        let start = previous_period(self.height);
        if start == 0 {
            return 0;
        }
        (SPEND_AGE + 1).saturating_sub(self.height - start) as usize
    }

    /// Local mining policy. Spend at least one available batch now and
    /// leave one for each later mandatory block when possible. A peer can
    /// still mine several batches together under the usual weight rules.
    pub(crate) fn plan_rollover(
        &mut self,
        public_batch_sizes: impl Iterator<Item = usize>,
    ) -> usize {
        let blocks = self.mandatory_batch_blocks();
        if blocks == 0 {
            return 0;
        }
        // A standalone batch has one deduction, one slave and 64 images.
        let overhead = SLOT_BYTES + SLAVE_HEADER + SUMMARY_HEADER + WIDTH * BATCH_SIZE;
        let limit = (self.remaining + self.batch_extra).saturating_sub(overhead);
        let ready = public_batch_sizes.filter(|&bytes| bytes <= limit).count();
        self.batch_limit = ready.saturating_sub(blocks - 1).max(1);
        ready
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
        if self.batch_extra == 0 || !self.bodies.is_empty() || tx.signed_payments() != BATCH_SIZE {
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
        let batch = tx.signed_payments() == BATCH_SIZE;
        if batch && self.batches >= self.batch_limit {
            return false;
        }
        let additional = usize::from(self.batches == 0 && batch);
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
        self.batches += usize::from(batch);
        last.transactions.push(tx.clone());
        self.current_bytes += bytes;
        self.remaining -= cost;
        self.fee_budget -= tx.fee();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HISTORY_LIMIT, MAX_HEIGHT, RETAIN, next_height};

    fn packing(height: u64) -> Packing {
        Packing::at_rollover(height, DecimalScale::at_height(height), MAX_BLOCK_BYTES)
    }

    #[test]
    fn only_the_first_ten_blocks_of_later_periods_require_batches() {
        assert_eq!(packing(1).mandatory_batch_blocks(), 0);
        for end in [RETAIN, HISTORY_LIMIT, MAX_HEIGHT] {
            let first = next_height(end);
            for offset in 0..=10 {
                let mut block = packing(first + offset);
                assert_eq!(block.mandatory_batch_blocks(), 10 - offset as usize);
                block.plan_rollover([400_000; 10].into_iter());
                if offset == 10 {
                    assert_eq!(block.batch_limit, usize::MAX);
                } else {
                    assert_eq!(block.batch_limit, 1 + offset as usize);
                }
            }
        }
    }

    #[test]
    fn conserve_scarce_batches_without_waiting_for_more() {
        // Model the available stock with no new arrivals and enough space
        // to pack it all at once. Actual inclusion still checks every proof.
        for initial in 0..=15usize {
            let mut stock = initial;
            let mut mined = 0;
            for offset in 1..=SPEND_AGE {
                let mut block = packing(RETAIN + offset);
                let sizes = std::iter::repeat_n(400_000, stock).chain([MAX_BLOCK_BYTES]);
                let ready = block.plan_rollover(sizes);
                assert_eq!(ready, stock);
                let used = ready.min(block.batch_limit);
                if used == 0 {
                    break;
                }
                stock -= used;
                mined += 1;
            }
            assert_eq!(mined, initial.min(SPEND_AGE as usize));
            assert_eq!(stock, 0);
        }
    }
}

//! Pack whole transactions in priority order, charging the exact wire cost
//! of the signed master and every slave against a single block budget.
use super::{Block, MAX_SLAVES, Slave};
use crate::amount::DecimalScale;
use crate::codec::Encode;
use crate::crypto::curve::WIDTH;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::pool::{HEADER_BYTES, SLOT_BYTES};
use crate::protocol::{
    MIN_BLOCK_OUTPUTS, STRANDS, SpendAges, coinbase_outputs, previous_period, subsidy,
};
use crate::transaction::{BATCH_SIZE, MAX_LEVEL, Transaction, WorkLevel};
use crate::{Hash, Result, require};

pub const SLAVE_TARGET_BYTES: usize = 64 * 1024;
const SLAVE_HEADER: usize = 8 + 2 + 2; // height, transaction count, reserved
const SUMMARY_HEADER: usize = size_of::<Hash>() + 2 + 4; // hash, payment and reward counts, image count
// Every paid ticket carries ID and coverage. First use adds the signed
// summary, a dedicated slave header, a length and the entire verified packet.
#[cfg(feature = "paid-checkpoints")]
pub(crate) fn checkpoint_bytes(receipt: Option<&crate::zerosync::Checkpoint>) -> usize {
    32 + 8
        + receipt.map_or(0, |p| {
            SUMMARY_HEADER + SLAVE_HEADER + 4 + p.as_bytes().len()
        })
}
const TICKET: usize = STRANDS * size_of::<Hash>() + WIDTH + 8;
const REWARD_OUTPUT: usize = 3 * WIDTH + 76 + 8 + 1 + 48; // commitment, delivery, epoch, tag and debit key
// Coinbase total and the mandatory final slave summary are on the master.
const EMPTY_MASTER: usize = 1 + 8 + 8 + TICKET + 8 + HEADER_BYTES + 4 + SUMMARY_HEADER + 2 * WIDTH;
const COINBASE_HEADER: usize = 1 + 8 + 8 + 1; // strand, height, amount, outputs
fn reward_bytes(scale: DecimalScale) -> usize {
    REWARD_OUTPUT + if scale.shortfall() == 0 { 0 } else { 8 }
}

pub(super) fn check_size(count: usize, bytes: usize) -> Result<()> {
    require(count > 0, "empty slave block")?;
    require(
        bytes <= SLAVE_TARGET_BYTES || (count == 1 && bytes <= MAX_BLOCK_BYTES),
        "oversized slave",
    )
}

const STEPS: usize = MAX_LEVEL as usize;

/// All overhead precedes the payments. Each payment must cover the band
/// containing its last byte in wire order. A later payload increases the
/// earlier ceilings by its length, while any extra overhead still counts
/// against every prefix. Keep only the tightest ceiling.
#[derive(Clone, Copy, Default)]
struct SenderBudget {
    payload: usize,
    ceiling: Option<usize>,
}

impl SenderBudget {
    fn add(&mut self, level: WorkLevel, bytes: usize, baseline: usize) {
        let band = baseline * (STEPS + usize::from(level.level())) / STEPS;
        let prior = self.ceiling.unwrap_or(baseline);
        self.ceiling = Some(band.min(prior + bytes));
        self.payload += bytes;
    }

    fn allows(&self, weight: usize, baseline: usize, only_batch: bool) -> bool {
        if weight > MAX_BLOCK_BYTES {
            return false;
        }
        // Keep a single indivisible renewal live on a quiet strand. The
        // exception covers its payload only, never unrelated transactions.
        if only_batch && weight <= super::BATCH_BLOCK_FLOOR {
            return weight <= baseline + self.payload;
        }
        weight <= self.ceiling.unwrap_or(baseline)
    }
}

impl Block {
    pub(crate) fn check_sender_budget(&self, weight: usize, baseline: usize) -> Result<()> {
        if weight <= baseline {
            return Ok(());
        }
        let mut budget = SenderBudget::default();
        for tx in self.transactions() {
            budget.add(tx.work_level(), tx.bytes().len(), baseline);
        }
        let only_batch = self.master().payment_count() == 1 && self.master().renewal_batches() == 1;
        require(
            budget.allows(weight, baseline, only_batch),
            "insufficient sender work for block weight",
        )
    }
}

pub(crate) struct Packing {
    pub(super) height: u64,
    pub(crate) ages: SpendAges,
    pub(super) scale: DecimalScale,
    pub(super) carry: u64,
    pub(super) bodies: Vec<Slave>,
    fee_budget: u64,
    has_migration: bool,
    payment_outputs: usize,
    remaining: usize,
    weight: usize,
    baseline: usize,
    budget: SenderBudget,
    batch_extra: usize,
    priority_left: usize,
    current_bytes: usize,
    target: usize,
}

impl Packing {
    pub(crate) fn for_ticket(
        chain: &crate::ledger::Ledger,
        proof_bytes: usize,
        pays_prover: bool,
    ) -> Self {
        // A ticket can reference a receipt without paying it on this strand.
        let extra = proof_bytes + usize::from(pays_prover) * reward_bytes(chain.next_scale());
        let limit = chain.weight_limit().saturating_sub(extra);
        let mut packing = Self::for_chain(chain, limit);
        packing.weight += extra;
        packing
    }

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
            chain.weight_baseline(),
            chain.next_scale(),
            carry,
        )
    }

    #[cfg(test)]
    pub(crate) fn for_test(height: u64, scale: DecimalScale, limit: usize) -> Self {
        let carry = (height - previous_period(height) - 1) * subsidy(height);
        Self::new(height, limit, limit / 2, scale, carry)
    }

    fn new(height: u64, limit: usize, baseline: usize, scale: DecimalScale, carry: u64) -> Self {
        let carry_bytes = usize::from(carry > 0) * SLOT_BYTES;
        let fixed = EMPTY_MASTER + carry_bytes + SLAVE_HEADER + COINBASE_HEADER;
        let weight = fixed + MIN_BLOCK_OUTPUTS * reward_bytes(scale);
        let remaining = limit.min(MAX_BLOCK_BYTES).saturating_sub(weight);
        Self {
            height,
            scale,
            ages: SpendAges::default(),
            bodies: Vec::new(),
            has_migration: false,
            payment_outputs: 0,
            carry,
            fee_budget: u64::MAX - subsidy(height),
            remaining,
            weight,
            baseline,
            budget: SenderBudget::default(),
            batch_extra: super::BATCH_BLOCK_FLOOR.saturating_sub(2 * baseline),
            priority_left: remaining / 4,
            current_bytes: 0,
            target: SLAVE_TARGET_BYTES,
        }
    }

    pub(crate) fn push_public(&mut self, tx: &Transaction, bytes: usize) -> bool {
        if self.push(tx, bytes, self.remaining) {
            return true;
        }
        // Exceed the standard limit only for an indivisible batch alone.
        // Never spend the priority reservation or merge-mining allowance.
        if self.batch_extra == 0 || !self.bodies.is_empty() || tx.signed_payments() != BATCH_SIZE {
            return false;
        }
        let prior = self.remaining;
        self.remaining += self.batch_extra;
        let accepted = self.push(tx, bytes, self.remaining);
        self.remaining = if accepted { 0 } else { prior };
        accepted
    }

    /// Count a fee-ranked winner toward the local peer review limit only
    /// if its entire incremental wire cost still fits that allowance.
    pub(crate) fn push_priority(&mut self, tx: &Transaction, bytes: usize) -> bool {
        let before = self.remaining;
        let accepted = self.push(tx, bytes, self.priority_left);
        self.priority_left -= before - self.remaining;
        accepted
    }

    // A failed placement never changes the remaining space.
    fn push(&mut self, tx: &Transaction, bytes: usize, limit: usize) -> bool {
        if tx.scale() != self.scale
            || tx.fee() > self.fee_budget
            || tx
                .references()
                .any(|id| !id.eligible_with(self.height, self.ages))
        {
            return false;
        }
        let batch = tx.signed_payments() == BATCH_SIZE;
        let additional = usize::from(!self.has_migration && tx.migration() > 0);
        let start = self.bodies.is_empty() || self.current_bytes + bytes > self.target;
        let mut cost = bytes + WIDTH * tx.images().count() + additional * SLOT_BYTES;
        if start {
            // Reserve the coinbase and room for one optional proof slave.
            if self.bodies.len() + 1 + usize::from(cfg!(feature = "paid-checkpoints")) >= MAX_SLAVES
            {
                return false;
            }
            cost += SLAVE_HEADER + SUMMARY_HEADER;
        }
        // Each added output can replace one already budgeted reward slot.
        // At least one public reward output always remains.
        let outputs = self.payment_outputs + tx.outputs().len();
        let replaced = coinbase_outputs(self.payment_outputs) - coinbase_outputs(outputs);
        let Some(cost) = cost.checked_sub(replaced * reward_bytes(self.scale)) else {
            return false;
        };
        if cost > limit.min(self.remaining) {
            return false;
        }
        let mut budget = self.budget;
        budget.add(tx.work_level(), bytes, self.baseline);
        let weight = self.weight + cost;
        if !budget.allows(weight, self.baseline, batch && self.bodies.is_empty()) {
            return false;
        }
        self.budget = budget;
        self.weight = weight;
        if start {
            self.bodies.push(Slave {
                height: self.height,
                transactions: Vec::new(),
                coinbase: None,
                #[cfg(feature = "paid-checkpoints")]
                evidence: None,
            });
            self.current_bytes = SLAVE_HEADER;
        }
        let last = self.bodies.last_mut().expect("started a slave");
        self.has_migration |= tx.migration() > 0;
        self.payment_outputs = outputs;
        last.transactions.push(tx.clone());
        self.current_bytes += bytes;
        self.remaining -= cost;
        self.fee_budget -= tx.fee();
        true
    }
}

#[cfg(test)]
mod tests;

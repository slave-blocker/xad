//! Pack whole transactions in priority order, charging the exact wire cost
//! of the signed master and every slave against a single block budget.
use super::{Block, MAX_SLAVES, Slave};
use crate::amount::DecimalScale;
use crate::codec::Encode;
use crate::crypto::curve::WIDTH;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::pool::{Ceilings, HEADER_BYTES, RENEWAL_BYTES};
use crate::protocol::{MIN_BLOCK_OUTPUTS, STRANDS, SpendAges, subsidy};
use crate::transaction::{MAX_LEVEL, Transaction, View, WorkLevel};
use crate::{Hash, Result, require};

pub const SLAVE_TARGET_BYTES: usize = 64 * 1024;
const SLAVE_HEADER: usize = 8 + 2 + 2; // height, transaction count, reserved
const SUMMARY_HEADER: usize = size_of::<Hash>() + 2 + 4; // hash, payment and reward counts, image count
// Every paid ticket carries ID and coverage. First use adds the signed
// summary, a dedicated slave header, a length and the entire verified packet.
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
    ceiling: Option<usize>,
}

impl SenderBudget {
    fn add(&mut self, level: WorkLevel, bytes: usize, baseline: usize) {
        let band = baseline * (STEPS + usize::from(level.level())) / STEPS;
        let prior = self.ceiling.unwrap_or(baseline);
        self.ceiling = Some(band.min(prior + bytes));
    }

    fn allows(&self, weight: usize, baseline: usize) -> bool {
        if weight > MAX_BLOCK_BYTES {
            return false;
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
        require(
            budget.allows(weight, baseline),
            "insufficient sender work for block weight",
        )
    }
}

pub(crate) struct Packing<'a> {
    chain: Option<&'a crate::ledger::Ledger>,
    pub(super) renewals: Ceilings,
    prover: u64,
    pub(super) height: u64,
    pub(crate) ages: SpendAges,
    pub(super) scale: DecimalScale,
    pub(super) bodies: Vec<Slave>,
    fee_budget: u64,
    remaining: usize,
    weight: usize,
    baseline: usize,
    budget: SenderBudget,
    priority_left: usize,
    current_bytes: usize,
    target: usize,
}

impl<'a> Packing<'a> {
    pub(crate) fn for_ticket(
        chain: &'a crate::ledger::Ledger,
        proof_bytes: usize,
        prover: crate::protocol::ProofRewards,
    ) -> Self {
        // A ticket can reference a receipt without paying it on this strand.
        let extra = proof_bytes + prover.outputs() * reward_bytes(chain.next_scale());
        let limit = chain.weight_limit().saturating_sub(extra);
        let mut packing = Self::for_chain(chain, limit);
        packing.weight += extra;
        packing.prover = prover.total();
        packing
    }

    pub(crate) fn for_chain(chain: &'a crate::ledger::Ledger, limit: usize) -> Self {
        let height = chain.next_height();
        let mut packing = Self::new(height, limit, chain.weight_baseline(), chain.next_scale());
        packing.chain = Some(chain);
        packing
    }

    fn new(height: u64, limit: usize, baseline: usize, scale: DecimalScale) -> Self {
        let fixed = EMPTY_MASTER + SLAVE_HEADER + COINBASE_HEADER;
        let weight = fixed + MIN_BLOCK_OUTPUTS * reward_bytes(scale);
        let remaining = limit.min(MAX_BLOCK_BYTES).saturating_sub(weight);
        Self {
            chain: None,
            renewals: Ceilings::default(),
            prover: 0,
            height,
            scale,
            ages: SpendAges::default(),
            bodies: Vec::new(),
            fee_budget: u64::MAX - subsidy(height),
            remaining,
            weight,
            baseline,
            budget: SenderBudget::default(),
            priority_left: remaining / 4,
            current_bytes: 0,
            target: SLAVE_TARGET_BYTES,
        }
    }

    pub(crate) fn push_public(&mut self, tx: &Transaction, bytes: usize) -> bool {
        self.push(tx, bytes, self.remaining)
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
        // The relay size includes proof bytes. They count against master
        // weight once, but are never part of a slave's 64 KiB budget.
        let Some(payload) = bytes.checked_sub(tx.limit_bytes()) else {
            return false;
        };
        let first = self.renewals.minimum() == 0 && tx.is_renewal();
        let start = self.bodies.is_empty() || self.current_bytes + payload > self.target;
        let mut cost = bytes
            + WIDTH * tx.images().count()
            + usize::from(tx.is_renewal())
            + usize::from(first) * RENEWAL_BYTES;
        if start {
            // Reserve the coinbase and room for one optional proof slave.
            if self.bodies.len() + 2 >= MAX_SLAVES {
                return false;
            }
            cost += SLAVE_HEADER + SUMMARY_HEADER;
        }
        if cost > limit.min(self.remaining) {
            return false;
        }
        let mut budget = self.budget;
        budget.add(tx.work_level(), payload, self.baseline);
        let weight = self.weight + cost;
        if !budget.allows(weight, self.baseline) {
            return false;
        }
        if tx.is_renewal() {
            let Some(chain) = self.chain else {
                return false;
            };
            let mut next = self.renewals.clone();
            if next
                .include(
                    tx.possible_sources(0),
                    tx.fee(),
                    tx.limit.as_ref().map(|p| p.upper),
                    self.scale,
                    |id| chain.renewal_source(id),
                )
                .is_err()
            {
                return false;
            }
            let Ok(high) = next.upper(self.scale) else {
                return false;
            };
            if !chain.renewals_fit(next.minimum(), high, self.ages, self.prover) {
                return false;
            }
            self.renewals = next;
        }
        self.budget = budget;
        self.weight = weight;
        if start {
            self.bodies.push(Slave {
                height: self.height,
                transactions: Vec::new(),
                coinbase: None,
                evidence: None,
            });
            self.current_bytes = SLAVE_HEADER;
        }
        let last = self.bodies.last_mut().expect("started a slave");
        last.transactions.push(tx.clone());
        self.current_bytes += payload;
        self.remaining -= cost;
        self.fee_budget -= tx.fee();
        true
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/block/packing.rs");

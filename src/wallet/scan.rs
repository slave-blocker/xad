//! Local lower bounds on claims. A silent scan cannot certify hidden amounts.
mod bounds;
mod denominations;
mod matching;
mod maturity;
mod payments;
mod ranked;

pub use bounds::{SaleBound, sale_bound};

use super::Wallet;
use crate::amount::DecimalScale;
use crate::block::SignedMaster;
use crate::ledger::Ledger;
use crate::output::{Output, Role};
use crate::protocol::{
    FIRST_PAYMENT_INDEX, OutputId, RETAIN, previous_period, reward_share, subsidy,
};
use crate::{Error, Result};
use std::collections::{BTreeMap, VecDeque};

/// A warning contains a public height and a category. No output IDs,
/// wallet amounts, keys or links between spends are included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanWarning {
    pub height: u64,
    pub reason: &'static str,
}

/// Private, local review. A confirmed ordinary debit need not be unauthorized.
/// Claim and refund of shared swap locks are excluded from this history.
#[derive(Default)]
pub struct ScanReport {
    pub warning: Option<ScanWarning>,
    /// Number of this wallet's ordinary inputs spent at each retained height.
    pub ordinary_spends: BTreeMap<u64, usize>,
    pub pruned_masters: usize,
}

fn warning(height: u64, reason: &'static str) -> Option<ScanWarning> {
    Some(ScanWarning { height, reason })
}

fn renewal_backing(master: &SignedMaster) -> u128 {
    u128::from(master.pool().renewal_ceiling())
}

// Balances are queried by physical label. After a wrap the older pool
// has a numerically larger label than the current tip.
fn receipt_pool(height: u64, tip: u64) -> u64 {
    let start = previous_period(height);
    if start == previous_period(tip) {
        tip
    } else {
        start + RETAIN
    }
}

#[derive(Default, Clone, Copy)]
struct Changes {
    payment_receipts: u128,
    largest_payment_output: u64,
    mined: u128,
    // Older rewards owned by this wallet, rounded separately at the cut.
    adjusted_mined: u128,
    spent: u128,
    migrated: u128,
    deviations: denominations::Changes,
}

#[derive(Default)]
struct Observations {
    changes: BTreeMap<u64, Changes>,
    live: BTreeMap<u64, u128>,
    receipts: BTreeMap<OutputId, u64>,
}

impl Wallet {
    /// Check the selected confirmed history locally, even with pruned slaves.
    /// A replay error means the check could not establish public backing.
    pub fn scan_for_scammers(&self, chain: &Ledger) -> Result<Option<ScanWarning>> {
        Ok(self.scan_report(chain)?.warning)
    }

    /// Also surface value-conserving debits for the owner to review. Keep
    /// collecting these even if an earlier payment raised a warning.
    pub fn scan_report(&self, chain: &Ledger) -> Result<ScanReport> {
        chain.audit_supply()?;
        let mut seen = Observations::default();
        let mut held = BTreeMap::new();
        let mut report = ScanReport {
            pruned_masters: chain
                .masters()
                .filter(|m| chain.payment_block(m.height()).is_none())
                .count(),
            ..ScanReport::default()
        };
        for (id, output) in chain.outputs() {
            let Some((amount, spent)) = self.observed_output(chain, id, output) else {
                continue;
            };
            if spent.is_none() {
                held.insert(id, amount);
            }
            if let Some(at) = spent.filter(|_| output.terms().is_none()) {
                *report.ordinary_spends.entry(at).or_default() += 1;
            }
            if report.warning.is_none() {
                report.warning = seen.record(chain, id, amount, spent)?;
            }
        }
        if report.warning.is_none() {
            report.warning = seen.check(chain)?;
        }
        if report.warning.is_none()
            && let Err((height, issue)) = chain.review_trail(&held, &seen.receipts)
        {
            report.warning = warning(height, issue.0);
        }
        Ok(report)
    }

    fn observed_output(
        &self,
        chain: &Ledger,
        id: OutputId,
        output: &Output,
    ) -> Option<(u64, Option<u64>)> {
        let open = |role| output.open(&self.account, chain.strand(), role);
        if output.terms().is_some() {
            // Claim and refund are two deliveries of one conditional amount.
            let opening = open(Role::Claim).or_else(|| open(Role::Refund))?;
            return Some((opening.amount, chain.settlement_height(id)));
        }
        let opening = open(Role::Ordinary)?;
        Some((opening.amount, super::spent_at(chain, &opening)))
    }
}

impl Observations {
    fn record(
        &mut self,
        chain: &Ledger,
        id: OutputId,
        amount: u64,
        spent: Option<u64>,
    ) -> Result<Option<ScanWarning>> {
        let height = id.height;
        let change = self.changes.entry(height).or_default();
        if id.index < FIRST_PAYMENT_INDEX {
            let expected = chain
                .master(height)
                .and_then(|master| master.reward_amount(id.index))
                .ok_or(Error("missing reward output"))?;
            if amount != expected {
                return Ok(warning(
                    height,
                    "wallet reward differs from public allocation",
                ));
            }
            change.mined += u128::from(amount);
        } else {
            self.receipts.insert(id, amount);
            change.payment_receipts += u128::from(amount);
            change.largest_payment_output = change.largest_payment_output.max(amount);
            change.deviations.received += denominations::distance(height, amount);
        }
        if let Some(at) = spent {
            let spending = chain.master(at).ok_or(Error("missing spending master"))?;
            if !id.eligible_with(at, spending.spend_ages()) {
                return Ok(warning(
                    at,
                    "wallet output spent outside its eligible heights",
                ));
            }
            if previous_period(at) == previous_period(height) {
                let debit = self.changes.entry(at).or_default();
                debit.spent += u128::from(amount);
                if id.index >= FIRST_PAYMENT_INDEX {
                    debit.deviations.spent += denominations::distance(height, amount);
                }
                return Ok(None);
            }
        }

        // At most two periods survive. A spend between retained periods
        // uses the same reduction as the tip. Round each opening separately.
        let adjusted = DecimalScale::at_height(height).value_at(amount, chain.next_scale())?;
        if id.index < FIRST_PAYMENT_INDEX {
            change.adjusted_mined += u128::from(adjusted);
        }
        if let Some(at) = spent {
            self.changes.entry(at).or_default().migrated += u128::from(adjusted);
        } else {
            let pool = receipt_pool(height, chain.height());
            *self.live.entry(pool).or_default() += u128::from(adjusted);
        }
        Ok(None)
    }

    fn check(&self, chain: &Ledger) -> Result<Option<ScanWarning>> {
        let mut period = Period::default();
        let mut known_excess = 0u128;
        for master in chain.masters() {
            let height = master.height();
            let boundary = previous_period(height);
            if height == boundary + 1 {
                period = Period::default();
                known_excess = 0;
            }
            let change = self.changes.get(&height).copied().unwrap_or_default();
            let pool = master.pool();
            if pool.renewal_count() > 0 {
                let debit = chain
                    .spend_debit(height)
                    .ok_or(Error("missing renewal debit"))?;
                let known = u128::from(debit.previous).max(change.migrated);
                known_excess += known.saturating_sub(u128::from(pool.renewal_minimum()));
            }
            if change.migrated > renewal_backing(master) {
                return Ok(warning(height, "known older spends exceed renewal backing"));
            }
            if pool.fees().checked_add(subsidy(height)) != Some(master.reward()) {
                return Ok(warning(height, "reward differs from subsidy plus fees"));
            }
            if let Some(issue) = period.check(master, change) {
                return Ok(Some(issue));
            }
            if let Some(issue) = self.check_payments(chain, master, change, &mut period) {
                return Ok(Some(issue));
            }
            let limits = match period.limits(chain, master) {
                Ok(limits) => limits,
                Err(error) => return Ok(warning(height, error.0)),
            };
            if change.largest_payment_output > limits.output {
                return Ok(warning(
                    height,
                    "receipt exceeds the largest mature funding amount",
                ));
            }
            if change.payment_receipts > u128::from(limits.batch) {
                return Ok(warning(
                    height,
                    "receipts and fees exceed mature funding for this master",
                ));
            }
            if let Some(issue) = self.check_window(height, &limits.window) {
                return Ok(Some(issue));
            }
            // Tighten even an unopened output's ceiling for future rings.
            if let Some(unseen) = period.unseen.last_mut() {
                *unseen = (*unseen).min(limits.output);
            }
            if let Some(issue) = period
                .denominations
                .check(master, change.deviations, &limits)?
            {
                return Ok(Some(issue));
            }
        }
        // A wallet may know more than the public minimum moved.
        // Tighten the older side by that excess and check the joint stock.
        if self.live.values().sum::<u128>() > u128::from(chain.supply().remaining.high) {
            return Ok(warning(
                chain.height(),
                "unspent wallet claims exceed live backing",
            ));
        }
        for (&height, &claims) in &self.live {
            let available = chain
                .pool_bounds(height)
                .ok_or(Error("missing live pool"))?;
            let extra = if height == chain.height() {
                0
            } else {
                known_excess
            };
            if claims + extra > u128::from(available.high) {
                return Ok(warning(height, "unspent wallet claims exceed live pool"));
            }
        }
        self.check_older_rewards(chain, known_excess)
    }

    // At a rollover the last rewards of the older period are still locked.
    // Walk back from the tip, undoing the minimum moved and the subset
    // of spends we saw. Add other miners' rewards as they become immature.
    fn check_older_rewards(
        &self,
        chain: &Ledger,
        known_excess: u128,
    ) -> Result<Option<ScanWarning>> {
        let Some(start) = super::older_period(chain.first_height(), chain.height()) else {
            return Ok(None);
        };
        let boundary = start + RETAIN;
        let Some(balance) = chain.pool_bounds(boundary) else {
            // Genesis or a pool already discarded at the cutoff.
            return Ok(None);
        };
        let Some(mut available) = u128::from(balance.high).checked_sub(known_excess) else {
            return Ok(warning(boundary, "older spends exceed available backing"));
        };
        let mut required = self.live.get(&boundary).copied().unwrap_or_default();
        let mut reward_height = boundary;
        let current = previous_period(chain.height());
        for master in chain
            .masters()
            .rev()
            .take_while(|m| previous_period(m.height()) == current)
        {
            let height = master.height();
            let locked = master.spend_ages().reward.saturating_sub(height - current);
            while reward_height > boundary - locked {
                let reward = chain.master(reward_height).ok_or(Error("missing reward"))?;
                let total = DecimalScale::at_height(reward_height).reward_at(
                    reward.reward(),
                    reward.reward_outputs(),
                    chain.next_scale(),
                )? + reward
                    .proof_rewards()
                    .value_at(reward_height, chain.next_scale())?;
                // Held receipts and reversed migrations already account for
                // the wallet's own slots, even if it owns only part of a split.
                let own = self
                    .changes
                    .get(&reward_height)
                    .map_or(0, |c| c.adjusted_mined);
                required += u128::from(total)
                    .checked_sub(own)
                    .ok_or(Error("wallet rewards exceed public allocation"))?;
                reward_height -= 1;
            }
            if required > available {
                return Ok(warning(
                    height,
                    "renewals leave too little for older claims and immature rewards",
                ));
            }
            let spent = self.changes.get(&height).map_or(0, |c| c.migrated);
            available += if master.renewal_count() > 0 {
                let debit = chain
                    .spend_debit(height)
                    .ok_or(Error("missing renewal debit"))?;
                u128::from(debit.previous).max(spent)
            } else {
                renewal_backing(master)
            };
            required += spent;
        }
        Ok(None)
    }
}

/// Within one period the new credit backs all surviving claims, including
/// the entire reward until it matures. Exclude our own reward from the
/// additional public minimum because it is already in the wallet total.
#[derive(Default)]
struct Period {
    credit: u64,
    wallet: u128,
    locked: u128,
    own_locked: u128,
    rewards: VecDeque<(u64, usize, u128, crate::protocol::ProofRewards)>,
    mature_provers: usize,
    bootstrap_inputs: usize,
    // One ceiling per height in this period, starting just after its boundary.
    unseen: Vec<u64>,
    // Minimum value in other people's payment outputs that cannot mature yet.
    locked_payments: VecDeque<u128>,
    // Two independent necessary conditions for the same payments.
    funding: matching::Funding,
    ranked: matching::Funding,
    denominations: denominations::Budget,
    maturity: maturity::Maturity,
}

impl Period {
    fn advance_with_prover(
        &mut self,
        height: u64,
        age: u64,
        reward: u64,
        outputs: usize,
        mined: u128,
        prover: crate::protocol::ProofRewards,
    ) {
        // One ticket can release multiple past masters. Remove each once,
        // including every share of a split coinbase in the funding bounds.
        while self.rewards.len() >= age as usize {
            let (total, count, own, bonus) =
                self.rewards.pop_front().expect("nonempty reward window");
            self.locked -= u128::from(total) + u128::from(bonus.total());
            for value in [bonus.checkpoint(), bonus.conservation()] {
                if value > 0 {
                    self.mature_provers += 1;
                    self.denominations.mature(height, value);
                    self.maturity.add(value, 1);
                }
            }
            self.own_locked -= own;
            for slot in 0..count as u32 {
                let amount = reward_share(total, count, slot).expect("validated reward slot");
                self.denominations.mature(height, amount);
                self.maturity.add(amount, 1);
            }
        }
        self.rewards.push_back((reward, outputs, mined, prover));
        self.locked += u128::from(reward) + u128::from(prover.total());
        self.own_locked += mined;
    }

    fn advance_master(&mut self, master: &SignedMaster, mined: u128) {
        let issued = subsidy(master.height()) + master.prover_reward();
        self.credit =
            crate::amount::CAPACITY.min(self.credit + issued + master.pool().renewal_ceiling());
        self.advance_with_prover(
            master.height(),
            master.spend_ages().reward,
            master.reward(),
            master.reward_outputs(),
            mined,
            master.proof_rewards(),
        );
    }

    fn check(&mut self, master: &SignedMaster, change: Changes) -> Option<ScanWarning> {
        let height = master.height();
        self.advance_master(master, change.mined);
        let credit = self.credit;
        if self.locked > u128::from(credit) {
            return warning(height, "fees exceed potentially mature backing");
        }
        let Some(remaining) = self.wallet.checked_sub(change.spent) else {
            return warning(height, "known spends exceed earlier wallet receipts");
        };
        self.wallet = remaining + change.mined + change.payment_receipts;
        let required = self.wallet + self.locked - self.own_locked;
        if required > u128::from(credit) {
            return warning(
                height,
                "known claims and immature rewards exceed pool credit",
            );
        }
        // An unseen output created now could use at most the unaccounted
        // balance at this height. Later subsidies cannot fund it retroactively.
        self.unseen.push(credit - required as u64);
        None
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/wallet/scan.rs");

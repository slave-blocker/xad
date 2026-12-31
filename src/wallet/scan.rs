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
    let boundary = previous_period(master.height());
    master
        .pool()
        .deductions()
        .find(|&(source, _)| source == boundary)
        .map_or(0, |(_, amount)| u128::from(amount))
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
        let mut slack = 0u128;
        for master in chain.masters() {
            let height = master.height();
            let boundary = previous_period(height);
            if height == boundary + 1 {
                period = Period::default();
                slack = 0;
            }
            let change = self.changes.get(&height).copied().unwrap_or_default();
            let pool = master.pool();
            if pool.has_reservations() {
                let debit = chain
                    .spend_debit(height)
                    .ok_or(Error("missing renewal debit"))?;
                let known = u128::from(debit.previous).max(change.migrated);
                slack += renewal_backing(master).saturating_sub(known);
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
        // The reservation debited from the older pool can exceed the
        // actual spend. Those atoms may still back other old receipts.
        // Count that uncertainty only on the older side, and check both
        // sides together against the single public stock.
        if self.live.values().sum::<u128>() > u128::from(chain.supply().remaining) {
            return Ok(warning(
                chain.height(),
                "unspent wallet claims exceed live backing",
            ));
        }
        for (&height, &claims) in &self.live {
            let available = chain
                .pool_balance(height)
                .ok_or(Error("missing live pool"))?;
            let extra = if height == chain.height() { 0 } else { slack };
            if claims > u128::from(available) + extra {
                return Ok(warning(height, "unspent wallet claims exceed live pool"));
            }
        }
        self.check_older_rewards(chain, slack)
    }

    // At a rollover the last rewards of the older period are still locked.
    // Walk back from the tip, undoing each renewal reservation and the subset
    // of spends we saw. Add other miners' rewards as they become immature.
    fn check_older_rewards(&self, chain: &Ledger, slack: u128) -> Result<Option<ScanWarning>> {
        let Some(start) = super::older_period(chain.first_height(), chain.height()) else {
            return Ok(None);
        };
        let boundary = start + RETAIN;
        let Some(balance) = chain.pool_balance(boundary) else {
            // Genesis or a pool already discarded at the cutoff.
            return Ok(None);
        };
        let mut available = u128::from(balance) + slack;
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
                )? + DecimalScale::at_height(reward_height)
                    .value_at(reward.prover_reward(), chain.next_scale())?;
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
            available += if master.pool().has_reservations() {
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
    wallet: u128,
    locked: u128,
    own_locked: u128,
    rewards: VecDeque<(u64, usize, u128, u64)>,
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
    #[cfg(test)]
    fn advance_rewards(&mut self, height: u64, age: u64, reward: u64, outputs: usize, mined: u128) {
        self.advance_with_prover(height, age, reward, outputs, mined, 0)
    }

    fn advance_with_prover(
        &mut self,
        height: u64,
        age: u64,
        reward: u64,
        outputs: usize,
        mined: u128,
        prover: u64,
    ) {
        // One ticket can release multiple past masters. Remove each once,
        // including every share of a split coinbase in the funding bounds.
        while self.rewards.len() >= age as usize {
            let (total, count, own, bonus) =
                self.rewards.pop_front().expect("nonempty reward window");
            self.locked -= u128::from(total) + u128::from(bonus);
            if bonus > 0 {
                self.mature_provers += 1;
                self.denominations.mature(height, bonus);
                self.maturity.add(bonus, 1);
            }
            self.own_locked -= own;
            for slot in 0..count as u32 {
                let amount = reward_share(total, count, slot).expect("validated reward slot");
                self.denominations.mature(height, amount);
                self.maturity.add(amount, 1);
            }
        }
        self.rewards.push_back((reward, outputs, mined, prover));
        self.locked += u128::from(reward) + u128::from(prover);
        self.own_locked += mined;
    }

    fn check(&mut self, master: &SignedMaster, change: Changes) -> Option<ScanWarning> {
        let height = master.height();
        let credit = master.pool().created();
        self.advance_with_prover(
            height,
            master.spend_ages().reward,
            master.reward(),
            master.reward_outputs(),
            change.mined,
            master.prover_reward(),
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        HISTORY_LIMIT, LOOP_START, MAX_HEIGHT, REWARD_AGE, SPEND_AGE, TAIL_SUBSIDY,
        coinbase_outputs,
    };

    #[test]
    fn wrapped_receipts_stay_in_their_physical_pool() {
        let tip = LOOP_START + 22;
        assert_eq!(receipt_pool(MAX_HEIGHT - 30, tip), MAX_HEIGHT);
        assert_eq!(receipt_pool(LOOP_START - 30, tip), LOOP_START);
        assert_eq!(receipt_pool(LOOP_START + 1, tip), tip);
        assert_eq!(receipt_pool(MAX_HEIGHT - 1, MAX_HEIGHT), MAX_HEIGHT);
    }

    #[test]
    fn confirmations_release_multiple_payment_ceilings_once() -> Result<()> {
        let mut period = Period::default();
        let moved = |value| maturity::Activity {
            inputs: 1,
            payments: 1,
            outputs: 1,
            moved: value,
            fees: 0,
        };
        period.payment_limits(SPEND_AGE, 100, moved(100))?;
        period.payment_limits(SPEND_AGE, 300, moved(200))?;
        let third = period.payment_limits(2, 350, moved(50))?;
        assert_eq!(third.window.length, 2);
        assert_eq!(third.window.mature_total(2), 100);
        let fourth = period.payment_limits(1, 350, maturity::Activity::default())?;
        assert_eq!(fourth.window.mature_total(2), 300);
        for age in 2..=SPEND_AGE {
            let limits = period.payment_limits(age, 350, maturity::Activity::default())?;
            assert_eq!(limits.window.mature_total(2), 300);
        }
        Ok(())
    }

    #[test]
    fn early_reward_releases_count_each_slot_once() -> Result<()> {
        let mut period = Period::default();
        let first = HISTORY_LIMIT + 1;
        let share = TAIL_SUBSIDY / coinbase_outputs(0) as u64;
        for i in 0..2 {
            period.advance_rewards(
                first + i,
                REWARD_AGE,
                TAIL_SUBSIDY,
                coinbase_outputs(0),
                share.into(),
            );
        }
        assert_eq!(period.locked, 2 * u128::from(TAIL_SUBSIDY));
        assert_eq!(period.own_locked, 2 * u128::from(share));

        // The legacy split has eleven slots. The paid network keeps
        // sixteen miner slots even when ordinary payments are included.
        let (largest, pair) = if cfg!(feature = "paid-checkpoints") {
            (376, 752)
        } else {
            (547, 1093)
        };
        let activity = maturity::Activity {
            inputs: 3,
            payments: 3,
            outputs: 5,
            moved: 0,
            fees: 7,
        };
        period.advance_rewards(first + 2, 1, TAIL_SUBSIDY + 7, coinbase_outputs(5), largest);
        assert_eq!(period.locked, 6007);
        assert_eq!(period.own_locked, largest);
        let limits = period.payment_limits(SPEND_AGE, 3 * TAIL_SUBSIDY, activity)?;
        assert_eq!(limits.batch, 3 * share - 7);
        assert_eq!(limits.output, share);

        // No subsequent release can add the largest share twice.
        for age in 1..=REWARD_AGE {
            period.advance_rewards(first + 2 + age, age, TAIL_SUBSIDY, coinbase_outputs(0), 0);
            assert_eq!(period.locked, u128::from(age * TAIL_SUBSIDY));
            assert_eq!(period.own_locked, 0);
            let limits = period.payment_limits(
                age.min(SPEND_AGE),
                (3 + age) * TAIL_SUBSIDY,
                maturity::Activity::default(),
            )?;
            assert_eq!(limits.window.mature_total(2), pair);
        }
        Ok(())
    }

    #[test]
    fn quiet_period_unlocks_exact_individual_reward_amounts() -> Result<()> {
        let mut period = Period::default();
        for offset in 0..=2 * REWARD_AGE {
            let height = HISTORY_LIMIT + 1 + offset;
            let mut activity = maturity::Activity::default();
            if offset == REWARD_AGE {
                // Five payment outputs accompany the 6,007-atom miner reward.
                activity.inputs = 3;
                activity.payments = 3;
                activity.outputs = 5;
                activity.fees = 7;
            } else if offset == 2 * REWARD_AGE {
                activity.inputs = 2;
                activity.payments = 1;
                activity.outputs = 1;
            }
            let reward = TAIL_SUBSIDY + activity.fees as u64;
            period.advance_rewards(
                height,
                REWARD_AGE,
                reward,
                coinbase_outputs(activity.outputs),
                0,
            );
            let credit = (offset + 1) * TAIL_SUBSIDY;
            let limits = period.payment_limits(SPEND_AGE, credit, activity)?;
            if offset == REWARD_AGE {
                assert_eq!(limits.batch, 3 * 375 - 7);
                assert_eq!(limits.output, 375);
            } else if offset == 2 * REWARD_AGE {
                assert_eq!(
                    limits.output,
                    if cfg!(feature = "paid-checkpoints") {
                        376 + 376
                    } else {
                        547 + 546
                    }
                );
            } else {
                assert_eq!(limits.batch, 0);
            }
        }
        Ok(())
    }
}

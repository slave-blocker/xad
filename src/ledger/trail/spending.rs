//! An upper bound on funds available at the start of the next master.
//! A spend moves funds into a timed hold. It creates no additional XAD.
use super::{Trail, records::Frame};
use crate::amount::{DecimalScale, Ratio};
use crate::ledger::{Ledger, PoolLedger};
use crate::protocol::{SpendAges, previous_period};
use crate::{Error, Result, require};

/// Gross debit minima in the units of the master that paid them.
/// Private renewals contribute their fee and one guaranteed net atom.
/// The signed master limits the combined renewal amount.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Spend {
    pub previous: u64,
    pub current_minimum: u64,
    pub payment_minimum: u64,
}

impl Spend {
    pub(super) fn include(&mut self, moved: u64, fee: u64, payments: u64) -> Result<()> {
        let gross = payments
            .checked_add(fee)
            .ok_or(Error("payment debit overflow"))?;
        let current = gross
            .checked_sub(moved)
            .ok_or(Error("migration exceeds payment debit"))?;
        self.previous = self
            .previous
            .checked_add(moved)
            .ok_or(Error("migration overflow"))?;
        self.current_minimum = self
            .current_minimum
            .checked_add(current)
            .ok_or(Error("spend pool overflow"))?;
        self.payment_minimum = self
            .payment_minimum
            .checked_add(payments)
            .ok_or(Error("payment reserve overflow"))?;
        Ok(())
    }
}

/// Public bounds immediately before processing height `next_height`.
/// The two spend ceilings are subsets of the existing backing.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct SpendPool {
    pub next_height: u64,
    pub backing: u64,
    pub locked_rewards: u64,
    pub locked_payments_minimum: u64,
    pub previous_ceiling: u64,
    pub current_ceiling: u64,
}

impl SpendPool {
    pub(super) fn check(&self, spend: Spend) -> Result<()> {
        require(
            spend.previous <= self.previous_ceiling,
            "migration exceeds previous spend pool",
        )?;
        require(
            spend.current_minimum <= self.current_ceiling,
            "debit exceeds current spend pool",
        )?;
        let required = u128::from(spend.previous)
            + u128::from(spend.current_minimum)
            + u128::from(self.locked_rewards)
            + u128::from(self.locked_payments_minimum);
        require(
            required <= u128::from(self.backing),
            "combined debits exceed backing",
        )
    }
}

fn payment_hold(frame: &Frame, scale: DecimalScale) -> u64 {
    let source = DecimalScale::at_height(frame.height);
    if source.epoch() == scale.epoch() {
        return frame.debit.payment_minimum;
    }
    reduced_hold(frame, scale.ratio())
}

fn reduced_hold(frame: &Frame, ratio: Ratio) -> u64 {
    let amount = frame.debit.payment_minimum;
    if ratio.kept == ratio.before {
        return amount;
    }
    // The sum of n separately rounded outputs can trail the rounded
    // total by at most n-1 atoms. No payment is assumed to be positive.
    let slack = u64::from(frame.payment_outputs().saturating_sub(1));
    ratio.divide(amount).0.saturating_sub(slack)
}

impl Trail {
    pub(in crate::ledger) fn spend_pool(
        &self,
        next_height: u64,
        ages: SpendAges,
        pools: &PoolLedger,
    ) -> Result<SpendPool> {
        let boundary = previous_period(next_height);
        let backing = pools.supply().remaining.high;
        let previous_ceiling = pools.previous().high;
        let mut pool = SpendPool {
            next_height,
            backing,
            previous_ceiling,
            current_ceiling: pools.current().high,
            ..SpendPool::default()
        };
        let scale = pools.scale(next_height);
        for frame in self.frames.iter().rev() {
            let age = crate::protocol::distance(frame.height, next_height)
                .ok_or(Error("spend pool order"))?;
            if age >= ages.reward.max(ages.payment) {
                break;
            }
            // Round each still-locked reward slot separately at the cut.
            let reward = if age < ages.reward {
                DecimalScale::at_height(frame.height).reward_at(
                    frame.reward,
                    frame.reward_outputs(),
                    scale,
                )? + DecimalScale::at_height(frame.height).value_at(frame.prover, scale)?
            } else {
                0
            };
            let held = if age < ages.payment {
                payment_hold(frame, scale)
            } else {
                0
            };
            let remaining = if previous_period(frame.height) != boundary {
                &mut pool.previous_ceiling
            } else {
                &mut pool.current_ceiling
            };
            *remaining = remaining
                .checked_sub(reward)
                .and_then(|n| n.checked_sub(held))
                .ok_or(Error("immature obligations exceed spend pool"))?;
            pool.locked_rewards += reward;
            pool.locked_payments_minimum += held;
        }
        Ok(pool)
    }
}

impl Ledger {
    pub fn spend_pool(&self) -> Result<SpendPool> {
        self.trail
            .spend_pool(self.next_height(), self.next_spend_ages(), &self.pools)
    }

    pub fn spend_debit(&self, height: u64) -> Option<Spend> {
        Some(super::frame_at(&self.trail.frames, height)?.debit)
    }
}

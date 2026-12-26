//! An upper bound on funds available at the start of the next master.
//! A spend moves funds into a timed hold. It creates no additional XAD.
use super::{Trail, records::Frame};
use crate::amount::{DecimalScale, Ratio};
use crate::ledger::{Ledger, PoolLedger};
use crate::protocol::{REWARD_AGE, SpendAges, previous_period};
use crate::{Error, Result, require};

/// Gross public debits, in the units of the master that paid them.
/// Current-period turnover can be hidden, so its debit is a minimum.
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
    pub(super) fn spend_pool(
        &self,
        next_height: u64,
        ages: SpendAges,
        pools: &PoolLedger,
    ) -> Result<SpendPool> {
        let boundary = previous_period(next_height);
        let backing = pools.supply().remaining;
        let previous_ceiling = pools.pool_balance(boundary).unwrap_or(0);
        let mut pool = SpendPool {
            next_height,
            backing,
            previous_ceiling,
            current_ceiling: backing
                .checked_sub(previous_ceiling)
                .ok_or(Error("excess previous backing"))?,
            ..SpendPool::default()
        };
        let scale = pools.scale(next_height);
        // Old-period outputs already released before the boundary may
        // have been spent. Do not count those same obligations again.
        let mut locks = ages;
        let mut period = boundary;
        for frame in self.frames.iter().rev() {
            let age = crate::protocol::distance(frame.height, next_height)
                .ok_or(Error("spend pool order"))?;
            if age >= REWARD_AGE {
                break;
            }
            if previous_period(frame.height) != period {
                period = previous_period(frame.height);
                locks = SpendAges::default();
            }
            // Round each still-locked reward slot separately at the cut.
            let reward = if age < locks.reward {
                DecimalScale::at_height(frame.height).reward_at(
                    frame.reward,
                    frame.reward_outputs(),
                    scale,
                )? + DecimalScale::at_height(frame.height).value_at(frame.prover, scale)?
            } else {
                0
            };
            let held = if age < locks.payment {
                payment_hold(frame, scale)
            } else {
                0
            };
            let prior = frame.ages.later(age);
            locks.payment = locks.payment.min(prior.payment);
            locks.reward = locks.reward.min(prior.reward);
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

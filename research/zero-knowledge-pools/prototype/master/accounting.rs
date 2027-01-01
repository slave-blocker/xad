//! One set of linear operations, evaluated privately on openings and
//! independently by validators on points. No field arithmetic on amounts.
use super::*;
use std::collections::VecDeque;
use std::ops::{Add, Sub};

pub(super) trait Number: Clone + Add<Output = Self> + Sub<Output = Self> {
    fn public(amount: u64) -> Self;
}

impl Number for Point {
    fn public(amount: u64) -> Self {
        if amount == 0 {
            Point::IDENTITY
        } else {
            *H * scalar(amount)
        }
    }
}

#[derive(Clone, ZeroizeOnDrop)]
pub(super) struct Secret {
    pub atoms: i128,
    pub mask: Scalar,
}

impl Secret {
    pub fn amount(&self) -> Result<u64> {
        u64::try_from(self.atoms).map_err(|_| Error("negative or oversized master amount"))
    }

    pub fn point(&self) -> Result<Point> {
        Ok(commitment(self.amount()?, self.mask))
    }
}

impl Number for Secret {
    fn public(amount: u64) -> Self {
        Self {
            atoms: amount.into(),
            mask: Scalar::ZERO,
        }
    }
}

impl Add for Secret {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            atoms: self.atoms + rhs.atoms,
            mask: self.mask + rhs.mask,
        }
    }
}

impl Sub for Secret {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self {
            atoms: self.atoms - rhs.atoms,
            mask: self.mask - rhs.mask,
        }
    }
}

/// Public facts only. In an active period no secret amount decides the
/// next reported shortfall. In a quiet one, the rewards determine it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Calendar {
    pub tip: u64,
    pub issued: u64,
    pub active: bool,
    pub shortfall: u64,
    pub ages: SpendAges,
}

impl Calendar {
    pub fn start() -> Self {
        Self {
            tip: 0,
            issued: 0,
            active: false,
            shortfall: 0,
            ages: SpendAges::default(),
        }
    }

    pub fn scale(self) -> DecimalScale {
        DecimalScale::at_height(next_height(self.tip)).with_shortfall(self.shortfall)
    }

    pub fn plan(self, entry: &Entry) -> Result<Plan> {
        let h = next_height(self.tip);
        require(
            self.tip <= MAX_HEIGHT && entry.height == h,
            "nonconsecutive master",
        )?;
        require(
            entry.ages.valid()
                && !entry.ages.stricter_than(self.ages.later(1))
                && (h > REWARD_AGE || entry.ages.reward == REWARD_AGE),
            "invalid maturity transition",
        )?;
        let award = entry.rewards.zerosync;
        require(valid_checkpoint_amount(award), "invalid ZeroSync award")?;
        let issue = subsidy(h) + award;
        let issued = self
            .issued
            .checked_add(issue)
            .ok_or(Error("issuance overflow"))?;
        require(issued <= CAPACITY, "period issuance exceeds capacity")?;
        let active = self.active || entry.solos > 0;
        let seal = h.is_multiple_of(RETAIN);
        let reduction = if seal && !active {
            issued.saturating_sub(RETAINED_LIMIT)
        } else {
            0
        };
        let left = (RETAIN - h % RETAIN) % RETAIN;
        let limit = if active {
            RETAINED_LIMIT - left * subsidy(h)
        } else {
            CAPACITY
        };
        let stock_limit = CAPACITY - mining_reserve(self.tip) - award;
        let after = Self {
            tip: h,
            issued: if seal { 0 } else { issued },
            active: active && !seal,
            shortfall: if seal { reduction } else { self.shortfall },
            ages: entry.ages,
        };
        Ok(Plan {
            after,
            issue,
            stock_limit,
            limit,
            reduction,
            seal,
        })
    }
}

/// Rebuilt from checked bodies. The total fees are not a third payout.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub height: u64,
    pub ages: SpendAges,
    pub ordinary_fees: u64,
    pub solo_fees: u64,
    pub solos: u32,
    pub rewards: Rewards,
}

pub(super) struct Plan {
    pub after: Calendar,
    pub issue: u64,
    pub stock_limit: u64,
    pub limit: u64,
    pub reduction: u64,
    pub seal: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Hold<V> {
    pub height: u64,
    pub rewards: Rewards,
    pub solo_net: V,
    pub has_solos: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Book<V> {
    pub prior: V,
    pub current: V,
    pub holds: VecDeque<Hold<V>>,
}

pub(super) struct Step<V> {
    pub checks: [V; 4],
    pub after: Book<V>,
}

impl<V: Number> Book<V> {
    pub fn empty() -> Self {
        Self {
            prior: V::public(0),
            current: V::public(0),
            holds: VecDeque::new(),
        }
    }

    // Only the most recent 59 heights can contribute to either lock.
    // Remaining output maturity is enforced by checking each signed input.
    fn locked(&self, before: Calendar, entry: &Entry) -> Result<(V, V)> {
        let h = entry.height;
        let mut old = V::public(0);
        let mut now = V::public(0);
        let mut old_rewards = 0u64;
        let mut new_rewards = 0u64;
        for row in self.holds.iter().rev() {
            let age = distance(row.height, h).ok_or(Error("invalid maturity history"))?;
            let prior = previous_period(linear_height(row.height, h)) != previous_period(h);
            if age < entry.ages.reward {
                let mut reward = row.rewards.miner;
                let mut bonus = row.rewards.zerosync;
                if prior && before.shortfall > 0 {
                    let ratio = before.scale().ratio();
                    reward = ratio.split_value(reward, MIN_BLOCK_OUTPUTS);
                    bonus = ratio.divide(bonus).0;
                }
                // At most 59 checked rewards, each at most CAPACITY.
                if prior {
                    old_rewards += reward + bonus;
                } else {
                    new_rewards += reward + bonus;
                }
            }
            if age < entry.ages.payment && row.has_solos {
                require(!prior || before.shortfall == 0, "converted private hold")?;
                if prior {
                    old = old + row.solo_net.clone();
                } else {
                    now = now + row.solo_net.clone();
                }
            }
        }
        Ok((old + V::public(old_rewards), now + V::public(new_rewards)))
    }

    pub fn step(&self, before: Calendar, entry: &Entry, debit: V) -> Result<Step<V>> {
        let plan = before.plan(entry)?;
        let (old_lock, new_lock) = self.locked(before, entry)?;
        let old = self.prior.clone() - debit.clone();
        let gross = self.current.clone() + debit.clone() + V::public(plan.issue);
        // All four statements are nonnegative integers. The effective
        // renewal debit already includes its own fee.
        let checks = [
            old.clone() - old_lock,
            self.current.clone() - new_lock - V::public(entry.ordinary_fees),
            V::public(plan.stock_limit) - self.prior.clone() - self.current.clone(),
            V::public(plan.limit) - gross.clone(),
        ];
        let mut holds = self.holds.clone();
        holds.push_back(Hold {
            height: entry.height,
            rewards: entry.rewards,
            solo_net: debit - V::public(entry.solo_fees),
            has_solos: entry.solos > 0,
        });
        if holds.len() >= REWARD_AGE as usize {
            holds.pop_front();
        }
        // A payment is never locked for longer than ten heights.
        // Discard the private net once it cannot enter another check.
        if let Some(row) = holds
            .iter_mut()
            .rev()
            .nth(crate::protocol::SPEND_AGE as usize - 1)
        {
            row.solo_net = V::public(0);
            row.has_solos = false;
        }
        let (prior, current) = if plan.seal {
            (gross - V::public(plan.reduction), V::public(0))
        } else {
            (old, gross)
        };
        Ok(Step {
            checks,
            after: Book {
                prior,
                current,
                holds,
            },
        })
    }
}

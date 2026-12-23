//! Per-strand accounting. Validate the entire change before mutating a
//! pool. Only history cuts visit unaffected balances.
use super::{Ledger, Stored};
use crate::amount::{DecimalScale, RETAINED_LIMIT};
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{
    HISTORY_LIMIT, INITIAL_SUBSIDY, RETAIN, REWARD_AGE, SPEND_AGE, TAIL_SUBSIDY, first_retained,
    issued_at, last_cutoff, subsidy,
};
use crate::{Error, Result, require};
use std::collections::VecDeque;

/// All four amounts count atoms. Lifetime figures can exceed u64.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Supply {
    pub issued: u128,
    pub remaining: u64,
    pub expired: u128,
    pub reduced: u128,
}

impl Supply {
    fn check(&self) -> Result<()> {
        require(
            self.remaining <= crate::amount::CAPACITY,
            "supply exceeds strand capacity",
        )?;
        require(
            self.expired
                .checked_add(self.reduced)
                .and_then(|n| n.checked_add(u128::from(self.remaining)))
                == Some(self.issued),
            "pool supply mismatch",
        )
    }
}

/// Integer-only verifier for one strand. Start at genesis and feed it
/// public master amounts in height order. This does not accept blocks or
/// authorize transactions.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PoolLedger {
    tip: u64,
    balances: VecDeque<u64>,
    supply: Supply,
    immature: Immature,
    // Fixed parameter of the current cut, never a second supply counter.
    last_shortfall: u64,
}

// One slot per possible maturity height. The total is a lower bound on
// the current pool's obligations, never an additional source of value.
const SLOTS: usize = REWARD_AGE as usize;
const _: () = assert!(SPEND_AGE > 0 && SPEND_AGE < REWARD_AGE);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Immature {
    release: [u64; SLOTS],
    total: u64,
}

impl Default for Immature {
    fn default() -> Self {
        Self {
            release: [0; SLOTS],
            total: 0,
        }
    }
}

impl Immature {
    fn advance(mut self, height: u64, credit: u64, moved: u64, fees: u64) -> Result<Self> {
        let now = (height % REWARD_AGE) as usize;
        self.total -= self.release[now];
        // Even if all fees came from migration, at least this much
        // must be in payment outputs. The reward also locks the fees.
        let payments = moved.saturating_sub(fees);
        let reward = u128::from(subsidy(height)) + u128::from(fees);
        let required = u128::from(self.total) + reward + u128::from(payments);
        require(
            required <= u128::from(credit),
            "immature claims exceed pool credit",
        )?;
        // Check the final master in its original units. The next master
        // has a different pool. Snapshots only store period boundaries.
        if height.is_multiple_of(RETAIN) {
            return Ok(Self::default());
        }
        self.total = required as u64;
        self.release[now] = reward as u64;
        // Each slot is a subset of the checked total.
        self.release[(now + SPEND_AGE as usize) % SLOTS] += payments;
        Ok(self)
    }
}

impl Ledger {
    pub fn supply(&self) -> Supply {
        self.pools.supply()
    }

    pub fn check_supply(&self) -> Result<Supply> {
        self.pools.check_at(self.height)?;
        Ok(self.supply())
    }

    /// Rebuild every retained pool from public amounts, even after pruning.
    /// No proof, key, work digest or signature is consulted. A cut limits
    /// this audit to the supplied boundary and the history following it.
    pub fn audit_supply(&self) -> Result<Supply> {
        let supply = self.check_supply()?;
        let mut replay = match &self.retained {
            Some(boundary) => {
                boundary.pools.check_at(boundary.height)?;
                boundary.pools.clone()
            }
            None => PoolLedger::default(),
        };
        for entry in &self.entries {
            replay.apply(&entry.block)?;
        }
        require(replay == self.pools, "public pool replay mismatch")?;
        Ok(supply)
    }

    pub fn master_fees(&self, height: u64) -> Result<u64> {
        let entry = self
            .entry(height)
            .ok_or(Error("master outside retained history"))?;
        Ok(entry.block.master().pool().fees())
    }

    /// Remaining atoms as of the confirmed tip, including immature funds.
    pub fn pool_balance(&self, height: u64) -> Option<u64> {
        self.pools.pool_balance(height)
    }
}

impl PoolLedger {
    pub fn supply(&self) -> Supply {
        self.supply
    }

    pub fn pool_balance(&self, height: u64) -> Option<u64> {
        let index = height.checked_sub(first_retained(self.tip))? as usize;
        self.balances.get(index).copied()
    }

    pub(super) fn scale(&self, height: u64) -> DecimalScale {
        DecimalScale::at_height(height).with_shortfall(self.last_shortfall)
    }

    fn sum(&self) -> Result<u64> {
        self.balances.iter().try_fold(0u64, |sum, &amount| {
            sum.checked_add(amount).ok_or(Error("pool sum overflow"))
        })
    }

    fn check_at(&self, height: u64) -> Result<()> {
        require(
            self.tip == height && self.supply.issued == issued_at(height),
            "incorrect issuance",
        )?;
        let retained = height + 1 - first_retained(height);
        require(
            self.balances.len() as u64 == retained,
            "incorrect pool count",
        )?;
        if height < HISTORY_LIMIT {
            require(
                self.supply.expired == 0 && self.supply.reduced == 0,
                "premature losses",
            )?;
        } else {
            // Only tail rewards have been issued since the most recent cut.
            let cut = last_cutoff(height);
            let added = (height - cut) * TAIL_SUBSIDY;
            let minimum = RETAIN * subsidy(cut) + added;
            let maximum = RETAINED_LIMIT + added;
            require(
                (minimum..=maximum).contains(&self.supply.remaining)
                    && (self.last_shortfall == 0 || self.supply.remaining == maximum),
                "incorrect live supply",
            )?;
        }
        require(self.sum()? == self.supply.remaining, "pool total mismatch")?;
        self.supply.check()
    }

    pub(super) fn apply(&mut self, stored: &Stored) -> Result<()> {
        let master = stored.master();
        let pool = master.pool();
        self.apply_amounts(
            master.height(),
            pool.created(),
            pool.fees(),
            pool.deductions(),
        )
    }

    /// All amounts are atoms. Supply nonzero deductions in strictly
    /// ascending source height order. Fees are part of the withdrawn amount.
    /// A rejected transition leaves every balance unchanged.
    pub fn apply_amounts(
        &mut self,
        height: u64,
        credit: u64,
        fees: u64,
        deductions: impl IntoIterator<Item = (u64, u64)>,
    ) -> Result<()> {
        require((1..u64::MAX).contains(&height), "invalid pool height")?;
        let first = first_retained(height - 1);
        require(
            self.tip == height - 1
                && self.supply.issued == issued_at(height - 1)
                && self.balances.len() as u64 == height - first,
            "nonconsecutive pool height",
        )?;
        let discard = (first_retained(height) - first) as usize;
        let mut supply = self.supply;
        let mut changes = Vec::new();
        let mut previous = 0;
        let mut moved = 0;
        let boundary = crate::protocol::previous_period(height);
        for (source, amount) in deductions {
            require((first..height).contains(&source), "unknown source pool")?;
            require(source > previous && amount > 0, "invalid pool deduction")?;
            previous = source;
            let index = (source - first) as usize;
            let next = self.balances[index]
                .checked_sub(amount)
                .ok_or(Error("overdrawn source pool"))?;
            if source == boundary {
                moved = amount;
            } else {
                require(source == height - 1, "wrong expiry source")?;
                require(next == 0, "partial period carry")?;
            }
            changes.push((index, next));
            supply.remaining = supply
                .remaining
                .checked_sub(amount)
                .ok_or(Error("excess deductions"))?;
        }
        // Within a period the tip always holds at least its subsidy.
        // On the first height of a period the tip is the old pool instead.
        if height - 1 > boundary {
            require(previous == height - 1, "missing period carry")?;
        }
        let withdrawn = self.supply.remaining - supply.remaining;
        require(fees <= withdrawn, "unfunded miner fees")?;
        require(
            withdrawn.checked_add(subsidy(height)) == Some(credit),
            "incorrect master pool balance",
        )?;
        let immature = self.immature.advance(height, credit, moved, fees)?;
        supply.remaining = supply
            .remaining
            .checked_add(credit)
            .ok_or(Error("supply overflow"))?;
        supply.issued = issued_at(height);
        if discard == 0 {
            supply.check()?;
            for (index, balance) in changes {
                self.balances[index] = balance;
            }
            self.balances.push_back(credit);
            self.tip = height;
            self.supply = supply;
            self.immature = immature;
            return Ok(());
        }

        // Include final renewals and the new miner payment before expiry.
        // Work on a private copy until the reserve and supply reconcile.
        let mut next = self.clone();
        for (index, balance) in changes {
            next.balances[index] = balance;
        }
        next.balances.push_back(credit);
        next.tip = height;
        next.supply = supply;
        next.immature = immature;
        next.cut(height, discard)?;
        *self = next;
        Ok(())
    }

    fn cut(&mut self, height: u64, discard: usize) -> Result<()> {
        require(discard <= self.balances.len(), "missing expiring pools")?;
        for amount in self.balances.drain(..discard) {
            self.supply.remaining = self
                .supply
                .remaining
                .checked_sub(amount)
                .ok_or(Error("excess expiry"))?;
            self.supply.expired += u128::from(amount);
        }
        let before = self.supply.remaining;
        self.last_shortfall = before.saturating_sub(RETAINED_LIMIT);
        if self.last_shortfall != 0 {
            // Difference successive rounded prefix totals in height order.
            // Their sum is exactly the target. Each pool still covers the
            // sum of its individually rounded confidential outputs.
            let ratio = self.scale(height + 1).ratio();
            let mut prefix = 0u64;
            let mut kept = 0;
            for balance in &mut self.balances {
                prefix = prefix
                    .checked_add(*balance)
                    .ok_or(Error("cutoff pool overflow"))?;
                let next = ratio.divide(prefix).0;
                *balance = next - kept;
                kept = next;
            }
            require(
                prefix == before && kept == RETAINED_LIMIT,
                "incorrect cutoff total",
            )?;
            self.supply.remaining = kept;
            self.supply.reduced += u128::from(self.last_shortfall);
        }
        self.check_at(height)
    }

    // The pinned boundary authenticates the ratio for historical spends.
    pub(super) fn encode(&self, out: &mut Vec<u8>) {
        self.supply.expired.encode(out);
        self.supply.reduced.encode(out);
        self.last_shortfall.encode(out);
        for balance in &self.balances {
            balance.encode(out);
        }
    }

    pub(super) fn read(height: u64, input: &mut Reader<'_>) -> Result<Self> {
        let mut result = Self {
            tip: height,
            supply: Supply {
                issued: issued_at(height),
                expired: u128::decode(input)?,
                reduced: u128::decode(input)?,
                remaining: 0,
            },
            last_shortfall: u64::decode(input)?,
            balances: VecDeque::new(),
            immature: Immature::default(),
        };
        for _ in first_retained(height)..=height {
            result.balances.push_back(u64::decode(input)?);
        }
        result.supply.remaining = result.sum()?;
        result.check_at(height)?;
        require(
            result.balances.back() == Some(&result.supply.remaining),
            "incorrect boundary carry",
        )?;
        result.check_boundary_reduction(height)?;
        Ok(result)
    }

    fn check_boundary_reduction(&self, height: u64) -> Result<()> {
        // The first cut can only remove the excess over the retained limit.
        // Subsequent cuts can remove at most one period of tail issuance.
        let earlier_cuts = (height / RETAIN).saturating_sub(2);
        let first_max = (HISTORY_LIMIT * INITIAL_SUBSIDY).saturating_sub(RETAINED_LIMIT);
        let earlier_max = if earlier_cuts == 0 {
            0
        } else {
            u128::from(first_max) + u128::from(earlier_cuts - 1) * u128::from(RETAIN * TAIL_SUBSIDY)
        };
        let last_max = match height {
            RETAIN => 0,
            HISTORY_LIMIT => first_max,
            _ => RETAIN * TAIL_SUBSIDY,
        };
        let last = u128::from(self.last_shortfall);
        require(
            self.last_shortfall <= last_max
                && (last..=last + earlier_max).contains(&self.supply.reduced),
            "invalid boundary reduction",
        )
    }
}

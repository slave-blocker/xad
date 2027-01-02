//! Reconstruct live public backing using only the surviving master statements.
//! Unrenewed opening funds expire. Renewals between two surviving periods
//! move backing within the window and cannot increase its total.
use super::{
    Interval, Ledger, PoolLedger, Stored,
    pools::{Immature, carry_limit},
};
use crate::amount::{CAPACITY, RESERVE, RETAINED_LIMIT, Ratio};
use crate::block::SignedMaster;
use crate::pool::MasterPool;
use crate::protocol::{
    HISTORY_LIMIT, INITIAL_SUBSIDY, MAX_HEIGHT, MIN_BLOCK_OUTPUTS, RETAIN, SpendAges, Strand,
    first_retained, linear_height, next_height, previous_period, subsidy,
};
use crate::{Error, Result, require};

const _: () = assert!(RETAIN * INITIAL_SUBSIDY <= RETAINED_LIMIT);

pub(super) fn opening_floor(height: u64) -> u64 {
    RETAIN * subsidy(height)
}

/// Balances count whole atoms on one strand. The previous period ends at
/// previous_period(tip + 1). The current period can still be empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveSupply {
    pub subsidies: u64,
    /// Old value brought in by the first retained period.
    pub imported: Interval,
    /// Lower bound imposed by imports and still-immature subsidies.
    pub required_opening: u64,
    /// Preceding period's issuance floor.
    pub opening_floor: u64,
    /// In v19 the surviving masters alone give only an upper bound
    /// on the conversion shortfall. The sealed replay gives its exact value.
    pub reduction: u64,
    #[cfg(feature = "renewal-v19")]
    backing: Interval,
    pub previous: Interval,
    pub current: Interval,
    /// Masters where some combination of the public ranges would
    /// overdraw a pool. Full validation always checks the actual sources.
    pub source_dependent_masters: u64,
}

fn maximum_loss() -> u64 {
    if cfg!(feature = "renewal-v19") {
        RESERVE
    } else {
        0
    }
}

pub(super) fn maximum_reduction(height: u64) -> u64 {
    match height {
        0 | RETAIN => 0,
        HISTORY_LIMIT => (HISTORY_LIMIT * INITIAL_SUBSIDY + crate::amount::INITIAL_PROVER_ROOM)
            .saturating_sub(RETAINED_LIMIT),
        _ => RESERVE,
    }
}

// Even without the old headers the 16 miner slots are known.
// Fees can only raise their values. Round each slot separately.
pub(super) fn locked_subsidies(boundary: u64, height: u64, reduction: u64, reward_age: u64) -> u64 {
    // The signed lock spans both pools. Only its older suffix belongs here.
    let count = reward_age.saturating_sub(height - boundary);
    if count == 0 {
        return 0;
    }
    let ratio = Ratio::at_cut(reduction);
    let reward = subsidy(boundary);
    if reduction == 0 {
        return count * reward;
    }
    count * ratio.split_value(reward, MIN_BLOCK_OUTPUTS)
}

impl LiveSupply {
    /// Audit only signed integers. A retained window without its parent
    /// can bound imports, but cannot authenticate their origin.
    pub fn from_masters<'a>(
        strand: Strand,
        tip: u64,
        masters: impl IntoIterator<Item = &'a SignedMaster>,
    ) -> Result<Self> {
        let mut window = Window::new(tip)?;
        for master in masters {
            require(master.strand() == strand, "wrong supply strand")?;
            window.push(
                master.height(),
                master.reward(),
                master.pool(),
                master.renewal_count(),
                master.spend_ages(),
            )?;
        }
        window.finish()
    }

    pub fn remaining(&self) -> Interval {
        #[cfg(feature = "renewal-v19")]
        return self.backing;
        #[cfg(not(feature = "renewal-v19"))]
        self.imported.plus(self.subsidies - self.reduction)
    }

    fn check(&self, pools: &PoolLedger) -> Result<()> {
        let inside = |a: Interval, b: Interval| b.low <= a.low && a.high <= b.high;
        let supply = pools.supply();
        require(
            supply.issued == self.subsidies
                && (supply.reduced == self.reduction
                    || (cfg!(feature = "renewal-v19") && supply.reduced < self.reduction))
                && inside(supply.remaining, self.remaining())
                && inside(pools.previous(), self.previous)
                && inside(pools.current(), self.current),
            "retained supply mismatch",
        )
    }
}

// This calculation has no opening from disk. Its intervals can be wider
// than the node's pinned intervals. Check every retained height in order.
struct Window {
    tip: u64,
    last: u64,
    seen: u64,
    length: u64,
    live: LiveSupply,
    immature: Immature,
    opening: Interval,
    moved: Interval,
    issued: u64,
}

// Every interpretation covered by the public intervals must fit both
// charges. Test the smallest old stock and the smallest new credit
// separately. They need not arise from the same hidden history.
fn covers_every_debit(previous_min: u64, current_min: u64, gross: Interval, fees: u64) -> bool {
    gross.high <= previous_min && fees <= current_min + gross.low
}

impl Window {
    fn new(tip: u64) -> Result<Self> {
        require(tip <= MAX_HEIGHT, "invalid supply tip")?;
        Ok(Self {
            tip,
            last: 0,
            seen: 0,
            length: tip + 1 - first_retained(tip),
            live: LiveSupply::default(),
            immature: Immature::default(),
            opening: Interval::default(),
            moved: Interval::default(),
            issued: 0,
        })
    }

    fn push(
        &mut self,
        h: u64,
        reward: u64,
        pool: &MasterPool,
        solos: usize,
        ages: SpendAges,
    ) -> Result<()> {
        require(
            self.seen < self.length && (1..=MAX_HEIGHT).contains(&h),
            "unexpected supply height",
        )?;
        require(ages.valid(), "invalid supply ages")?;
        let boundary = previous_period(h);
        if self.seen == 0 {
            require(
                linear_height(h, self.tip) == first_retained(self.tip),
                "wrong first supply master",
            )?;
            self.live.opening_floor = opening_floor(boundary);
            self.opening = Interval {
                low: self.live.opening_floor,
                high: match boundary {
                    0 => 0,
                    RETAIN => self.live.opening_floor + crate::amount::INITIAL_PROVER_ROOM,
                    _ => RETAINED_LIMIT,
                },
            };
        } else {
            require(next_height(self.last) == h, "nonconsecutive supply masters")?;
        }
        pool.check_balance(h, pool.fees())?;
        require(
            pool.renewal_count() == solos && reward == subsidy(h) + pool.fees(),
            "incorrect live reward",
        )?;
        let gross = Interval {
            low: pool.renewal_minimum(),
            high: pool.renewal_ceiling(),
        };
        let previous_min = self.opening.less(self.moved).low;
        if !covers_every_debit(previous_min, self.live.current.low, gross, pool.fees()) {
            self.live.source_dependent_masters += 1;
        }
        let ordinary = pool.fees() - pool.renewal_fees();
        require(ordinary <= self.live.current.high, "unfunded payment fees")?;
        let issue = subsidy(h) + pool.prover_reward();
        self.issued += issue;
        self.live.subsidies += issue;
        require(
            self.issued <= CAPACITY && self.live.subsidies <= CAPACITY + maximum_loss(),
            "excess retained issuance",
        )?;

        let importing = self.seen < RETAIN;
        let reduction = if importing {
            maximum_reduction(boundary)
        } else {
            self.live.reduction
        };
        let locked = locked_subsidies(boundary, h, reduction, ages.reward);
        let available = self
            .opening
            .high
            .checked_sub(locked)
            .ok_or(Error("missing immature rewards"))?;
        self.moved.low += gross.low;
        self.moved.high = (self.moved.high + gross.high).min(available);
        if self.moved.low != 0 {
            // A valid active period must still fund its scheduled issuance.
            // Here the old opening is unknown. The pinned validator checks
            // the entire derived interval before accepting a new block.
            self.moved.high = self
                .moved
                .high
                .min(carry_limit(h).saturating_sub(self.issued));
        }
        require(
            self.moved.low <= self.moved.high,
            "impossible renewal bounds",
        )?;
        if importing {
            self.live.imported = self.moved;
            self.live.required_opening = self.live.required_opening.max(self.moved.low + locked);
        }
        self.live.previous = self.opening.less(self.moved);
        self.live.current = self.moved.plus(self.issued);
        self.immature = self.immature.advance_paid(
            h,
            self.live.current.high,
            solos as u64,
            pool.fees(),
            ages,
            pool.prover_reward(),
        )?;
        if h.is_multiple_of(RETAIN) {
            if cfg!(feature = "renewal-v19") {
                // With no pinned parent the real nominal high may be
                // smaller. Capping the stock is monotone at both endpoints.
                let nominal = self.moved.plus(self.issued);
                self.live.reduction = nominal.high.saturating_sub(RETAINED_LIMIT);
                self.opening = Interval {
                    low: nominal.low.min(RETAINED_LIMIT),
                    high: nominal.high.min(RETAINED_LIMIT),
                };
            } else {
                self.live.reduction = self.issued.saturating_sub(RETAINED_LIMIT);
                self.opening = self.moved.plus(self.issued - self.live.reduction);
            }
            self.live.previous = self.opening;
            self.live.current = Interval::default();
            self.moved = Interval::default();
            self.issued = 0;
        }
        self.last = h;
        self.seen += 1;
        Ok(())
    }

    fn finish(mut self) -> Result<LiveSupply> {
        require(
            self.seen == self.length && self.last == self.tip,
            "incomplete supply window",
        )?;
        let stock_limit = CAPACITY - crate::amount::mining_reserve(self.tip);
        #[cfg(feature = "renewal-v19")]
        {
            self.live.backing = self.opening.plus(self.issued);
            self.live.backing.high = self.live.backing.high.min(stock_limit);
        }
        require(
            self.live.remaining().low <= stock_limit,
            "excess live issuance",
        )?;
        // The realizable loss cannot exceed the public shortfall.
        let room = (stock_limit + self.live.reduction)
            .checked_sub(self.live.subsidies)
            .ok_or(Error("unfunded retained issuance"))?;
        self.live.imported.high = self.live.imported.high.min(room);
        require(
            self.live.imported.low <= self.live.imported.high,
            "excess imports",
        )?;
        Ok(self.live)
    }
}

impl Ledger {
    pub fn audit_live_supply(&self) -> Result<LiveSupply> {
        let live = LiveSupply::from_masters(self.strand, self.height, self.masters())?;
        live.check(&self.pools)?;
        Ok(live)
    }

    // Before expiry cross-check both sides of the cut while the outgoing
    // period is still available. No rejected seal changes accepted state.
    pub(super) fn apply_pools(&mut self, stored: &Stored) -> Result<()> {
        let master = stored.master();
        let height = master.height();
        if !height.is_multiple_of(RETAIN) {
            return self.pools.apply(stored);
        }
        let outgoing = if height >= HISTORY_LIMIT && !self.replaying {
            RETAIN as usize
        } else {
            0
        };
        require(
            self.entries.len() == outgoing + RETAIN as usize - 1,
            "wrong period length",
        )?;
        let mut pools = self.pools.clone();
        pools.apply(stored)?;
        let surviving = self.masters().skip(outgoing);
        let live = LiveSupply::from_masters(self.strand, height, surviving.chain([master]))?;
        live.check(&pools)?;
        if height >= HISTORY_LIMIT {
            let opening = self
                .pending
                .as_ref()
                .ok_or(Error("missing opening boundary"))?;
            require(
                next_height(opening.height) == height - RETAIN + 1,
                "wrong opening height",
            )?;
            if !self.replaying {
                let prior = self.masters().take(RETAIN as usize);
                LiveSupply::from_masters(self.strand, opening.height, prior)?
                    .check(&opening.pools)?;
            }
            // Also reconstruct the surviving balances and commitments from
            // the actual opening. A weaker header-only interval cannot replace it.
            let mut check = opening.pools.clone();
            for entry in self.entries.iter().skip(outgoing) {
                check.apply(&entry.block)?;
            }
            check.apply(stored)?;
            require(check == pools, "incorrect seal accounting")?;
        }
        self.pools = pools;
        Ok(())
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/ledger/live.rs");

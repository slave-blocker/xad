//! Public interval arithmetic and the matching hidden balances on one strand.
//! A is the opening stock, M the old value moved, I the new issuance.
//! Old and current balances are A - M and I + M. Their sum is always A + I.
use super::live::{locked_subsidies, maximum_reduction, opening_floor};
use super::{Ledger, Stored};
use crate::amount::{CAPACITY, DecimalScale, RETAINED_LIMIT, mining_reserve};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::curve::{Compressed, Point};
use crate::pool::{MasterPool, public, read_sum};
use crate::protocol::{
    INITIAL_SUBSIDY, LOOP_START, MAX_HEIGHT, RETAIN, REWARD_AGE, SPEND_AGE, SpendAges,
    TAIL_SUBSIDY, first_retained, last_cutoff, linear_height, next_height, previous_period,
    subsidy,
};
use crate::{Error, Result, require};

/// Inclusive public limits in atoms. The owner never publishes an opening.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Interval {
    pub low: u64,
    pub high: u64,
}

impl Interval {
    fn valid(self, limit: u64) -> bool {
        self.low <= self.high && self.high <= limit
    }
    pub(super) fn plus(self, n: u64) -> Self {
        Self {
            low: self.low + n,
            high: self.high + n,
        }
    }

    pub(super) fn less(self, moved: Self) -> Self {
        Self {
            low: self.low.saturating_sub(moved.high),
            high: self.high - moved.low,
        }
    }
}

/// Issuance covers the retained masters. Losses cover the most recent cut.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Supply {
    pub issued: u64,
    pub prover_issued: u64,
    pub remaining: Interval,
    pub expired: Interval,
    /// v18 exact issuance reduction. In v19 this is the excess of the
    /// public upper bound used to compute each receipt's conversion.
    pub reduced: u64,
}

fn retained_issuance(height: u64) -> u64 {
    let cut = last_cutoff(height);
    if cut == 0 {
        height * INITIAL_SUBSIDY
    } else {
        RETAIN * subsidy(cut) + (height - cut) * TAIL_SUBSIDY
    }
}

// Store the public part of I separately. Even an empty master can
// advance the balance without a curve multiplication or any private key.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Accounts {
    opening: Point,
    moved: Point,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            opening: Point::IDENTITY,
            moved: Point::IDENTITY,
        }
    }
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts")
            .field("opening", &self.opening.compress())
            .field("moved", &self.moved.compress())
            .finish()
    }
}

/// Public replay starts at genesis or an independently pinned seal. The
/// integer checks use no curve result. Bodies establish the debit bounds.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PoolLedger {
    tip: u64,
    wrapped: bool,
    opening: Interval,
    moved: Interval,
    issued: u64,
    accounts: Accounts,
    supply: Supply,
    opening_prover: u64,
    pub(super) immature: Immature,
}
// Keep reward and payment holds separate. One ticket can release several
// heights from either queue, independently of the other.
// The total is a lower bound on obligations within the current pool.
const _: () = assert!(SPEND_AGE > 0 && SPEND_AGE < REWARD_AGE);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Immature {
    rewards: [u64; REWARD_AGE as usize],
    payments: [u64; SPEND_AGE as usize],
    pub(super) ages: SpendAges,
    total: u64,
}

impl Default for Immature {
    fn default() -> Self {
        Self {
            rewards: [0; REWARD_AGE as usize],
            payments: [0; SPEND_AGE as usize],
            ages: SpendAges::default(),
            total: 0,
        }
    }
}

impl Immature {
    pub(super) fn advance_paid(
        mut self,
        height: u64,
        credit: u64,
        renewal_outputs: u64,
        fees: u64,
        ages: SpendAges,
        prover: u64,
    ) -> Result<Self> {
        require(
            ages.valid()
                && !ages.stricter_than(self.ages.later(1))
                && (height > crate::protocol::BOOTSTRAP_HEIGHTS || ages.reward == REWARD_AGE),
            "invalid maturity transition",
        )?;
        // Each populated slot in the newly released interval is removed once.
        for (slots, next, prior) in [
            (self.rewards.as_mut_slice(), ages.reward, self.ages.reward),
            (
                self.payments.as_mut_slice(),
                ages.payment,
                self.ages.payment,
            ),
        ] {
            let period = slots.len() as u64;
            for age in next..=prior {
                let slot = ((height + period - age) % period) as usize;
                self.total -= std::mem::take(&mut slots[slot]);
            }
        }
        let payments = renewal_outputs;
        let reward = u128::from(subsidy(height)) + u128::from(fees) + u128::from(prover);
        let required = u128::from(self.total) + reward + u128::from(payments);
        require(
            required <= u128::from(credit),
            "immature claims exceed pool credit",
        )?;
        // The next pool starts empty, but already released outputs must
        // stay released when they become renewal inputs.
        if height.is_multiple_of(RETAIN) {
            return Ok(Self {
                ages,
                ..Self::default()
            });
        }
        self.total = required as u64;
        self.rewards[(height % REWARD_AGE) as usize] = reward as u64;
        self.payments[(height % SPEND_AGE) as usize] = payments;
        self.ages = ages;
        Ok(self)
    }
}

/// An active period must have room for every scheduled miner reward.
pub(super) fn carry_limit(height: u64) -> u64 {
    let remaining = (RETAIN - height % RETAIN) % RETAIN;
    // v19 can convert the full surviving balance at the cut. Only
    // this period's outstanding issuance needs room before then.
    let limit = if cfg!(feature = "renewal-v19") {
        CAPACITY
    } else {
        RETAINED_LIMIT
    };
    limit - remaining * subsidy(height)
}

impl Ledger {
    pub(crate) fn renewals_fit(
        &self,
        minimum: u64,
        high: u64,
        ages: SpendAges,
        prover: u64,
    ) -> bool {
        let h = self.next_height();
        let fits = self
            .pools
            .next_moved(h, ages, minimum, high)
            .is_ok_and(|m| self.pools.fits_retention(h, m.high, prover));
        fits && (minimum == 0
            || self
                .trail
                .spend_pool(h, ages, &self.pools)
                .is_ok_and(|p| minimum <= p.previous_ceiling))
    }

    pub fn supply(&self) -> Supply {
        self.pools.supply()
    }

    /// Check only accepted state. A bad candidate may never trigger a halt.
    pub(crate) fn check_pool_tip(&self) -> Result<()> {
        self.pools.check_at(self.height)?;
        if let Some(master) = self.masters().next_back() {
            let pool = master.pool();
            pool.check_balance(self.height, pool.fees())?;
            require(
                master.height() == self.height
                    && master.renewal_count() == pool.renewal_count()
                    && master.spend_ages() == self.pools.immature.ages
                    && subsidy(self.height).checked_add(pool.fees()) == Some(master.reward()),
                "accepted master disagrees with public accounting",
            )?;
        }
        Ok(())
    }

    pub fn check_supply(&self) -> Result<Supply> {
        self.check_pool_tip()?;
        self.audit_live_supply()?;
        Ok(self.supply())
    }

    /// Replay both the signed bounds and the commitments from the pinned
    /// opening. The monetary bounds can also be audited without the points.
    pub fn audit_supply(&self) -> Result<Supply> {
        let mut replay = self
            .boundary()
            .map_or_else(PoolLedger::default, |b| b.pools.clone());
        replay.check_at(self.floor())?;
        let mut link = self.opening_link();
        for entry in &self.entries {
            let before = replay.book_hash();
            replay.apply(&entry.block)?;
            link = replay.link_master(link, before, entry.block.master());
            require(link == entry.money, "public conservation history mismatch")?;
        }
        require(replay == self.pools, "public pool replay mismatch")?;
        self.check_supply()
    }

    pub fn master_fees(&self, height: u64) -> Result<u64> {
        self.master(height)
            .map(|m| m.pool().fees())
            .ok_or(Error("master outside retained history"))
    }

    pub(crate) fn prover_room(&self) -> u64 {
        self.pools.prover_room()
    }

    pub fn pool_bounds(&self, height: u64) -> Option<Interval> {
        self.pools.pool_bounds(height)
    }
    pub fn pool_commitment(&self, height: u64) -> Option<Compressed> {
        self.pools.pool_commitment(height)
    }
}

impl PoolLedger {
    pub(super) fn public_book(&self) -> crate::zerosync::money::Book {
        let held = &self.immature;
        crate::zerosync::money::Book {
            opening_low: self.opening.low,
            opening_high: self.opening.high,
            moved_low: self.moved.low,
            moved_high: self.moved.high,
            issued: self.issued,
            reduction: self.supply.reduced,
            reward_age: held.ages.reward,
            payment_age: held.ages.payment,
            rewards: held.rewards,
            payments: held.payments,
            held: held.total,
        }
    }

    pub fn supply(&self) -> Supply {
        self.supply
    }

    pub(super) fn previous(&self) -> Interval {
        self.opening.less(self.moved)
    }
    pub(super) fn current(&self) -> Interval {
        self.moved.plus(self.issued)
    }

    pub(crate) fn prover_room(&self) -> u64 {
        let room = CAPACITY
            .saturating_sub(self.supply.remaining.high)
            .saturating_sub(mining_reserve(self.tip));
        if self.moved.high > 0 {
            room.min(carry_limit(self.tip).saturating_sub(self.current().high))
        } else {
            room
        }
    }

    /// Public estimates at this tip. Ticket ages, new awards and other
    /// submissions can change the room before the next confirmation.
    pub(super) fn renewal_budget(&self, ages: SpendAges) -> (u64, u64) {
        let h = next_height(self.tip);
        let room = carry_limit(h).saturating_sub(self.current().high + subsidy(h));
        let mature = self.opening.high.saturating_sub(self.locked(h, ages));
        (mature.saturating_sub(self.moved.high), room)
    }

    fn locked(&self, h: u64, ages: SpendAges) -> u64 {
        locked_subsidies(previous_period(h), h, self.supply.reduced, ages.reward)
    }

    fn label(&self, height: u64) -> Option<u64> {
        let height = if self.tip == MAX_HEIGHT && height == LOOP_START {
            MAX_HEIGHT
        } else if self.wrapped {
            linear_height(height, self.tip)
        } else {
            height
        };
        (first_retained(self.tip)..=self.tip)
            .contains(&height)
            .then_some(height)
    }

    pub fn pool_bounds(&self, height: u64) -> Option<Interval> {
        let h = self.label(height)?;
        Some(if h == previous_period(self.tip + 1) {
            self.previous()
        } else if h == self.tip {
            self.current()
        } else {
            Interval::default()
        })
    }

    pub fn pool_commitment(&self, height: u64) -> Option<Compressed> {
        let h = self.label(height)?;
        let value = if h == previous_period(self.tip + 1) {
            // In v19 this is the nominal residual before the private
            // cutoff loss. Effective public bounds are returned separately.
            self.accounts.opening - self.accounts.moved
        } else if h == self.tip {
            public(self.issued) + self.accounts.moved
        } else {
            Point::IDENTITY
        };
        Some(value.compress())
    }

    pub(super) fn scale(&self, height: u64) -> DecimalScale {
        DecimalScale::at_height(height).with_shortfall(self.supply.reduced)
    }

    fn check_at(&self, height: u64) -> Result<()> {
        require(
            self.tip == height && height <= MAX_HEIGHT,
            "incorrect pool height",
        )?;
        let s = self.supply;
        require(
            self.opening.valid(RETAINED_LIMIT)
                && self.moved.valid(self.opening.high)
                && self.opening.low >= self.moved.low
                && self.issued <= CAPACITY
                && (height >= RETAIN || self.opening.high == 0)
                && (!height.is_multiple_of(RETAIN) || (self.moved.high == 0 && self.issued == 0))
                && self.opening.plus(self.issued) == s.remaining,
            "pool total mismatch",
        )?;
        require(
            s.remaining.valid(CAPACITY - mining_reserve(height)),
            "supply consumes mining reserve",
        )?;
        require(
            self.opening_prover <= s.prover_issued
                && s.prover_issued
                    <= (height + 1 - first_retained(height)) * crate::protocol::MAX_PROVER_REWARD
                && s.issued == retained_issuance(height) + s.prover_issued
                && self.issued
                    == (height % RETAIN) * subsidy(height)
                        + (s.prover_issued - self.opening_prover),
            "incorrect issuance",
        )?;
        let cut = last_cutoff(height);
        if cut == 0 {
            return require(
                s.remaining.low == s.issued
                    && s.remaining.high == s.issued
                    && s.expired == Interval::default()
                    && s.reduced == 0,
                "premature losses",
            );
        }
        let floor = opening_floor(cut) + self.opening_prover;
        let valid_scale = if cfg!(feature = "renewal-v19") {
            self.opening.low >= floor.min(RETAINED_LIMIT)
                && (s.reduced == 0 || self.opening.high == RETAINED_LIMIT)
        } else {
            self.opening.low + s.reduced >= floor
                && (s.reduced == 0
                    || (self.opening.low == RETAINED_LIMIT && floor == RETAINED_LIMIT + s.reduced))
        };
        require(
            s.expired.valid(RETAINED_LIMIT)
                && s.reduced <= maximum_reduction(cut)
                && self.opening.high + s.reduced >= floor
                && valid_scale,
            "invalid boundary reduction",
        )?;
        let prior = if self.wrapped {
            MAX_HEIGHT - RETAIN
        } else {
            cut - RETAIN
        };
        let maximum = if prior == RETAIN {
            RETAIN * INITIAL_SUBSIDY + crate::amount::INITIAL_PROVER_ROOM
        } else {
            RETAINED_LIMIT
        };
        // A capped lower endpoint no longer identifies the nominal
        // import. The upper endpoint plus the excess still does.
        let imported_low = if cfg!(feature = "renewal-v19") {
            self.opening.low.saturating_sub(floor)
        } else {
            self.opening.low + self.supply.reduced - floor
        };
        let imported_high = self.opening.high + s.reduced - floor;
        if cfg!(feature = "renewal-v19") {
            require(
                imported_high + s.expired.low <= maximum,
                "renewal ceiling exceeds prior opening",
            )?;
        }
        require(
            imported_high + s.expired.high >= opening_floor(prior)
                && imported_low + s.expired.low <= maximum
                && imported_low + s.expired.low + floor <= CAPACITY,
            "invalid prior opening",
        )
    }

    fn next_moved(&self, h: u64, ages: SpendAges, low: u64, high: u64) -> Result<Interval> {
        require(
            low <= high && high <= CAPACITY && ages.valid(),
            "invalid renewal interval",
        )?;
        let available = self
            .opening
            .high
            .checked_sub(self.locked(h, ages))
            .ok_or(Error("missing immature rewards"))?;
        let moved = Interval {
            low: self.moved.low + low,
            high: (self.moved.high + high).min(available),
        };
        require(moved.valid(available), "renewals exceed mature opening")?;
        Ok(moved)
    }

    fn fits_retention(&self, h: u64, moved: u64, prover: u64) -> bool {
        moved == 0
            || u128::from(self.issued + moved + subsidy(h)) + u128::from(prover)
                <= u128::from(carry_limit(h))
    }

    pub(super) fn apply(&mut self, stored: &Stored) -> Result<()> {
        let master = stored.master();
        self.apply_master(master.height(), master.pool(), master.spend_ages())
    }

    /// The caller checks signatures, bodies and checkpoint entitlement.
    /// No rejected transition changes a counter, hold or commitment.
    pub fn apply_master(&mut self, h: u64, pool: &MasterPool, ages: SpendAges) -> Result<()> {
        require(h == next_height(self.tip), "nonconsecutive pool height")?;
        pool.check_balance(h, pool.fees())?;
        let prover = pool.prover_reward();
        require(prover <= self.prover_room(), "unfunded checkpoint subsidy")?;
        let moved = self.next_moved(h, ages, pool.renewal_minimum(), pool.renewal_ceiling())?;
        require(
            self.fits_retention(h, moved.high, prover),
            "insufficient retention room",
        )?;
        let ordinary_fees = pool.fees() - pool.renewal_fees();
        require(
            ordinary_fees <= self.current().high,
            "unfunded payment fees",
        )?;
        let issued = self.issued + subsidy(h) + prover;
        let mut next = self.clone();
        next.immature = self.immature.advance_paid(
            h,
            issued + moved.high,
            pool.renewal_count() as u64,
            pool.fees(),
            ages,
            prover,
        )?;
        next.tip = h;
        next.wrapped |= self.tip == MAX_HEIGHT;
        next.opening.low = self.opening.low.max(moved.low);
        next.moved = moved;
        next.issued = issued;
        if pool.renewal_count() != 0 {
            next.accounts.moved += pool.debit();
        }
        next.advance_totals(prover)?;
        if h.is_multiple_of(RETAIN) {
            next.close_period()?;
        }
        next.supply.remaining = next.opening.plus(next.issued);
        next.check_at(h)?;
        *self = next;
        Ok(())
    }
    fn advance_totals(&mut self, prover: u64) -> Result<()> {
        let supply = &mut self.supply;
        supply.prover_issued = supply
            .prover_issued
            .checked_add(prover)
            .ok_or(Error("prover overflow"))?;
        if self.tip.is_multiple_of(RETAIN) {
            supply.prover_issued = supply
                .prover_issued
                .checked_sub(self.opening_prover)
                .ok_or(Error("checkpoint issuance underflow"))?;
            self.opening_prover = supply.prover_issued;
        }
        supply.issued = retained_issuance(self.tip)
            .checked_add(supply.prover_issued)
            .ok_or(Error("issuance overflow"))?;
        Ok(())
    }

    fn close_period(&mut self) -> Result<()> {
        // The last eligible renewal moves first. The unrenewed remainder
        // then expires. No owner or prover has to open a private balance.
        self.supply.expired = self.previous();
        #[cfg(feature = "renewal-v19")]
        {
            let nominal = self.moved.plus(self.issued);
            require(nominal.high <= CAPACITY, "excess nominal opening")?;
            self.supply.reduced = nominal.high.saturating_sub(RETAINED_LIMIT);
            self.opening = Interval {
                low: nominal.low.min(RETAINED_LIMIT),
                high: nominal.high.min(RETAINED_LIMIT),
            };
            self.accounts.opening = public(self.issued) + self.accounts.moved;
        }
        #[cfg(not(feature = "renewal-v19"))]
        {
            let reduction = self.issued.saturating_sub(RETAINED_LIMIT);
            require(reduction == 0 || self.moved.high == 0, "private reduction")?;
            self.supply.reduced = reduction;
            self.opening = self.moved.plus(self.issued - reduction);
            self.accounts.opening = public(self.issued - reduction) + self.accounts.moved;
        }
        self.accounts.moved = Point::IDENTITY;
        self.moved = Interval::default();
        self.issued = 0;
        self.wrapped = false;
        Ok(())
    }

    /// The boundary authenticates the surviving interval and commitment.
    /// No opening key or expired pool is needed to validate a later renewal.
    pub(super) fn encode(&self, out: &mut Vec<u8>) {
        self.supply.expired.low.encode(out);
        self.supply.expired.high.encode(out);
        self.supply.reduced.encode(out);
        self.opening_prover.encode(out);
        self.opening.low.encode(out);
        self.opening.high.encode(out);
        self.accounts.opening.encode(out);
    }

    pub(super) fn read(height: u64, input: &mut Reader<'_>) -> Result<Self> {
        require(
            (RETAIN..=MAX_HEIGHT).contains(&height) && height.is_multiple_of(RETAIN),
            "invalid pool boundary",
        )?;
        let expired = Interval {
            low: u64::decode(input)?,
            high: u64::decode(input)?,
        };
        let reduced = u64::decode(input)?;
        require(
            reduced <= maximum_reduction(height),
            "invalid boundary reduction",
        )?;
        let prover = u64::decode(input)?;
        require(prover <= CAPACITY, "invalid checkpoint issuance at cut")?;
        let opening = Interval {
            low: u64::decode(input)?,
            high: u64::decode(input)?,
        };
        let mut pools = Self {
            tip: height,
            opening,
            opening_prover: prover,
            supply: Supply {
                issued: retained_issuance(height) + prover,
                prover_issued: prover,
                expired,
                reduced,
                remaining: opening,
            },
            ..Self::default()
        };
        pools.accounts.opening = read_sum(input)?;
        pools.check_at(height)?;
        Ok(pools)
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/ledger/pools.rs");

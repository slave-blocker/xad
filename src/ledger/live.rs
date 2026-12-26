//! Reconstruct live public backing using only the surviving master statements.
//! Unrenewed opening funds expire. Renewals between two surviving periods
//! move backing within the window and cannot increase its total.
use super::{Ledger, Stored, Supply, pools::Immature};
use crate::amount::{CAPACITY, RESERVE, RETAINED_LIMIT, Ratio};
use crate::block::SignedMaster;
use crate::pool::MasterPool;
use crate::protocol::{
    HISTORY_LIMIT, INITIAL_SUBSIDY, MAX_HEIGHT, MIN_BLOCK_OUTPUTS, RETAIN, REWARD_AGE, SpendAges,
    Strand, first_retained, linear_height, next_height, previous_period, subsidy,
};
use crate::transaction::{BATCH_SIZE, RENEWAL_FEE};
use crate::{Error, Result, require};

const BATCH_FEES: u64 = BATCH_SIZE as u64 * RENEWAL_FEE;
const _: () = assert!(RETAIN * INITIAL_SUBSIDY <= RETAINED_LIMIT);

pub(super) fn opening_floor(height: u64) -> u64 {
    RETAIN * subsidy(height)
}

/// All fields count atoms on one strand. The previous period ends at
/// previous_period(tip + 1). The current period can still be empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveSupply {
    pub subsidies: u64,
    /// Gross transfers from outside the retained history, including fees.
    pub imported: u64,
    /// Lower bound imposed by imports and still-immature subsidies.
    pub required_opening: u64,
    /// Lower bound guaranteed by the preceding period's issuance alone.
    pub opening_floor: u64,
    pub reduction: u64,
    pub previous: u64,
    pub current: u64,
}

pub(super) fn maximum_reduction(height: u64) -> u64 {
    match height {
        0 | RETAIN => 0,
        HISTORY_LIMIT => (HISTORY_LIMIT * INITIAL_SUBSIDY + crate::amount::INITIAL_PROVER_ROOM)
            .saturating_sub(RETAINED_LIMIT),
        _ => RESERVE,
    }
}

// The old headers may be gone. For any fixed split, adding fees can only
// increase each slot's value. Minimize over all permitted zero-fee splits
// after rounding each slot separately. The retained trail uses actual slots.
pub(super) fn locked_subsidies(
    boundary: u64,
    height: u64,
    reduction: u64,
    closing_age: u64,
) -> u64 {
    // At most the suffix still locked at the seal can remain locked.
    // Older rewards may have been spent before the boundary.
    let count = REWARD_AGE
        .saturating_sub(height - boundary)
        .min(closing_age);
    if count == 0 {
        return 0;
    }
    let ratio = Ratio {
        kept: RETAINED_LIMIT,
        before: RETAINED_LIMIT + reduction,
    };
    let reward = subsidy(boundary);
    if reduction == 0 {
        return count * reward;
    }
    let minimum = (1..=MIN_BLOCK_OUTPUTS)
        .map(|slots| ratio.split_value(reward, slots))
        .min()
        .expect("at least one reward slot");
    count * minimum
}

impl LiveSupply {
    /// Integer audit of the specified complete window. The caller separately
    /// verifies signatures, confirmations for both signed ages, the
    /// parent chain and the origin of old credits.
    pub fn from_masters<'a>(
        strand: Strand,
        tip: u64,
        masters: impl IntoIterator<Item = &'a SignedMaster>,
    ) -> Result<Self> {
        let mut window = Window::new(tip)?;
        for master in masters {
            require(master.strand() == strand, "wrong supply strand")?;
            if let Some(age) = master.opening_reward_age() {
                if window.seen == 0 && master.height() > 1 {
                    // When old headers are gone, the first signed statement
                    // carries their last lock. Replay checks it against the seal.
                    window.closing_age = age;
                }
                require(age == window.closing_age, "wrong opening reward lock")?;
            }
            window.push(
                master.height(),
                master.reward(),
                master.pool(),
                master.renewal_batches(),
                master.spend_ages(),
            )?;
        }
        window.finish()
    }

    pub fn remaining(&self) -> u64 {
        self.previous + self.current
    }

    // At a cut the entire previous balance either crossed once or expired.
    // All terms fit inside a single strand's capacity.
    fn check_transition(
        &self,
        opening: u64,
        closing: u64,
        expired: u64,
        reduced: u64,
    ) -> Result<()> {
        require(
            opening >= self.required_opening.max(self.opening_floor),
            "insufficient opening balance",
        )?;
        require(
            add(expired, self.imported)? == opening
                && reduced == self.reduction
                && closing == self.remaining()
                && add(opening, self.subsidies)? == add(add(closing, expired)?, reduced)?,
            "incorrect losses at cut",
        )
    }

    fn check_cut(&self, opening: Supply, closing: Supply) -> Result<()> {
        self.check_transition(
            opening.remaining,
            closing.remaining,
            closing.expired,
            closing.reduced,
        )
    }
}

struct Window {
    tip: u64,
    last: u64,
    // Positions start at zero on every reconstruction and stay below 2N.
    seen: u64,
    length: u64,
    live: LiveSupply,
    immature: Immature,
    closing_age: u64,
}

impl Window {
    fn new(tip: u64) -> Result<Self> {
        require(tip <= MAX_HEIGHT, "invalid supply tip")?;
        let opening = first_retained(tip) - 1;
        Ok(Self {
            tip,
            last: 0,
            seen: 0,
            length: tip - opening,
            immature: Immature::default(),
            closing_age: REWARD_AGE,
            live: LiveSupply::default(),
        })
    }

    fn renew(&mut self, boundary: u64, height: u64, moved: u64) -> Result<()> {
        let live = &mut self.live;
        if self.seen < RETAIN {
            live.imported = add(live.imported, moved)?;
            let limit = if boundary == RETAIN {
                RETAIN * INITIAL_SUBSIDY + crate::amount::INITIAL_PROVER_ROOM
            } else {
                RETAINED_LIMIT
            };
            let locked = locked_subsidies(
                boundary,
                height,
                maximum_reduction(boundary),
                self.closing_age,
            );
            require(
                add(live.imported, locked)? <= limit,
                "impossible opening balance",
            )?;
            // A smaller opening could not have undergone a reduction, so
            // it would still owe every locked subsidy at full value.
            let full = add(
                live.imported,
                locked_subsidies(boundary, height, 0, self.closing_age),
            )?;
            live.required_opening = live.required_opening.max(full.min(limit));
        } else {
            live.previous = live
                .previous
                .checked_sub(moved)
                .ok_or(Error("excess internal renewal"))?;
            require(
                live.previous
                    >= locked_subsidies(boundary, height, live.reduction, self.closing_age),
                "renewal consumes immature rewards",
            )?;
        }
        Ok(())
    }

    fn push(
        &mut self,
        height: u64,
        reward: u64,
        pool: &MasterPool,
        batches: usize,
        ages: SpendAges,
    ) -> Result<()> {
        require(
            self.seen < self.length && (1..=MAX_HEIGHT).contains(&height),
            "unexpected supply height",
        )?;
        let boundary = previous_period(height);
        if self.seen == 0 {
            // A window crossing the label rollover can start in either
            // the first tail period or the final period before rollover.
            require(
                linear_height(height, self.tip) == first_retained(self.tip),
                "wrong first supply master",
            )?;
            self.live.opening_floor = opening_floor(boundary);
        } else {
            require(
                next_height(self.last) == height,
                "nonconsecutive supply masters",
            )?;
        }
        let mut moved = 0;
        let mut carry = 0;
        for (source, amount) in pool.deductions() {
            if source == boundary && boundary != 0 {
                moved = amount;
            } else {
                require(
                    source == height - 1 && source > boundary,
                    "wrong supply source",
                )?;
                carry = amount;
            }
        }
        require(carry == self.live.current, "incorrect live carry")?;
        check_batches(
            height,
            boundary,
            moved,
            pool.fees(),
            batches as u64,
            ages.youngest(),
        )?;
        if moved != 0 {
            self.renew(boundary, height, moved)?;
        }
        let live = &mut self.live;
        let issued = subsidy(height) + pool.prover_reward();
        let withdrawn = add(carry, moved)?;
        require(
            pool.fees() <= withdrawn && reward == add(subsidy(height), pool.fees())?,
            "incorrect live reward",
        )?;
        live.subsidies = add(live.subsidies, issued)?;
        live.current = add(withdrawn, issued)?;
        require(pool.created() == live.current, "incorrect live credit")?;
        self.immature = self.immature.advance_paid(
            height,
            live.current,
            moved,
            pool.fees(),
            ages,
            pool.prover_reward(),
        )?;
        if height.is_multiple_of(RETAIN) {
            // Only the newly completed period survives. At N there has
            // been no cut yet, and the first period fits without reduction.
            if height >= HISTORY_LIMIT {
                live.reduction = live.current.saturating_sub(RETAINED_LIMIT);
            }
            self.closing_age = ages.reward;
            live.previous = live.current - live.reduction;
            live.current = 0;
        }
        self.last = height;
        self.seen += 1;
        Ok(())
    }

    fn finish(self) -> Result<LiveSupply> {
        require(
            self.seen == self.length && self.last == self.tip,
            "incomplete supply window",
        )?;
        let live = self.live;
        let backing = add(live.previous, live.current)?;
        require(
            backing <= CAPACITY
                && add(backing, live.reduction)? == add(live.subsidies, live.imported)?,
            "live backing mismatch",
        )?;
        Ok(live)
    }
}

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(Error("live supply overflow"))
}

fn check_batches(
    height: u64,
    boundary: u64,
    moved: u64,
    fees: u64,
    batches: u64,
    youngest_age: u64,
) -> Result<()> {
    // Each signed member pays at least the minimum. The seal requires
    // a positive remainder for each indivisible batch.
    let batch_fees = batches * BATCH_FEES;
    require(
        (moved == 0) == (batches == 0) && moved >= batch_fees + batches && fees >= batch_fees,
        "inconsistent renewal batches",
    )?;
    // Before any new output matures, all bids must come from the
    // imported value. Even age one excludes same-master spending.
    if boundary != 0 && height - boundary <= youngest_age {
        require(fees <= moved - batches, "unfunded rollover fees")?;
    }
    Ok(())
}

impl Ledger {
    /// Rebuild both live pools without using a starting balance or lifetime counters.
    pub fn audit_live_supply(&self) -> Result<LiveSupply> {
        let live = LiveSupply::from_masters(self.strand, self.height, self.masters())?;
        self.pools.check_live(self.height, live)?;
        Ok(live)
    }

    // At a seal, independently calculate the surviving stock before dropping
    // any history. A rejected candidate must leave the ledger untouched.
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
        let surviving = self.masters().skip(outgoing);
        let live = LiveSupply::from_masters(self.strand, height, surviving.chain([master]))?;
        let mut pools = self.pools.clone();
        pools.apply(stored)?;
        pools.check_live(height, live)?;
        if height >= HISTORY_LIMIT {
            let opening = self.check_opening(height)?;
            live.check_cut(opening, pools.supply())?;
        }
        self.pools = pools;
        Ok(())
    }

    fn check_opening(&self, height: u64) -> Result<Supply> {
        let boundary = self
            .pending
            .as_ref()
            .ok_or(Error("missing opening boundary"))?;
        require(
            next_height(boundary.height) == height - RETAIN + 1,
            "wrong opening height",
        )?;
        // A replay starts at the supplied boundary. During normal operation
        // the outgoing period is still here, so verify its seal's balances
        // directly from the masters one last time.
        if !self.replaying {
            let outgoing = self.masters().take(RETAIN as usize);
            let prior = LiveSupply::from_masters(self.strand, boundary.height, outgoing)?;
            boundary.pools.check_live(boundary.height, prior)?;
        }
        Ok(boundary.pools.supply())
    }
}

#[cfg(test)]
mod tests;

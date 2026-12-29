//! Per-strand accounting. Validate the entire change before mutating a
//! pool. Only history cuts visit unaffected balances.
use super::live::{locked_subsidies, maximum_reduction, opening_floor};
use super::{Ledger, LiveSupply, Stored};
use crate::amount::{CAPACITY, DecimalScale, RETAINED_LIMIT};
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{
    INITIAL_SUBSIDY, LOOP_START, MAX_HEIGHT, RETAIN, REWARD_AGE, SPEND_AGE, SpendAges,
    TAIL_SUBSIDY, first_retained, last_cutoff, linear_height, next_height, previous_period,
    subsidy,
};
use crate::{Error, Result, require};
use std::collections::VecDeque;

/// Issuance and registration burns cover the retained masters. Expiry
/// and reduction cover only the most recent cut. All amounts are atoms.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Supply {
    /// Miner subsidies plus separately minted checkpoint outputs.
    pub issued: u64,
    pub prover_issued: u64,
    pub burned: u64,
    pub remaining: u64,
    pub expired: u64,
    pub reduced: u64,
}

// Two bounded totals suffice to authenticate the most recent cut, even
// after the registrations in its expired source period have been pruned.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct BurnHistory {
    opening: u64,
    prior: u64,
}

fn retained_issuance(height: u64) -> u64 {
    let cut = last_cutoff(height);
    if cut == 0 {
        height * INITIAL_SUBSIDY
    } else {
        RETAIN * subsidy(cut) + (height - cut) * TAIL_SUBSIDY
    }
}

impl Supply {
    fn check(
        &self,
        height: u64,
        wrapped: bool,
        opening_prover: u64,
        burns: BurnHistory,
    ) -> Result<()> {
        require(
            self.remaining <= CAPACITY - crate::amount::mining_reserve(height),
            "supply consumes mining reserve",
        )?;
        require(
            opening_prover <= self.prover_issued
                && opening_prover <= CAPACITY
                && self.prover_issued
                    <= (height + 1 - first_retained(height)) * crate::protocol::MAX_PROVER_REWARD
                && self.issued == retained_issuance(height) + self.prover_issued,
            "incorrect issuance",
        )?;
        let cut = last_cutoff(height);
        if cut == 0 {
            return require(
                burns == BurnHistory::default()
                    && self.burned <= height.saturating_sub(RETAIN) * crate::pool::MAX_BURN
                    && self.remaining.checked_add(self.burned) == Some(self.issued)
                    && self.expired == 0
                    && self.reduced == 0,
                "premature losses",
            );
        }

        let period_limit = RETAIN * crate::pool::MAX_BURN;
        require(
            burns.opening <= period_limit
                && burns.prior <= period_limit
                && (cut > 2 * RETAIN || burns.prior == 0)
                && (burns.opening..=burns.opening + (height - cut) * crate::pool::MAX_BURN)
                    .contains(&self.burned),
            "invalid retained burns",
        )?;
        // Reverse the current period's issuance and burn before checking
        // the opening balance. Its own burn happened before the reduction.
        let kept = self
            .remaining
            .checked_add(self.burned - burns.opening)
            .and_then(|n| {
                n.checked_sub((height - cut) * TAIL_SUBSIDY + (self.prover_issued - opening_prover))
            })
            .ok_or(Error("missing tail rewards"))?;
        let imported = kept
            .checked_add(self.reduced)
            .and_then(|n| n.checked_add(burns.opening))
            .and_then(|n| n.checked_sub(opening_floor(cut) + opening_prover))
            .ok_or(Error("boundary omits retained subsidies"))?;
        require(
            kept <= RETAINED_LIMIT
                && (self.reduced == 0 || kept == RETAINED_LIMIT)
                && self.reduced <= maximum_reduction(cut),
            "invalid boundary reduction",
        )?;

        // The last opening funded exactly the renewed and expired amounts.
        // Only the first opening is fixed by issuance alone.
        let prior = if wrapped {
            MAX_HEIGHT - RETAIN
        } else {
            cut - RETAIN
        };
        let maximum = if prior == RETAIN {
            RETAIN * INITIAL_SUBSIDY + crate::amount::INITIAL_PROVER_ROOM
        } else {
            RETAINED_LIMIT
        };
        let opening = imported
            .checked_add(self.expired)
            .ok_or(Error("opening balance overflow"))?;
        require(
            (opening_floor(prior).saturating_sub(burns.prior)..=maximum).contains(&opening)
                && opening + RETAIN * subsidy(cut) + opening_prover <= CAPACITY + burns.opening,
            "invalid prior opening",
        )
    }
}

/// Integer-only verifier for one strand. Start at genesis and feed it
/// public master amounts in height order. This does not accept blocks or
/// authorize transactions.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct PoolLedger {
    tip: u64,
    // True only while one retained period precedes the label rollover.
    // Sealed boundaries always contain a single contiguous period.
    wrapped: bool,
    balances: VecDeque<u64>,
    supply: Supply,
    // Proof issuance in the latest completed period, dropped at the next cut.
    opening_prover: u64,
    burns: BurnHistory,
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
    #[cfg(test)]
    pub(super) fn advance(
        self,
        height: u64,
        credit: u64,
        moved: u64,
        fees: u64,
        ages: SpendAges,
    ) -> Result<Self> {
        self.advance_paid(height, credit, moved, fees, ages, 0)
    }

    pub(super) fn advance_paid(
        mut self,
        height: u64,
        credit: u64,
        moved: u64,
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
        // Only unburned fees can come from migration. The registration
        // burn comes from current funds and never creates a reward.
        let payments = moved.saturating_sub(fees);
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

impl Ledger {
    pub fn supply(&self) -> Supply {
        self.pools.supply()
    }

    pub fn check_supply(&self) -> Result<Supply> {
        self.pools.check_at(self.height)?;
        self.audit_live_supply()?;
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

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn prover_room(&self) -> u64 {
        self.pools.prover_room()
    }

    /// Remaining atoms as of the confirmed tip, including immature funds.
    pub fn pool_balance(&self, height: u64) -> Option<u64> {
        self.pools.pool_balance(height)
    }
}

impl PoolLedger {
    pub(super) fn check_live(&self, height: u64, live: LiveSupply) -> Result<()> {
        let first = first_retained(height);
        let previous = previous_period(height + 1);
        require(
            self.tip == height
                && self.balances.len() as u64 == height + 1 - first
                && self.supply.reduced == live.reduction
                && self.supply.issued == live.subsidies
                && self.supply.burned == live.burned
                && self.supply.remaining == live.remaining(),
            "retained supply mismatch",
        )?;
        for (h, &amount) in (first..=height).zip(&self.balances) {
            let expected = if h == previous {
                live.previous
            } else if h == height {
                live.current
            } else {
                0
            };
            require(amount == expected, "retained pool mismatch")?;
        }
        Ok(())
    }

    pub fn supply(&self) -> Supply {
        self.supply
    }

    pub(crate) fn prover_room(&self) -> u64 {
        CAPACITY
            .saturating_sub(self.supply.remaining)
            .saturating_sub(crate::amount::mining_reserve(self.tip))
    }

    pub fn pool_balance(&self, height: u64) -> Option<u64> {
        // Deductions address the old pool by the nominal previous period.
        // An external query may also use its original master label.
        let height = if self.tip == MAX_HEIGHT && height == LOOP_START {
            MAX_HEIGHT
        } else if self.wrapped {
            linear_height(height, self.tip)
        } else {
            height
        };
        let index = height.checked_sub(first_retained(self.tip))? as usize;
        self.balances.get(index).copied()
    }

    pub(super) fn scale(&self, height: u64) -> DecimalScale {
        DecimalScale::at_height(height).with_shortfall(self.supply.reduced)
    }

    fn sum(&self) -> Result<u64> {
        self.balances.iter().try_fold(0u64, |sum, &amount| {
            sum.checked_add(amount).ok_or(Error("pool sum overflow"))
        })
    }

    fn check_at(&self, height: u64) -> Result<()> {
        require(
            self.tip == height && height <= MAX_HEIGHT,
            "incorrect pool height",
        )?;
        let retained = height + 1 - first_retained(height);
        require(
            self.balances.len() as u64 == retained,
            "incorrect pool count",
        )?;
        require(self.sum()? == self.supply.remaining, "pool total mismatch")?;
        self.supply
            .check(height, self.wrapped, self.opening_prover, self.burns)
    }

    pub(super) fn apply(&mut self, stored: &Stored) -> Result<()> {
        let master = stored.master();
        self.apply_master(master.height(), master.pool(), master.spend_ages())
    }

    /// Replay the signed master amounts, including any registration burn.
    pub fn apply_master(
        &mut self,
        height: u64,
        pool: &crate::pool::MasterPool,
        ages: SpendAges,
    ) -> Result<()> {
        pool.check_balance(height, pool.fees())?;
        self.apply_step(
            height,
            pool.created(),
            (pool.fees(), pool.burned()),
            pool.deductions(),
            ages,
            pool.prover_reward(),
        )
    }

    /// All amounts are atoms. Supply nonzero deductions in strictly
    /// ascending source height order. Fees are part of the withdrawn amount.
    /// Use the standard ten-height payment lock.
    pub fn apply_amounts(
        &mut self,
        height: u64,
        credit: u64,
        fees: u64,
        deductions: impl IntoIterator<Item = (u64, u64)>,
    ) -> Result<()> {
        self.apply_amounts_with_age(height, credit, fees, deductions, SPEND_AGE)
    }

    /// Replay the payment age committed by the master. The integer audit
    /// checks the release schedule and pool backing. The caller separately
    /// verifies the confirmations authorizing an early release. A rejected transition
    /// leaves every balance unchanged.
    pub fn apply_amounts_with_age(
        &mut self,
        height: u64,
        credit: u64,
        fees: u64,
        deductions: impl IntoIterator<Item = (u64, u64)>,
        payment_age: u64,
    ) -> Result<()> {
        self.apply_amounts_with_ages(
            height,
            credit,
            fees,
            deductions,
            SpendAges {
                payment: payment_age,
                ..SpendAges::default()
            },
        )
    }

    /// Replay both signed ages. The node independently verifies the
    /// confirmations before adopting a block.
    pub fn apply_amounts_with_ages(
        &mut self,
        height: u64,
        credit: u64,
        fees: u64,
        deductions: impl IntoIterator<Item = (u64, u64)>,
        ages: SpendAges,
    ) -> Result<()> {
        self.apply_issuance(height, credit, fees, deductions, ages, 0)
    }

    /// Replay public amounts. The native validator separately checks the
    /// checkpoint ordinal, paying strand, coverage, beneficiary and receipt.
    pub fn apply_issuance(
        &mut self,
        height: u64,
        credit: u64,
        fees: u64,
        deductions: impl IntoIterator<Item = (u64, u64)>,
        ages: SpendAges,
        prover: u64,
    ) -> Result<()> {
        self.apply_step(height, credit, (fees, 0), deductions, ages, prover)
    }

    fn apply_step(
        &mut self,
        height: u64,
        credit: u64,
        (fees, burned): (u64, u64),
        deductions: impl IntoIterator<Item = (u64, u64)>,
        ages: SpendAges,
        prover: u64,
    ) -> Result<()> {
        require(
            crate::protocol::valid_checkpoint_amount(prover) && prover <= self.prover_room(),
            "invalid or unfunded checkpoint subsidy",
        )?;
        require((1..=MAX_HEIGHT).contains(&height), "invalid pool height")?;
        require(ages.valid(), "invalid maturity transition")?;
        let first = first_retained(height - 1);
        require(
            next_height(self.tip) == height
                && self.supply.issued == retained_issuance(self.tip) + self.supply.prover_issued
                && self.balances.len() as u64 == height - first,
            "nonconsecutive pool height",
        )?;
        let discard = (first_retained(height) - first) as usize;
        let mut supply = self.supply;
        let mut changes = Vec::new();
        let mut previous = 0;
        let mut moved = 0;
        let boundary = previous_period(height);
        for (source, amount) in deductions {
            require((first..height).contains(&source), "unknown source pool")?;
            require(source > previous && amount > 0, "invalid pool deduction")?;
            previous = source;
            let index = (source - first) as usize;
            let next = self.balances[index]
                .checked_sub(amount)
                .ok_or(Error("overdrawn source pool"))?;
            if source == boundary {
                // Replay may no longer have the old payment frames. Even
                // then the old pool must still cover its locked subsidies.
                require(
                    next >= locked_subsidies(boundary, height, self.supply.reduced, ages.reward),
                    "renewal consumes immature rewards",
                )?;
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
        require(
            burned <= fees && fees <= withdrawn && burned <= withdrawn - moved,
            "unfunded fees",
        )?;
        require(
            (withdrawn - burned).checked_add(subsidy(height) + prover) == Some(credit),
            "incorrect master pool balance",
        )?;
        let immature =
            self.immature
                .advance_paid(height, credit, moved, fees - burned, ages, prover)?;
        supply.remaining = supply
            .remaining
            .checked_add(credit)
            .ok_or(Error("supply overflow"))?;
        supply.prover_issued += prover;
        supply.burned += burned;
        if discard != 0 {
            supply.burned = supply
                .burned
                .checked_sub(self.burns.opening)
                .ok_or(Error("registration burn underflow"))?;
            supply.prover_issued = supply
                .prover_issued
                .checked_sub(self.opening_prover)
                .ok_or(Error("checkpoint issuance underflow"))?;
        }
        let opening_prover = if height.is_multiple_of(RETAIN) {
            supply.prover_issued
        } else {
            self.opening_prover
        };
        supply.issued = retained_issuance(height) + supply.prover_issued;
        if discard == 0 {
            let wrapped = self.wrapped || self.tip == MAX_HEIGHT;
            supply.check(height, wrapped, opening_prover, self.burns)?;
            self.opening_prover = opening_prover;
            for (index, balance) in changes {
                self.balances[index] = balance;
            }
            self.balances.push_back(credit);
            self.tip = height;
            self.wrapped = wrapped;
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
        next.burns = BurnHistory {
            opening: supply.burned,
            prior: self.burns.opening,
        };
        next.opening_prover = opening_prover;
        next.immature = immature;
        next.cut(height, discard)?;
        *self = next;
        Ok(())
    }

    fn cut(&mut self, height: u64, discard: usize) -> Result<()> {
        require(discard <= self.balances.len(), "missing expiring pools")?;
        self.wrapped = false;
        let before_expiry = self.supply.remaining;
        for amount in self.balances.drain(..discard) {
            self.supply.remaining = self
                .supply
                .remaining
                .checked_sub(amount)
                .ok_or(Error("excess expiry"))?;
        }
        let before = self.supply.remaining;
        self.supply.expired = before_expiry - before;
        self.supply.reduced = before.saturating_sub(RETAINED_LIMIT);
        if self.supply.reduced != 0 {
            // Difference successive rounded prefix totals in height order.
            // Their sum is exactly the target. Each pool still covers the
            // sum of its individually rounded confidential outputs.
            let ratio = self.scale(next_height(height)).ratio();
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
        }
        self.check_at(height)
    }

    // The pinned boundary authenticates the ratio for historical spends.
    pub(super) fn encode(&self, out: &mut Vec<u8>) {
        self.supply.expired.encode(out);
        self.supply.reduced.encode(out);
        self.burns.opening.encode(out);
        self.burns.prior.encode(out);
        #[cfg(feature = "paid-checkpoints")]
        self.opening_prover.encode(out);
        for balance in &self.balances {
            balance.encode(out);
        }
    }

    // Keep sparse test histories on the same boundary format as real cuts.
    #[cfg(test)]
    pub(super) fn test_snapshot(
        height: u64,
        remaining: u64,
        expired: u64,
        reduced: u64,
        prover: u64,
    ) -> Result<Self> {
        let mut state = Self {
            supply: Supply {
                expired,
                reduced,
                ..Supply::default()
            },
            opening_prover: prover,
            ..Self::default()
        };
        state.balances.resize(RETAIN as usize - 1, 0);
        state.balances.push_back(remaining);
        let mut bytes = Vec::new();
        state.encode(&mut bytes);
        Self::read(height, &mut Reader::new(&bytes))
    }

    pub(super) fn read(height: u64, input: &mut Reader<'_>) -> Result<Self> {
        require(
            (RETAIN..=MAX_HEIGHT).contains(&height) && height.is_multiple_of(RETAIN),
            "invalid pool boundary",
        )?;
        let mut result = Self {
            tip: height,
            wrapped: false,
            supply: Supply {
                issued: retained_issuance(height),
                prover_issued: 0,
                expired: u64::decode(input)?,
                reduced: u64::decode(input)?,
                burned: u64::decode(input)?,
                remaining: 0,
            },
            opening_prover: 0,
            burns: BurnHistory::default(),
            balances: VecDeque::new(),
            immature: Immature::default(),
        };
        result.burns = BurnHistory {
            opening: result.supply.burned,
            prior: u64::decode(input)?,
        };
        #[cfg(feature = "paid-checkpoints")]
        {
            let prover = u64::decode(input)?;
            require(prover <= CAPACITY, "invalid checkpoint issuance at cut")?;
            result.opening_prover = prover;
            result.supply.prover_issued = prover;
            result.supply.issued += prover;
        }
        for _ in first_retained(height)..=height {
            result.balances.push_back(u64::decode(input)?);
        }
        result.supply.remaining = result.sum()?;
        result.check_at(height)?;
        require(
            result.balances.back() == Some(&result.supply.remaining),
            "incorrect boundary carry",
        )?;
        Ok(result)
    }
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_public_issuance_survives_two_cuts_and_rejects_excess_credit() -> Result<()> {
    use crate::protocol::MAX_PROVER_REWARD;
    let mut pools = PoolLedger::default();
    let ages = SpendAges::default();
    let max = MAX_PROVER_REWARD;
    for invalid in [1, 19, max + 1] {
        assert!(
            pools
                .apply_issuance(1, INITIAL_SUBSIDY + invalid, 0, [], ages, invalid)
                .is_err()
        );
    }
    assert!(
        pools
            .apply_issuance(1, INITIAL_SUBSIDY + 1, 0, [], ages, 0)
            .is_err()
    );
    assert!(
        pools
            .apply_issuance(1, INITIAL_SUBSIDY, 0, [], ages, 20)
            .is_err()
    );
    assert_eq!(pools.supply(), Supply::default());
    // With no earlier prover issuance, the first advancing proof can
    // cover the full initial schedule on every strand at once.
    let first = crate::protocol::HISTORY_LIMIT * crate::protocol::STRANDS as u64;
    assert_eq!(first, 5_529_600);
    let mut carry = 0;
    for h in 1..=3 * RETAIN {
        let payment = if h == 2 * RETAIN + 1 { first } else { 0 };
        let incoming = (carry != 0).then_some((h - 1, carry));
        carry += subsidy(h) + payment;
        pools.apply_issuance(h, carry, 0, incoming, ages, payment)?;
        let expected = if h > 2 * RETAIN { first } else { 0 };
        assert_eq!(pools.supply().prover_issued, expected);
        if h.is_multiple_of(RETAIN) {
            assert_eq!(pools.supply().issued, carry);
            assert_eq!(pools.supply().remaining, carry);
            let mut bytes = Vec::new();
            pools.encode(&mut bytes);
            pools = PoolLedger::read(h, &mut Reader::new(&bytes))?;
            assert_eq!(pools.supply().prover_issued, expected);
            carry = 0;
        }
    }
    assert_eq!(pools.supply().expired, RETAIN * INITIAL_SUBSIDY);
    Ok(())
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_claims_leave_the_full_mining_schedule_available() -> Result<()> {
    use crate::protocol::{HISTORY_LIMIT, MAX_PROVER_REWARD};
    let mut pools = PoolLedger::default();
    let ages = SpendAges::default();
    let mut carry = 0;
    let mut h = 1;
    // Numerical stress case, independent of receipt arrival or mining rates.
    while pools.prover_room() > 0 {
        let amount = pools.prover_room().min(MAX_PROVER_REWARD);
        let incoming = (carry != 0).then_some((h - 1, carry));
        carry += INITIAL_SUBSIDY + amount;
        pools.apply_issuance(h, carry, 0, incoming, ages, amount)?;
        h += 1;
    }
    assert_eq!(
        pools.supply().prover_issued,
        crate::amount::INITIAL_PROVER_ROOM
    );
    let incoming = [(h - 1, carry)];
    assert!(
        pools
            .apply_issuance(h, carry + INITIAL_SUBSIDY + 20, 0, incoming, ages, 20)
            .is_err()
    );
    assert_eq!(pools.prover_room(), 0);
    for height in h..=HISTORY_LIMIT {
        if height == RETAIN + 1 {
            carry = 0;
        }
        let incoming = (carry != 0).then_some((height - 1, carry));
        carry += INITIAL_SUBSIDY;
        pools.apply_issuance(height, carry, 0, incoming, ages, 0)?;
    }
    assert!(pools.prover_room() >= MAX_PROVER_REWARD);
    assert_eq!(pools.supply().prover_issued, 0);
    Ok(())
}

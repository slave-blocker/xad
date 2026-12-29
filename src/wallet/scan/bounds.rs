//! Public ceilings on quiet sales. One signed payment pays one
//! buyer, and all buyers scan each height. No wallet openings are needed.
use super::{Observations, Period, maturity::Limits, ranked::Sources};
use crate::ledger::{FundingPayment, Ledger};
use crate::protocol::{RETAIN, SPEND_AGE, distance, previous_period, subsidy};
use crate::{Error, Result, require};

const WINDOW: usize = SPEND_AGE as usize;

/// Upper bounds, not evidence that any counterfeit value exists.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SaleBound {
    pub first: u64,
    pub last: u64,
    pub payments: u64,
    pub sales: u64,
    pub gross_atoms: u128,
}

/// A prefix total cannot decrease. A cap on this window limits the new
/// prefix to the prefix before it plus that cap. Clip any earlier totals
/// above the new maximum, since future evidence can constrain old receipts.
#[derive(Default)]
struct Prefix {
    totals: [u128; WINDOW],
}

impl Prefix {
    fn total(&self) -> u128 {
        self.totals[WINDOW - 1]
    }

    fn advance(&mut self, single: u128, window: u128, length: usize) {
        let before = self.totals[WINDOW - length];
        let next = (self.total() + single).min(before + window);
        self.totals.rotate_left(1);
        for value in &mut self.totals {
            *value = (*value).min(next);
        }
        self.totals[WINDOW - 1] = next;
    }
}

#[derive(Default)]
struct BodyCaps {
    possible: u128,
    gross: u128,
}

impl BodyCaps {
    fn include(&mut self, cap: u128, minimum: u64, payments: usize) {
        if cap >= u128::from(minimum) {
            // Each batch member can pay a different buyer. In isolation
            // each buyer can observe up to the entire group ceiling.
            self.possible += payments as u128;
            self.gross += cap * payments as u128;
        }
    }
}

#[derive(Default)]
struct History {
    payments: [u64; WINDOW],
    sales: Prefix,
    gross: Prefix,
}

impl History {
    fn advance(&mut self, limits: Limits, buyers: u64, minimum: u64, bodies: Option<BodyCaps>) {
        let payments = limits.payments as u64;
        self.payments.rotate_left(1);
        self.payments[WINDOW - 1] = payments;
        // Only buyers with at least one sale can contribute. Even 'any'
        // is capped by the number of transactions in the window.
        let length = limits.window.length;
        let active = buyers.min(self.payments[WINDOW - length..].iter().sum());
        let (window_count, window) = limits.window.bounds(active as usize, minimum);
        let mut count = limits.possible_sales(minimum);
        let mut single = limits.outputs as u128 * u128::from(limits.output);
        if let Some(caps) = bodies {
            count = count.min(caps.possible);
            single = single.min(caps.gross);
        }
        // Each buyer has to fit a whole number of sales in the batch.
        let batch = u128::from(limits.batch);
        let active = u128::from(buyers).min(count);
        count = count.min(active * (batch / u128::from(minimum)));
        single = single.min(count.min(active) * batch);
        let gross = if count == 0 { 0 } else { single };
        let minimum = u128::from(minimum);
        self.gross.advance(gross, window, length);
        self.sales
            .advance(count.min(single / minimum), window_count, length);
    }
}

impl Limits {
    fn body_caps(
        &self,
        chain: &Ledger,
        height: u64,
        ceilings: &[u64],
        minimum: u64,
    ) -> Result<BodyCaps> {
        let mut caps = BodyCaps::default();
        for tx in chain
            .funding_payments(height)
            .ok_or(Error("missing retained payment records"))?
        {
            let cap = self.payment_cap(chain, tx, ceilings);
            let payments = if tx.migration() > 0 {
                tx.sources().len()
            } else {
                1
            };
            caps.include(cap, minimum, payments);
        }
        Ok(caps)
    }

    // Public ceilings dominate each buyer's private ones. Grant every
    // hidden current source its height's maximum, even if already spent.
    fn payment_cap(&self, chain: &Ledger, tx: FundingPayment<'_>, ceilings: &[u64]) -> u128 {
        let boundary = tx.boundary;
        let public = Observations::default();
        let slots = tx.sources().len() - usize::from(tx.migration() > 0);
        let ceiling = |id| public.current_ceiling(chain, id, ceilings, boundary, u64::MAX);
        let matched = Sources::current_maximum(tx, slots, ceiling);
        let funds = u128::from(tx.migration()) + matched.min(self.window.mature_total(slots));
        funds
            .saturating_sub(u128::from(tx.fee()))
            .min(u128::from(self.batch))
            .min(tx.outputs as u128 * u128::from(self.output))
    }

    fn possible_sales(&self, minimum: u64) -> u128 {
        if self.output == 0 || self.batch < minimum {
            return 0;
        }
        // A sale may have several outputs. Every other transaction must
        // keep at least one, even when only aggregate counts are used.
        let extra = minimum.div_ceil(self.output) - 1;
        let count = self.payments as u128;
        if extra == 0 {
            count
        } else {
            count.min((self.outputs - self.payments) as u128 / u128::from(extra))
        }
    }
}

/// Bound gross receipts and count separately for an inclusive retained
/// range of physical labels. None selects all buyers or the complete retained history.
/// The minimum is the gross amount per sale, in atoms at confirmation.
pub fn sale_bound(
    chain: &Ledger,
    buyers: Option<u64>,
    minimum: u64,
    range: Option<(u64, u64)>,
) -> Result<SaleBound> {
    compute_bound(chain, buyers, minimum, range, false)
}

impl SaleBound {
    /// Tighten the bound using payment groups and funding rows. These facts
    /// survive pruning even when the original signatures are unavailable.
    pub fn with_bodies(
        chain: &Ledger,
        buyers: Option<u64>,
        minimum: u64,
        range: Option<(u64, u64)>,
    ) -> Result<Self> {
        compute_bound(chain, buyers, minimum, range, true)
    }
}

fn compute_bound(
    chain: &Ledger,
    buyers: Option<u64>,
    minimum: u64,
    range: Option<(u64, u64)>,
    use_bodies: bool,
) -> Result<SaleBound> {
    let buyers = buyers.unwrap_or(u64::MAX);
    require(buyers > 0, "buyer count must be positive")?;
    require(minimum > 0, "minimum receipt must be positive")?;
    chain.audit_supply()?;
    if chain.height() == 0 && range.is_none() {
        return Ok(SaleBound::default());
    }
    let (first, last) = range.unwrap_or((chain.first_height(), chain.height()));
    // Both endpoints must exist under their exact physical labels. A
    // numerically smaller last label is valid across the rotation.
    require(
        chain.master(first).is_some()
            && chain.master(last).is_some()
            && distance(first, last).is_some(),
        "sale range outside retained history",
    )?;
    let mut result = SaleBound {
        first,
        last,
        ..SaleBound::default()
    };
    let mut period = Period::default();
    let mut history = History::default();
    let mut started = false;
    for master in chain.masters() {
        let height = master.height();
        if height == previous_period(height) + 1 {
            period = Period::default();
            history = History::default();
        }
        require(
            master.pool().miner_fees().checked_add(subsidy(height)) == Some(master.reward()),
            "reward differs from subsidy plus unburned fees",
        )?;
        // Start warming up at the period boundary even for a short query.
        period.advance_with_prover(
            height,
            master.spend_ages().reward,
            master.reward(),
            master.reward_outputs(),
            0,
            master.prover_reward(),
        );
        let limits = period.limits(chain, master)?;
        if use_bodies {
            // Keep the correct index even for pruned and pre-query heights.
            period.unseen.push(limits.output);
        }
        started |= height == first;
        if !started {
            continue;
        }
        result.payments += limits.payments as u64;
        let caps = if use_bodies {
            Some(limits.body_caps(chain, height, &period.unseen, minimum)?)
        } else {
            None
        };
        history.advance(limits, buyers, minimum, caps);
        if height == last || height.is_multiple_of(RETAIN) {
            result.gross_atoms += history.gross.total();
            result.sales +=
                u64::try_from(history.sales.total()).map_err(|_| Error("sale count overflow"))?;
        }
        if height == last {
            break;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId};
    use crate::transaction::{BATCH_SIZE, MIN_BATCH_FEE};
    use crate::wallet::scan::maturity::Activity;

    #[test]
    fn early_respends_count_once_each_in_distinct_spending_windows() -> Result<()> {
        let mut period = Period::default();
        let mut seen = Observations::default();
        let mut history = History::default();
        let first = RETAIN + 1;
        // Isolate the integer ceilings. Move 100 atoms, pay one in fees,
        // then let the same 99 atoms pass through successive receipts.
        for i in 0..=2 * SPEND_AGE {
            let age = if i == 0 { SPEND_AGE } else { 1 };
            let activity = Activity {
                inputs: 1,
                payments: 1,
                outputs: 1,
                moved: if i == 0 { 100 } else { 0 },
                fees: u128::from(i == 0),
            };
            let limits = period.payment_limits(age, 99, activity)?;
            assert_eq!(limits.output, 99);
            assert_eq!(limits.window.length, 1);
            let height = first + i;
            seen.receipts.insert(
                OutputId {
                    height,
                    index: FIRST_PAYMENT_INDEX,
                },
                99,
            );
            assert!(seen.check_window(height, &limits.window).is_none());
            history.advance(limits, 1, 99, None);
            assert_eq!(history.sales.total(), u128::from(i + 1));
            assert_eq!(history.gross.total(), u128::from(i + 1) * 99);
        }
        // No more releases. A growing window must leave earlier sales intact.
        for age in 2..=SPEND_AGE {
            let limits = period.payment_limits(age, 99, Activity::default())?;
            assert_eq!(limits.window.length, age as usize);
            history.advance(limits, 1, 99, None);
            assert_eq!(history.sales.total(), u128::from(2 * SPEND_AGE + 1));
        }
        Ok(())
    }

    #[test]
    fn a_renewal_batch_can_pay_64_buyers() -> Result<()> {
        let net = BATCH_SIZE as u64 * 99;
        let moved = net + MIN_BATCH_FEE;
        let activity = Activity {
            inputs: BATCH_SIZE,
            payments: BATCH_SIZE,
            outputs: BATCH_SIZE,
            moved: moved.into(),
            fees: u128::from(MIN_BATCH_FEE),
        };
        for buyers in [1, BATCH_SIZE as u64] {
            let limits = Period::default().payment_limits(SPEND_AGE, moved, activity)?;
            let mut caps = BodyCaps::default();
            caps.include(net.into(), 99, BATCH_SIZE);
            let mut history = History::default();
            history.advance(limits, buyers, 99, Some(caps));
            assert_eq!(history.sales.total(), BATCH_SIZE as u128);
            assert_eq!(history.gross.total(), u128::from(net * buyers));
        }
        Ok(())
    }
}

//! Bounds for a whole master. Each referenced position can supply at
//! most one input even when it occurs in several different payments.
use super::{Graph, Input, Origin};
use crate::amount::Ratio;
use crate::ledger::Spend;
use crate::protocol::{OutputId, previous_period};
use crate::{Error, Result, require};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Slots {
    positions: BTreeSet<OutputId>,
    inputs: usize,
}

/// Marginal costs for selecting different positions. A source contributes
/// its maximum at most once. Its minimum is compulsory only when all
/// outstanding positions from that source have been taken.
#[derive(Default)]
struct Costs {
    lower: Vec<u64>,
    upper: Vec<u64>,
}

impl Costs {
    fn include(&mut self, seen: usize, remaining: usize, low: u64, high: u64) {
        debug_assert!(seen > 0 && seen <= remaining);
        let start = self.lower.len();
        self.lower.resize(start + seen, 0);
        self.upper.resize(start + seen, 0);
        if seen == remaining {
            self.lower[start + seen - 1] = low;
        }
        self.upper[start] = high;
    }

    /// The sum of the k cheapest marginal costs is a floor. The k
    /// largest possible contributions give a ceiling. Both are monotone.
    fn totals(mut self, count: usize) -> Result<(u128, u128)> {
        require(
            count <= self.lower.len(),
            "too few distinct payment sources",
        )?;
        self.lower.sort_unstable();
        self.upper.sort_unstable_by(|a, b| b.cmp(a));
        let sum = |amounts: &[u64]| amounts[..count].iter().copied().map(u128::from).sum();
        Ok((sum(&self.lower), sum(&self.upper)))
    }
}

impl Graph<'_> {
    // Every ordinary payment uses current inputs. A renewal uses one
    // preceding-period input. Both counts are fixed by the signed tags.
    fn slots(&self) -> (Slots, Slots) {
        let mut current = Slots::default();
        let mut older = Slots::default();
        for ordinal in 0..self.candidate.groups.len() {
            let payment = Origin::payment(self.candidate.height, ordinal);
            let tx = self.payment(payment);
            let slots = if tx.is_renewal() {
                &mut older
            } else {
                &mut current
            };
            slots.inputs += tx.count();
            for index in 0..tx.count() as u8 {
                slots
                    .positions
                    .extend(self.choices(Input { payment, index }));
            }
        }
        (current, older)
    }

    fn costs(&self, slots: &BTreeSet<OutputId>, ratio: Option<Ratio>) -> Result<Costs> {
        let mut sources = BTreeMap::<Origin, usize>::new();
        for &id in slots {
            let (origin, _) = self.source(id).ok_or(Error("missing batch source"))?;
            *sources.entry(origin).or_default() += 1;
        }
        let mut costs = Costs::default();
        for (origin, seen) in sources {
            let total = self.total(origin);
            let count = total.positions;
            let (mut low, mut high) = (total.bounds.low, total.bounds.high);
            require(seen <= count, "excess batch source positions")?;
            if let Some(r) = ratio.filter(|r| r.before != r.kept) {
                low = r.divide(low).0.saturating_sub((count - 1) as u64);
                high = r.upper(high, count);
            }
            costs.include(seen, count, low, high);
        }
        Ok(costs)
    }

    pub(in crate::ledger::trail) fn batch_debit(&self) -> Result<Spend> {
        let frame = self.candidate;
        let boundary = previous_period(frame.height);
        let mut debit = frame.debit;
        let moved = u128::from(debit.previous);
        let (current, older) = self.slots();
        let (low, high) = self
            .costs(&current.positions, None)?
            .totals(current.inputs)?;
        let least = u128::from(debit.current_minimum);
        let mut most = least;
        let mut older_max = moved;
        for group in &frame.groups {
            let slack = u128::from(group.available - group.prepaid);
            if group.private_max > 0 {
                older_max += slack;
            } else {
                most += slack;
            }
        }

        require(
            low <= most && high >= least && older.inputs <= older.positions.len(),
            "master totals require incompatible distinct sources",
        )?;
        // A replay after pruning must reproduce the same current floor.
        // Old evidence can still rule out an impossible debit while present.
        if older.inputs > 0 && self.includes(boundary) {
            let prior = self.costs(&older.positions, Some(self.scale.ratio()))?;
            let (min, max) = prior.totals(older.inputs)?;
            require(
                min <= older_max && moved <= max,
                "renewals require incompatible distinct sources",
            )?;
        }
        let minimum =
            u64::try_from(low.max(least)).map_err(|_| Error("minimum master debit overflow"))?;
        debit.payment_minimum = debit
            .payment_minimum
            .checked_add(minimum - debit.current_minimum)
            .ok_or(Error("minimum payment hold overflow"))?;
        debit.current_minimum = minimum;
        Ok(debit)
    }
}

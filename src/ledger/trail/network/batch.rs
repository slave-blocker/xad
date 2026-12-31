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
    current: BTreeSet<OutputId>,
    older: BTreeSet<OutputId>,
    inputs: usize,
    need_current: usize,
    need_older: usize,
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
    fn totals(mut self, count: usize) -> Vec<(u128, u128)> {
        self.lower.sort_unstable();
        self.upper.sort_unstable_by(|a, b| b.cmp(a));
        let mut totals = vec![(0, 0)];
        let mut low = 0u128;
        let mut high = 0u128;
        for (min, max) in self.lower.into_iter().zip(self.upper).take(count) {
            low += u128::from(min);
            high += u128::from(max);
            totals.push((low, high));
        }
        totals
    }
}

impl Graph<'_> {
    fn slots(&self, boundary: u64) -> Slots {
        let mut slots = Slots::default();
        for ordinal in 0..self.candidate.groups.len() {
            let payment = Origin::payment(self.candidate.height, ordinal);
            let tx = self.payment(payment);
            let mut older_only = 0;
            for index in 0..tx.count() as u8 {
                let mut older = false;
                let mut current = false;
                for id in self.choices(Input { payment, index }) {
                    if previous_period(id.height) != boundary {
                        slots.older.insert(id);
                        older = true;
                    } else {
                        slots.current.insert(id);
                        current = true;
                    }
                }
                slots.inputs += 1;
                slots.need_current += usize::from(!older);
                older_only += usize::from(!current);
            }
            slots.need_older += older_only.max(usize::from(tx.is_renewal()));
        }
        slots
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
                high = r.divide(high).0;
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
        let slots = self.slots(boundary);
        let here = self.costs(&slots.current, None)?.totals(slots.inputs);
        let prior = self
            .includes(boundary)
            .then(|| self.costs(&slots.older, Some(self.scale.ratio())))
            .transpose()?
            .map(|c| c.totals(slots.inputs));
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

        let mut floor = None;
        let mut feasible = false;
        for (count, &(low, high)) in here.iter().enumerate().skip(slots.need_current) {
            let older = slots.inputs - count;
            if older < slots.need_older || older > slots.older.len() || low > most || high < least {
                continue;
            }
            // Only persist the part reproducible from the retained period.
            // Older amounts can reject an impossible choice while available.
            floor.get_or_insert(low.max(least));
            if prior.as_ref().is_none_or(|old| {
                let (min, max) = old[older];
                min <= older_max && moved <= max
            }) {
                feasible = true;
                break;
            }
        }
        require(
            feasible,
            "master totals require incompatible distinct sources",
        )?;
        let minimum = u64::try_from(floor.expect("at least one count"))
            .map_err(|_| Error("minimum master debit overflow"))?;
        debit.payment_minimum = debit
            .payment_minimum
            .checked_add(minimum - debit.current_minimum)
            .ok_or(Error("minimum payment hold overflow"))?;
        debit.current_minimum = minimum;
        Ok(debit)
    }
}

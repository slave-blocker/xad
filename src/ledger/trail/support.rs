//! An ordinary payment chooses one current-period amount per ring.
//! Keep possible integer sums as disjoint runs, then intersect them
//! with the sums available from distinct sources. A renewal has one
//! old input and uses its own reservation check.
mod counts;
use crate::{Error, Result};
pub(super) use counts::Counts;

// Limit work per payment independently of monetary magnitude. Joining
// runs can add possibilities. It must never remove a genuine one.
const MAX_TERMS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub(super) struct Span {
    pub low: u64,
    pub high: u64,
}

impl Span {
    fn sum(self, other: Self) -> Option<Self> {
        Some(Self {
            low: self.low.checked_add(other.low)?,
            high: self.high.saturating_add(other.high),
        })
    }

    fn extend(&mut self, other: Self) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
    }
}

fn merge_runs(spans: &mut Vec<Span>) {
    spans.sort_unstable();
    let mut next = 0;
    for i in 0..spans.len() {
        let item = spans[i];
        if next > 0 && item.low <= spans[next - 1].high.saturating_add(1) {
            spans[next - 1].extend(item);
        } else {
            spans[next] = item;
            next += 1;
        }
    }
    spans.truncate(next);
}

fn coalesce(spans: &mut Vec<Span>, limit: usize) -> bool {
    merge_runs(spans);
    if spans.len() <= limit {
        return false;
    }
    let size = spans.len().div_ceil(limit);
    *spans = spans
        .chunks(size)
        .map(|part| Span {
            low: part[0].low,
            high: part[part.len() - 1].high,
        })
        .collect();
    true
}

pub(super) struct Sums {
    runs: Vec<Span>,
    widened: bool,
}

impl Default for Sums {
    fn default() -> Self {
        Self {
            runs: vec![Span::default()],
            widened: false,
        }
    }
}

impl Sums {
    pub fn include(&mut self, mut choices: Vec<Span>) {
        self.widened |= coalesce(&mut choices, MAX_TERMS);
        let mut next = Vec::with_capacity(self.runs.len() * choices.len());
        for &prior in &self.runs {
            next.extend(choices.iter().filter_map(|&amount| prior.sum(amount)));
        }
        self.widened |= coalesce(&mut next, MAX_TERMS);
        self.runs = next;
    }

    pub fn bounds(&self, required: Span) -> Result<Vec<Span>> {
        let mut spans = Vec::new();
        for run in &self.runs {
            let low = run.low.max(required.low);
            let high = run.high.min(required.high);
            if low <= high {
                spans.push(Span { low, high });
            }
        }
        if spans.is_empty() {
            return Err(Error("payment total missing from possible ring sums"));
        }
        Ok(spans)
    }

    pub fn widened(&self) -> bool {
        self.widened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(value: u64) -> Span {
        Span {
            low: value,
            high: value,
        }
    }

    fn includes(spans: &[Span], value: u64) -> bool {
        spans.iter().any(|s| (s.low..=s.high).contains(&value))
    }

    #[test]
    fn two_input_totals_match_enumeration_with_shared_outputs() {
        // Powers of three give each pair a unique sum, including repeats.
        // Try all 225 pairs of nonempty subsets of these four sources.
        let values = [1u64, 3, 9, 27];
        let choices = |mask: u8| {
            values
                .iter()
                .copied()
                .enumerate()
                .filter_map(|(i, v)| (mask & (1 << i) != 0).then_some(v))
                .collect::<Vec<_>>()
        };
        for left in 1..16 {
            for right in 1..16 {
                let mut sums = Sums::default();
                let mut counts = Counts::new(2);
                for mask in [left, right] {
                    sums.include(choices(mask).into_iter().map(exact).collect());
                }
                for value in choices(left | right) {
                    counts.include(1, 1, &[exact(value)]);
                }
                let required = Span { low: 0, high: 54 };
                let (runs, widened) = sums.distinct_bounds(required, &counts).unwrap_or_default();
                assert!(!widened && !sums.widened());
                let (a, b) = (choices(left), choices(right));
                for total in 0..=54 {
                    let possible = a.iter().any(|x| b.iter().any(|y| x != y && x + y == total));
                    assert_eq!(includes(&runs, total), possible, "{left} {right} {total}");
                }
            }
        }
    }

    #[test]
    fn widening_preserves_each_possible_sum_and_never_wraps() -> Result<()> {
        let mut sums = Sums::default();
        sums.include((0..=MAX_TERMS).map(|i| exact(3 * i as u64)).collect());
        sums.include(vec![exact(5), exact(u64::MAX)]);
        let runs = sums.bounds(Span {
            low: 0,
            high: u64::MAX,
        })?;
        assert!(sums.widened());
        assert!(runs.len() <= MAX_TERMS);
        assert!(includes(&runs, u64::MAX));
        assert!(!includes(&runs, 0));
        for i in 0..=MAX_TERMS {
            assert!(includes(&runs, 5 + 3 * i as u64));
        }
        Ok(())
    }
}

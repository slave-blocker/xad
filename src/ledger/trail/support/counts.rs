//! Coefficient of z^k in a product over distinct funding sources.
//! The ring product imposes one choice per input. This second product
//! imposes finite multiplicity even when many rings share a source.
use super::{MAX_TERMS, Span, Sums, coalesce};
use crate::{Error, Result};

// Limit the secondary calculation separately. Wider runs only add
// possibilities. Most coefficients consist of a single run.
const RUNS_PER_COUNT: usize = 16;

pub(in crate::ledger::trail) struct Counts {
    by_count: Vec<Vec<Span>>,
    widened: bool,
}

impl Counts {
    pub fn new(inputs: usize) -> Self {
        let mut by_count = vec![vec![]; inputs + 1];
        by_count[0].push(Span::default());
        Self {
            by_count,
            widened: false,
        }
    }

    /// Picking every remaining output of one payment restores its
    /// entire residual sum. A strict subset can account for any share.
    pub fn include(&mut self, selectable: usize, remaining: usize, totals: &[Span]) {
        let maximum = totals.last().expect("nonempty source support").high;
        let partial = [Span {
            low: 0,
            high: maximum,
        }];
        // Descending order prevents reuse of this source while updating.
        for count in (1..self.by_count.len()).rev() {
            let (before, after) = self.by_count.split_at_mut(count);
            let result = &mut after[0];
            for take in 1..=selectable.min(count) {
                let prior = &before[count - take];
                if prior.is_empty() {
                    continue;
                }
                let choices = if take == remaining { totals } else { &partial };
                for &option in choices {
                    for &span in prior {
                        if let Some(sum) = span.sum(option) {
                            result.push(sum);
                        }
                    }
                }
            }
            self.widened |= coalesce(result, RUNS_PER_COUNT);
        }
    }
}

fn intersection(a: &[Span], b: &[Span], into: &mut Vec<Span>) {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let low = a[i].low.max(b[j].low);
        let high = a[i].high.min(b[j].high);
        if low <= high {
            into.push(Span { low, high });
        }
        if a[i].high <= b[j].high {
            i += 1;
        } else {
            j += 1;
        }
    }
}

impl Sums {
    /// Each ring must use a distinct output. The required count is fixed
    /// because all the inputs of an ordinary payment belong to one period.
    pub fn distinct_bounds(&self, required: Span, counts: &Counts) -> Result<(Vec<Span>, bool)> {
        let sums = self.bounds(required)?;
        let distinct = counts.by_count.last().expect("at least the zero-input sum");
        let mut bounds = Vec::new();
        intersection(&sums, distinct, &mut bounds);
        if bounds.is_empty() {
            return Err(Error(
                "payment requires more value from distinct sources than possible",
            ));
        }
        let widened = coalesce(&mut bounds, MAX_TERMS) || counts.widened;
        Ok((bounds, widened))
    }
}

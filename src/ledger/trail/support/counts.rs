//! Coefficient of z^k in a product over distinct funding sources.
//! The ring product imposes one choice per input. This second product
//! imposes finite multiplicity even when many rings share a source.
use super::{MAX_TERMS, Span, Sums, merge_runs};
use crate::amount::Ratio;
use crate::{Error, Result};

// Limit the secondary calculation separately. Wider runs only add
// possibilities. Most coefficients consist of a single run.
const RUNS_PER_COUNT: usize = 16;

pub(in crate::ledger::trail) struct Counts {
    by_count: Vec<Vec<Span>>,
    cap: u64,
    widened: bool,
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

impl Counts {
    pub fn new(inputs: usize, cap: u64) -> Self {
        let mut by_count = vec![vec![]; inputs + 1];
        by_count[0].push(Span::default());
        Self {
            by_count,
            cap,
            widened: false,
        }
    }

    /// Picking every remaining output of one payment restores its
    /// entire residual sum. A strict subset can account for any share.
    pub fn include(
        &mut self,
        selectable: usize,
        remaining: usize,
        totals: &[Span],
        ratio: Option<Ratio>,
    ) {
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
                    let term = match ratio {
                        Some(r) if r.before != r.kept => Span {
                            low: r.divide(option.low).0.saturating_sub((take - 1) as u64),
                            high: r.divide(option.high).0,
                        },
                        _ => option,
                    };
                    for &span in prior {
                        if let Some(sum) = span.sum(term, self.cap) {
                            result.push(sum);
                        }
                    }
                }
            }
            self.widened |= coalesce(result, RUNS_PER_COUNT);
        }
    }

    pub(super) fn has(&self, count: usize, target: u64) -> bool {
        self.by_count[count]
            .iter()
            .any(|s| (s.low..=s.high).contains(&target))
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
    /// Intersect both products, retaining only bounds that can also be
    /// reconstructed if the old period later leaves the history.
    pub fn distinct_bounds(
        &self,
        moved: u64,
        required: Span,
        here: &Counts,
        prior: Option<&Counts>,
        older_slots: usize,
    ) -> Result<(Vec<Span>, bool)> {
        let inputs = here.by_count.len() - 1;
        let durable = self.bounds(moved, required)?;
        let detailed = self
            .detailed
            .as_ref()
            .map(|p| p.compatible(moved, required))
            .transpose()?;
        let mut bounds = Vec::new();
        let mut witnesses = Vec::new();
        for old_count in usize::from(moved > 0)..=older_slots.min(inputs) {
            let values = &here.by_count[inputs - old_count];
            intersection(&durable, values, &mut bounds);
            if let Some(old) = prior {
                if old.has(old_count, moved) {
                    intersection(
                        detailed.as_deref().unwrap_or(&durable),
                        values,
                        &mut witnesses,
                    );
                }
            }
        }
        if bounds.is_empty() || (prior.is_some() && witnesses.is_empty()) {
            return Err(Error(
                "payment requires more value from distinct sources than possible",
            ));
        }
        let widened =
            coalesce(&mut bounds, MAX_TERMS) || here.widened || prior.is_some_and(|p| p.widened);
        Ok((bounds, widened))
    }
}

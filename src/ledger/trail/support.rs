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

#[cfg(all(test, xad_local_tests))]
include!("../../../tests/unit/ledger/trail/support.rs");

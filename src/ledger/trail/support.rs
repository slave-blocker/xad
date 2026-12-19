//! Support of products of two-variable generating functions. The
//! exponent of x counts previous-period atoms and y counts current ones.
//! Only existence matters. No coefficient or evaluation goes on the wire.
mod counts;
use crate::{Error, Result};
pub(super) use counts::Counts;

// Limit work per payment independently of monetary magnitude. Joining
// rectangles can add possibilities. It must never remove a genuine one.
const MAX_TERMS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub(super) struct Span {
    pub low: u64,
    pub high: u64,
}

impl Span {
    fn sum(self, other: Self, cap: u64) -> Option<Self> {
        let low = self.low.checked_add(other.low)?;
        (low <= cap).then_some(Self {
            low,
            high: self.high.saturating_add(other.high).min(cap),
        })
    }

    fn extend(&mut self, other: Self) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub(super) struct Term {
    older: Span,
    current: Span,
}

impl Term {
    pub fn older(low: u64, high: u64) -> Self {
        Self {
            older: Span { low, high },
            ..Self::default()
        }
    }

    pub fn current(low: u64, high: u64) -> Self {
        Self {
            current: Span { low, high },
            ..Self::default()
        }
    }

    fn multiply(self, other: Self, moved: u64) -> Option<Self> {
        Some(Self {
            older: self.older.sum(other.older, moved)?,
            current: self.current.sum(other.current, u64::MAX - moved)?,
        })
    }

    fn extend(&mut self, other: Self) {
        self.older.extend(other.older);
        self.current.extend(other.current);
    }
}

/// Merge adjacent or overlapping integer runs with exactly the same
/// other axis. Swapping the axes twice also coalesces vertical runs.
fn normalize(terms: &mut Vec<Term>) {
    for _ in 0..2 {
        terms.sort_unstable();
        let mut next = 0;
        for i in 0..terms.len() {
            let item = terms[i];
            if next > 0 {
                let prior = &mut terms[next - 1];
                if prior.older == item.older
                    && item.current.low <= prior.current.high.saturating_add(1)
                {
                    prior.current.extend(item.current);
                    continue;
                }
            }
            terms[next] = item;
            next += 1;
        }
        terms.truncate(next);
        for term in &mut *terms {
            std::mem::swap(&mut term.older, &mut term.current);
        }
    }
}

#[derive(Clone)]
struct Product {
    terms: Vec<Term>,
    widened: bool,
}

impl Default for Product {
    fn default() -> Self {
        Self {
            terms: vec![Term::default()],
            widened: false,
        }
    }
}

impl Product {
    fn limit(&mut self, terms: &mut Vec<Term>) {
        normalize(terms);
        if terms.len() > MAX_TERMS {
            self.widened = true;
            let size = terms.len().div_ceil(MAX_TERMS);
            *terms = terms
                .chunks(size)
                .map(|chunk| {
                    let mut hull = chunk[0];
                    for &term in &chunk[1..] {
                        hull.extend(term);
                    }
                    hull
                })
                .collect();
        }
    }

    fn multiply(&mut self, factors: &mut Vec<Term>, moved: u64) {
        self.limit(factors);
        let mut next = Vec::with_capacity(self.terms.len() * factors.len());
        for &prior in &self.terms {
            for &term in &*factors {
                if let Some(product) = prior.multiply(term, moved) {
                    next.push(product);
                }
            }
        }
        self.limit(&mut next);
        self.terms = next;
    }

    fn compatible(&self, moved: u64, required: Span) -> Result<Vec<Span>> {
        let mut spans = Vec::new();
        for term in &self.terms {
            if term.older.high != moved {
                continue;
            }
            let low = term.current.low.max(required.low);
            let high = term.current.high.min(required.high);
            if low <= high {
                spans.push(Span { low, high });
            }
        }
        if spans.is_empty() {
            return Err(Error("payment total missing from possible ring sums"));
        }
        merge_runs(&mut spans);
        Ok(spans)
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

/// The durable bounds of the new period must also follow from a replay
/// starting at its boundary. In addition, check older evidence while it
/// is present. That check can reject but never changes the durable bounds.
#[derive(Default)]
pub(super) struct Sums {
    durable: Product,
    detailed: Option<Product>,
}

impl Sums {
    pub fn include(&mut self, mut current: Vec<Term>, mut older: Vec<Term>, moved: u64) {
        if !older.is_empty() {
            let full = self.detailed.get_or_insert_with(|| self.durable.clone());
            older.extend_from_slice(&current);
            full.multiply(&mut older, moved);
            current.push(Term::older(0, moved));
        } else if let Some(full) = &mut self.detailed {
            full.multiply(&mut current, moved);
        }
        self.durable.multiply(&mut current, moved);
    }

    pub fn bounds(&self, moved: u64, required: Span) -> Result<Vec<Span>> {
        if let Some(full) = &self.detailed {
            full.compatible(moved, required)?;
        }
        self.durable.compatible(moved, required)
    }

    pub fn widened(&self) -> bool {
        self.durable.widened || self.detailed.as_ref().is_some_and(|p| p.widened)
    }
}

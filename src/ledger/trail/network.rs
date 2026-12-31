//! An old-period withdrawal is a demand on the old graph and a
//! bounded credit to the new graph. No flow edge crosses a cut.
mod batch;
use super::flow::Network;
use super::records::{Frame, Payment};
use super::support::{Counts, Span, Sums, Term};
use crate::amount::DecimalScale;
use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId, previous_period};
use crate::transaction::MAX_INPUTS;
use crate::{Error, Result, require};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

const _: () = assert!(MAX_INPUTS <= u64::BITS as usize);

/// One source for every miner allocation, one shared source for all
/// outputs of the same ordinary transaction. Indices are local ordinals.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Origin {
    pub height: u64,
    index: u32,
}

impl Origin {
    pub fn payment(height: u64, ordinal: usize) -> Self {
        Self {
            height,
            index: FIRST_PAYMENT_INDEX + ordinal as u32,
        }
    }

    fn ordinal(self) -> usize {
        (self.index - FIRST_PAYMENT_INDEX) as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Input {
    pub payment: Origin,
    pub index: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Vertex {
    // All uses of a payment's outputs pass through a single gate.
    Available(Origin),
    Pay(Origin),
    Withdraw(Origin),
    Current(Input),
    Older(Input),
}

impl Vertex {
    pub fn period_end_or_later(self) -> u64 {
        match self {
            Self::Available(tx) | Self::Pay(tx) => tx.height,
            Self::Current(input) => input.payment.height,
            Self::Withdraw(tx) => previous_period(tx.height),
            Self::Older(input) => previous_period(input.payment.height),
        }
    }
}

pub(super) struct Graph<'a> {
    pub previous: &'a VecDeque<Arc<Frame>>,
    pub candidate: &'a Frame,
    pub scale: DecimalScale,
    // Empty for the public check. A wallet can reserve claims it still holds.
    pub held: &'a BTreeMap<OutputId, u64>,
    // Amounts at creation, including receipts the wallet later spent.
    pub receipts: &'a BTreeMap<OutputId, u64>,
}

pub(super) struct Budget {
    pub lower: [u64; MAX_INPUTS],
    pub additional: u64,
    pub prepaid: u64,
    pub available: u64,
    pub widened: bool,
    pub runs: Option<Box<[Span]>>,
}

#[derive(Default)]
struct Reach {
    slots: BTreeSet<u32>,
    rings: u64,
}

/// All still-available positions of an origin share this one total.
struct SourceTotal<'a> {
    positions: usize,
    bounds: Span,
    runs: Option<&'a [Span]>,
}

impl SourceTotal<'_> {
    fn possible(&self) -> &[Span] {
        self.runs
            .unwrap_or_else(|| std::slice::from_ref(&self.bounds))
    }

    fn single(&self, known: Option<u64>) -> SourceTotal<'_> {
        if let Some(value) = known {
            return SourceTotal::exact(value);
        }
        SourceTotal {
            positions: 1,
            bounds: Span {
                low: if self.positions == 1 {
                    self.bounds.low
                } else {
                    0
                },
                high: self.bounds.high,
            },
            runs: self.runs.filter(|_| self.positions == 1),
        }
    }

    fn exact(value: u64) -> Self {
        Self {
            positions: 1,
            bounds: Span {
                low: value,
                high: value,
            },
            runs: None,
        }
    }
}

impl Graph<'_> {
    fn frame(&self, height: u64) -> Option<&Frame> {
        if height == self.candidate.height {
            return Some(self.candidate);
        }
        super::frame_at(self.previous, height)
    }

    pub fn includes(&self, height: u64) -> bool {
        self.frame(height).is_some()
            || (height == crate::protocol::LOOP_START
                && previous_period(self.candidate.height) == height
                && self.frame(crate::protocol::MAX_HEIGHT).is_some())
    }

    fn payment(&self, source: Origin) -> Payment<'_> {
        self.frame(source.height)
            .expect("retained payment")
            .payment(source.ordinal())
    }

    pub fn choices(&self, input: Input) -> impl Iterator<Item = OutputId> + '_ {
        self.payment(input.payment)
            .row(usize::from(input.index))
            .iter()
            .copied()
            .filter(|id| !self.held.contains_key(id))
    }

    /// Give every other ring its largest possible contribution on each
    /// side of the boundary. Any shortfall must come from this one input.
    /// A discarded older history can supply up to the whole migration.
    fn minimum_contribution(&self, input: Input) -> (u64, u64) {
        let payment = input.payment;
        let tx = self.payment(payment);
        let boundary = previous_period(payment.height);
        let mut prior = tx.minimum_renewal_debit();
        let mut current = tx.fee().saturating_sub(prior);
        for index in 0..tx.count() as u8 {
            if prior == 0 && current == 0 {
                break;
            }
            if index == input.index {
                continue;
            }
            let mut old_max = 0;
            let mut new_max = 0;
            for id in self.choices(Input { payment, index }) {
                if previous_period(id.height) != boundary && !self.includes(boundary) {
                    old_max = tx.minimum_renewal_debit();
                    continue;
                }
                let Some((_, high)) = self.source(id) else {
                    continue;
                };
                if previous_period(id.height) != boundary {
                    old_max = old_max.max(self.scale.ratio().divide(high).0);
                } else {
                    new_max = new_max.max(high);
                }
            }
            prior = prior.saturating_sub(old_max);
            current = current.saturating_sub(new_max);
        }
        (prior, current)
    }

    /// The distinct-output matching and the amount checks must agree.
    /// A small decoy cannot substitute for a source needed to pay a fee.
    pub fn funding_choices(&self, input: Input) -> impl Iterator<Item = OutputId> + '_ {
        let boundary = previous_period(input.payment.height);
        let tx = self.payment(input.payment);
        let frame = self.frame(input.payment.height).expect("retained input");
        let group = &frame.groups[input.payment.ordinal()];
        let (mut prior, current) = self.minimum_contribution(input);
        let mut moved = tx.minimum_renewal_debit();
        if group.private_max > 0 {
            let id = OutputId {
                height: input.payment.height,
                index: group.end - 1,
            };
            moved = group.private_max;
            if let Some(&known) = self.receipts.get(&id) {
                prior = known.saturating_add(tx.fee());
                moved = prior;
            }
        }
        self.choices(input).filter(move |&id| {
            if previous_period(id.height) == boundary {
                return prior == 0
                    && (current == 0 || self.source(id).is_some_and(|(_, high)| high >= current));
            }
            if current > 0 {
                return false;
            }
            if !self.includes(boundary) {
                return true;
            }
            let Some((origin, _)) = self.source(id) else {
                return false;
            };
            let group = self.total(origin);
            let amounts = group.single(self.receipts.get(&id).copied());
            let ratio = self.scale.ratio();
            amounts
                .possible()
                .iter()
                .any(|span| ratio.divide(span.low).0 <= moved && ratio.divide(span.high).0 >= prior)
        })
    }

    fn source(&self, id: OutputId) -> Option<(Origin, u64)> {
        let frame = self.frame(id.height)?;
        if id.index < FIRST_PAYMENT_INDEX {
            let origin = Origin {
                height: id.height,
                index: id.index,
            };
            Some((origin, frame.miner(id.index)?))
        } else {
            let ordinal = frame.group(id.index)?;
            Some((
                Origin::payment(id.height, ordinal),
                frame.groups[ordinal].available,
            ))
        }
    }

    fn offers(&self, input: Input, older: bool) -> impl Iterator<Item = (Origin, u64)> + '_ {
        let boundary = previous_period(input.payment.height);
        self.choices(input)
            .filter(move |id| (previous_period(id.height) != boundary) == older)
            .filter_map(|id| self.source(id))
    }

    fn minimum(&self, id: OutputId) -> u64 {
        if let Some(&known) = self.receipts.get(&id) {
            return known;
        }
        let Some(frame) = self.frame(id.height) else {
            return 0;
        };
        if let Some(value) = frame.miner(id.index) {
            return value;
        }
        let Some(index) = frame.group(id.index) else {
            return 0;
        };
        let group = &frame.groups[index];
        if group.unreserved == 1 {
            group.prepaid
        } else {
            0
        }
    }

    fn remaining(&self, input: Input, older: bool) -> u64 {
        let maximum = self
            .offers(input, older)
            .map(|(_, limit)| limit)
            .max()
            .unwrap_or(0);
        if older {
            return maximum;
        }
        let boundary = previous_period(input.payment.height);
        let minimum = self
            .choices(input)
            .map(|id| {
                if previous_period(id.height) != boundary {
                    0
                } else {
                    self.minimum(id)
                }
            })
            .min()
            .unwrap_or(0);
        maximum - minimum
    }

    fn total(&self, origin: Origin) -> SourceTotal<'_> {
        let frame = self.frame(origin.height).expect("retained source");
        if let Some(value) = frame.miner(origin.index) {
            return SourceTotal::exact(value);
        }
        let group = &frame.groups[origin.ordinal()];
        SourceTotal {
            positions: usize::from(group.unreserved),
            bounds: Span {
                low: group.prepaid,
                high: group.available,
            },
            runs: group.runs.as_deref(),
        }
    }

    // The second product is indexed by distinct positions. If several
    // positions come from one payment they share its residual budget.
    fn distinct(&self, origin: Origin, sums: &Sums, required: Span) -> Result<(Vec<Span>, bool)> {
        let tx = self.payment(origin);
        let boundary = previous_period(origin.height);
        let mut sources = BTreeMap::<Origin, Reach>::new();
        let mut older_slots = BTreeSet::new();
        for index in 0..tx.count() as u8 {
            let input = Input {
                payment: origin,
                index,
            };
            for id in self.choices(input) {
                if previous_period(id.height) != boundary {
                    older_slots.insert(id);
                    if !self.includes(boundary) {
                        continue;
                    }
                }
                let (source, _) = self
                    .source(id)
                    .ok_or(Error("missing payment trail source"))?;
                let reach = sources.entry(source).or_default();
                reach.rings |= 1u64 << index;
                reach.slots.insert(id.index);
            }
        }

        let moved = tx.minimum_renewal_debit();
        let mut here = Counts::new(tx.count(), u64::MAX - moved);
        let mut prior = self
            .includes(boundary)
            .then(|| Counts::new(tx.count(), moved));
        for (source, reach) in sources {
            let selectable = reach.slots.len().min(reach.rings.count_ones() as usize);
            let total = self.total(source);
            let remaining = total.positions;
            let totals = total.possible();
            require(selectable <= remaining, "too many distinct payment outputs")?;
            if previous_period(source.height) != boundary {
                prior.as_mut().expect("older source included").include(
                    selectable,
                    remaining,
                    totals,
                    Some(self.scale.ratio()),
                );
            } else {
                here.include(selectable, remaining, totals, None);
            }
        }
        sums.distinct_bounds(moved, required, &here, prior.as_ref(), older_slots.len())
    }

    // Each input contributes one factor. Each choice supplies at most
    // one period. Return the compulsory current debit for that input.
    fn include_ring(&self, input: Input, moved: u64, sums: &mut Sums) -> Result<u64> {
        let boundary = previous_period(input.payment.height);
        let mut here = Vec::new();
        let mut prior = Vec::new();
        let mut least = u64::MAX;
        let ages = self
            .frame(input.payment.height)
            .expect("retained input")
            .ages;
        for id in self.choices(input) {
            require(
                id.eligible_with(input.payment.height, ages),
                "ineligible payment trail source",
            )?;
            if previous_period(id.height) != boundary && !self.includes(boundary) {
                prior.push(Term::older(0, moved));
                continue;
            }
            let (origin, _) = self
                .source(id)
                .ok_or(Error("missing payment trail source"))?;
            let group = self.total(origin);
            let one = group.single(self.receipts.get(&id).copied());
            for &Span { low, high } in one.possible() {
                if previous_period(id.height) == boundary {
                    here.push(Term::current(low, high));
                    least = least.min(low);
                } else {
                    let ratio = self.scale.ratio();
                    prior.push(Term::older(ratio.divide(low).0, ratio.divide(high).0));
                }
            }
        }
        if prior.is_empty() {
            require(!here.is_empty(), "input lacks an available source")?;
        } else {
            least = 0;
        }
        sums.include(here, prior, moved);
        Ok(least)
    }

    fn private_budget(
        &self,
        origin: Origin,
        claims: &super::Claims,
        maximum: u64,
    ) -> Result<Budget> {
        let tx = self.payment(origin);
        let frame = self.frame(origin.height).expect("retained solo");
        let boundary = previous_period(origin.height);
        require(
            tx.count() == 1
                && tx.row(0).iter().all(|id| {
                    id.eligible_with(origin.height, frame.ages)
                        && previous_period(id.height) != boundary
                        && (!self.includes(boundary) || self.source(*id).is_some())
                }),
            "invalid private renewal source",
        )?;
        let high = maximum
            .checked_sub(tx.fee())
            .ok_or(Error("insufficient private funding"))?;
        let (low, high) = if claims.complete {
            require(
                (1..=high).contains(&claims.known),
                "receipt exceeds private reservation",
            )?;
            (claims.known, claims.known)
        } else {
            (1, high)
        };
        Ok(Budget {
            lower: [0; MAX_INPUTS],
            additional: 0,
            prepaid: low - claims.reserved,
            available: high - claims.reserved,
            widened: low != high,
            runs: None,
        })
    }

    pub fn budget(&self, origin: Origin, claims: &super::Claims) -> Result<Budget> {
        let maximum = self.candidate.groups[origin.ordinal()].private_max;
        if maximum > 0 {
            return self.private_budget(origin, claims, maximum);
        }
        let tx = self.payment(origin);
        let moved = tx.minimum_renewal_debit();
        let mut lower = [0; MAX_INPUTS];
        let mut sums = Sums::default();
        for (index, minimum) in lower.iter_mut().enumerate().take(tx.count()) {
            let input = Input {
                payment: origin,
                index: index as u8,
            };
            *minimum = self.include_ring(input, moved, &mut sums)?;
        }
        let visible = tx
            .fee()
            .checked_add(claims.known)
            .ok_or(Error("payment demand overflow"))?;
        let low = visible.saturating_sub(moved);
        let high = if claims.complete {
            visible
                .checked_sub(moved)
                .ok_or(Error("migration exceeds visible payment"))?
        } else {
            u64::MAX - moved
        };
        let required = Span { low, high };
        let (mut current, widened) = if tx.count() == 1 {
            (sums.bounds(moved, required)?, false)
        } else {
            self.distinct(origin, &sums, required)?
        };
        let first = current[0].low;
        let last = current.last().expect("nonempty funding support").high;
        // Already spent receipts constrain the original payment but
        // their value remains available to fund later transactions.
        let demand = tx.fee() + claims.reserved;
        for span in &mut current {
            span.low = moved + span.low - demand;
            span.high = moved + span.high - demand;
        }
        let fixed = lower
            .iter()
            .try_fold(0u64, |sum, &n| sum.checked_add(n))
            .ok_or(Error("minimum input overflow"))?;
        Ok(Budget {
            lower,
            additional: first
                .checked_sub(fixed)
                .ok_or(Error("inconsistent minimum debit"))?,
            prepaid: moved + first - demand,
            available: moved + last - demand,
            widened: widened || sums.widened(),
            runs: (current.len() > 1).then(|| current.into_boxed_slice()),
        })
    }
}

impl Network for Graph<'_> {
    type Key = Vertex;

    fn cash(&self, at: Vertex) -> u64 {
        match at {
            Vertex::Available(origin) => {
                let frame = self.frame(origin.height).expect("retained source");
                frame.miner(origin.index).unwrap_or_else(|| {
                    let group = &frame.groups[origin.ordinal()];
                    if group.private_max > 0 {
                        group.available
                    } else {
                        group.prepaid
                    }
                })
            }
            _ => 0,
        }
    }

    fn routes(&self, at: Vertex, mut visit: impl FnMut(Vertex, u64)) {
        match at {
            Vertex::Available(origin) => {
                if origin.index >= FIRST_PAYMENT_INDEX {
                    let frame = self.frame(origin.height).expect("indexed origin");
                    let group = &frame.groups[origin.ordinal()];
                    if group.private_max == 0 {
                        visit(Vertex::Pay(origin), group.available - group.prepaid);
                    }
                }
            }
            Vertex::Pay(payment) | Vertex::Withdraw(payment) => {
                let older = matches!(at, Vertex::Withdraw(_));
                for index in 0..self.payment(payment).count() as u8 {
                    let input = Input { payment, index };
                    let route = if older {
                        Vertex::Older(input)
                    } else {
                        Vertex::Current(input)
                    };
                    visit(route, self.remaining(input, older));
                }
            }
            Vertex::Current(input) | Vertex::Older(input) => {
                // IDs in a ring are ordered. Several outputs can belong
                // to the same payment and must share one edge.
                let mut last = None;
                for (origin, amount) in self.offers(input, matches!(at, Vertex::Older(_))) {
                    if last != Some(origin) {
                        visit(Vertex::Available(origin), amount);
                        last = Some(origin);
                    }
                }
            }
        }
    }
}

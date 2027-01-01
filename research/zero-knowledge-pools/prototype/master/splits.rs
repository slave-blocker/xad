//! Retain a public joint ceiling for both outputs of a payment.
//! No choice of a real ring member or nominal split is enumerated.
use super::*;
use crate::{
    output::RingRecord,
    protocol::{FIRST_PAYMENT_INDEX, OutputId},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
struct Source {
    first: OutputId,
    count: u64,
    ceiling: u64,
    record: RingRecord,
}

#[derive(Default)]
pub(super) struct Catalog(BTreeMap<OutputId, Source>);

impl Catalog {
    /// Build while validating the earlier payment bodies, before pruning.
    /// Use the same slot order as the enclosing retained output index.
    /// Parents must have valid nominal ceilings. CAPACITY is always a
    /// conservative fallback if a tighter one cannot be established.
    pub fn from_master(view: &impl View, bodies: &[Transaction]) -> Result<Self> {
        let mut result = Self::default();
        let mut effects = Effects::default();
        let mut slot = FIRST_PAYMENT_INDEX;
        for tx in bodies {
            effects.include(tx, view, || Ok(()))?;
            let first = OutputId {
                height: view.next_height(),
                index: slot,
            };
            let count = tx.outputs().len() as u64;
            let ceiling = if tx.is_renewal() {
                tx.private_reserve(view)?
            } else {
                let mut total = 0u64;
                for ring in tx.rings() {
                    let mut largest = 0;
                    for &id in ring {
                        let amount = view.renewal_limit(id).unwrap_or(CAPACITY);
                        require(amount <= CAPACITY, "invalid nominal ceiling")?;
                        largest = largest.max(amount);
                    }
                    total = CAPACITY.min(total + largest);
                }
                total
            };
            require(ceiling >= tx.fee() + count, "impossible payment split")?;
            for output in tx.outputs() {
                let id = OutputId {
                    height: first.height,
                    index: slot,
                };
                let group = Source {
                    first,
                    count,
                    ceiling: ceiling - tx.fee(),
                    record: output.record(),
                };
                require(
                    result.0.insert(id, group).is_none(),
                    "duplicate payment slot",
                )?;
                slot = slot.checked_add(1).ok_or(Error("payment slot overflow"))?;
            }
        }
        Ok(result)
    }

    /// Union of all candidate slots. For a pair of positive amounts with
    /// sum <= S, one selected slot is at most price(S-1), two together at
    /// most price(S). The two marginal bounds majorize all choices.
    pub fn upper(&self, view: &impl View, txs: &[Transaction]) -> Result<u64> {
        let mut groups = BTreeMap::<OutputId, (u64, u64, usize)>::new();
        let mut seen = BTreeSet::new();
        let mut n = 0;
        for tx in txs.iter().filter(|tx| tx.is_renewal()) {
            n += 1;
            for &id in tx.possible_sources(0) {
                if !seen.insert(id) {
                    continue;
                }
                let (first, count, ceiling) = if let Some(source) = self.0.get(&id) {
                    require(
                        view.record(id) == Some(source.record),
                        "stale source catalog",
                    )?;
                    (source.first, source.count, source.ceiling)
                } else {
                    let nominal = view.renewal_limit(id).ok_or(Error("unknown source"))?;
                    require(nominal <= CAPACITY, "invalid nominal ceiling")?;
                    (id, 1, nominal)
                };
                let row = groups.entry(first).or_insert((count, ceiling, 0));
                require(
                    (row.0, row.1) == (count, ceiling),
                    "inconsistent source catalog",
                )?;
                row.2 += 1;
            }
        }
        require(seen.len() >= n, "more solos than distinct candidate slots")?;
        let ratio = view.next_scale().ratio();
        let mut increments = Vec::with_capacity(seen.len());
        for (_, (count, total, eligible)) in groups {
            require(
                eligible as u64 <= count && (1..=2).contains(&count),
                "invalid split",
            )?;
            let one = ratio.divide(total - (count - 1)).0;
            increments.push(one);
            if eligible == 2 {
                let both = ratio.divide(total).0.min(2 * one);
                increments.push(both - one);
            }
        }
        increments.sort_unstable_by(|a, b| b.cmp(a));
        Ok(increments
            .into_iter()
            .take(n)
            .fold(0, |sum, x| CAPACITY.min(sum + x)))
    }
}

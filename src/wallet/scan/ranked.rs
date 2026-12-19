//! A payment can need a large input even when no particular ring has to
//! provide it. Match the largest, second largest, ... required amounts
//! separately from the per-ring check, using a fresh graph for each scan.
use super::matching::Funding;
use crate::protocol::OutputId;
use crate::transaction::{MAX_INPUTS, Transaction};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::rc::Rc;

// A bit identifies one input ring of this transaction.
const _: () = assert!(MAX_INPUTS <= u16::BITS as usize);

#[derive(Default)]
struct Candidate {
    ceiling: u64,
    rings: u16,
}

/// One payment, considering only sources on one side of its expiry boundary.
#[derive(Default)]
pub(super) struct Sources {
    rings: usize,
    candidates: BTreeMap<OutputId, Candidate>,
}

fn current_rings(tx: &Transaction) -> impl Iterator<Item = impl Iterator<Item = OutputId> + '_> {
    let boundary = tx.expiry_boundary();
    tx.rings().zip(tx.actions()).map(move |(ring, action)| {
        ring.iter()
            .copied()
            .filter(move |id| id.height > boundary)
            .filter(move |&id| action.lock().is_none_or(|lock| id == lock))
    })
}

impl Sources {
    pub(super) fn add_ring(&mut self, members: impl Iterator<Item = (OutputId, u64)>) {
        for (id, amount) in members {
            if amount > 0 {
                let source = self.candidates.entry(id).or_default();
                source.ceiling = source.ceiling.max(amount);
                source.rings |= 1 << self.rings;
            }
        }
        self.rings += 1;
    }

    pub(super) fn current(tx: &Transaction, ceiling: impl Fn(OutputId) -> u64) -> Self {
        let mut sources = Self::default();
        for ring in current_rings(tx) {
            sources.add_ring(ring.map(|id| (id, ceiling(id))));
        }
        sources
    }

    // Public queries visit every available transaction. A single slot
    // needs just a maximum, even if several rings could supply it.
    pub(super) fn current_maximum(
        tx: &Transaction,
        slots: usize,
        ceiling: impl Fn(OutputId) -> u64,
    ) -> u128 {
        match slots {
            0 => 0,
            1 => current_rings(tx)
                .flatten()
                .map(ceiling)
                .max()
                .unwrap_or(0)
                .into(),
            _ => Self::current(tx, ceiling).maximum(slots),
        }
    }

    fn sorted(self) -> Vec<(OutputId, Candidate)> {
        let mut sources: Vec<_> = self.candidates.into_iter().collect();
        sources.sort_unstable_by_key(|(_, source)| Reverse(source.ceiling));
        sources
    }

    fn maximum(self, slots: usize) -> u128 {
        rank_caps(&self.sorted(), slots)
            .into_iter()
            .map(u128::from)
            .sum()
    }

    pub(super) fn require(self, total: u128, slots: usize, funding: &mut Funding) -> bool {
        if total == 0 {
            return true;
        }
        let sources = self.sorted();
        let caps = rank_caps(&sources, slots);
        let Some(minimums) = rank_minimums(&caps, total) else {
            return false;
        };
        // Keep every candidate for the cross-payment check. The local
        // assignment is just one way to attain these upper bounds.
        let ids: Rc<[_]> = sources.iter().map(|(id, _)| *id).collect();
        for minimum in minimums {
            let count = sources.partition_point(|(_, source)| source.ceiling >= minimum);
            if !funding.include_prefix(ids.clone(), count) {
                return false;
            }
        }
        true
    }
}

// After each ceiling threshold the matching has maximum cardinality
// among sources at or above it. This bounds all ranks simultaneously.
fn rank_caps(sorted: &[(OutputId, Candidate)], slots: usize) -> Vec<u64> {
    let mut assigned = [0; MAX_INPUTS];
    let mut caps = Vec::new();
    for (_, source) in sorted {
        if caps.len() == slots {
            break;
        }
        if place(source.rings, &mut assigned, &mut 0) {
            caps.push(source.ceiling);
        }
    }
    caps
}

// Each occupied ring stores the mask of its source's alternatives.
// A search visits at most 16 rings and modifies only a successful path.
fn place(rings: u16, assigned: &mut [u16; MAX_INPUTS], visited: &mut u16) -> bool {
    while rings & !*visited != 0 {
        let index = (rings & !*visited).trailing_zeros() as usize;
        *visited |= 1 << index;
        let prior = assigned[index];
        if prior == 0 || place(prior, assigned, visited) {
            assigned[index] = rings;
            return true;
        }
    }
    false
}

// Give all larger inputs their full ceilings. If the k-th amount is x,
// every remaining input can contribute at most min(its ceiling, x).
// Return the smallest possible x for each rank in this relaxation.
fn rank_minimums(caps: &[u64], mut needed: u128) -> Option<Vec<u64>> {
    if needed > caps.iter().map(|&cap| u128::from(cap)).sum::<u128>() {
        return None;
    }
    let mut minimums = Vec::new();
    for (rank, &cap) in caps.iter().enumerate() {
        if needed == 0 {
            break;
        }
        let mut left = needed;
        for (index, &limit) in caps[rank..].iter().enumerate().rev() {
            let average = left.div_ceil(index as u128 + 1);
            if average <= u128::from(limit) {
                minimums.push(average as u64);
                break;
            }
            // This small input cannot cover the average. Grant its full
            // amount and split the rest among the larger inputs.
            left -= u128::from(limit);
        }
        needed = needed.saturating_sub(u128::from(cap));
    }
    Some(minimums)
}

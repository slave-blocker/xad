//! Confirmations of a payment in the exact past of a ticket. Each strand
//! is a chain, so a master's ancestors on any strand form a prefix. A
//! particular payment's descendants within that prefix form a suffix.
//! Intersect the two once per strand, regardless of overlapping paths.
#[cfg(test)]
pub(crate) mod tests;

use super::{History, Node};
use crate::block::SignedMaster;
use crate::protocol::{HISTORY_LIMIT, SPEND_AGE, STRANDS, Strand, previous_period};
use crate::ticket::Tips;
use crate::{Error, Result, require};
use std::sync::Arc;

type Ranks = [u32; STRANDS];
const _: () = assert!(HISTORY_LIMIT < u32::MAX as u64);

pub(super) const TOO_FEW_CONFIRMATIONS: Error = Error("insufficient payment confirmations");

// Ranks are relative to the retained parent. Rebuild them after each cut.
#[derive(Clone, Default)]
pub(super) struct ConfirmationIndex([Arc<Vec<Ranks>>; STRANDS]);

impl ConfirmationIndex {
    // Merging ancestry takes a maximum per strand, so shared paths count once.
    fn ancestors(&self, history: &History, tips: &Tips) -> Option<Ranks> {
        let mut reached = [0; STRANDS];
        for s in Strand::all() {
            let chain = history.ledger(s);
            let Some(h) = chain.position(&tips[s.index()]) else {
                // Genesis and discarded references give no confirmations.
                continue;
            };
            let rank = chain.rank(h)? as usize;
            let prefix = self.0[s.index()].get(rank.checked_sub(1)?)?;
            for (known, incoming) in reached.iter_mut().zip(*prefix) {
                *known = (*known).max(incoming);
            }
        }
        Some(reached)
    }

    pub(super) fn next(&self, history: &History, master: &SignedMaster) -> Option<Ranks> {
        let tips = Strand::all().map(|s| master.ticket_tip(s));
        let mut reached = self.ancestors(history, &tips)?;
        let strand = master.strand().index();
        if reached[strand] as usize != self.0[strand].len() {
            return None;
        }
        reached[strand] += 1;
        Some(reached)
    }

    pub(super) fn push(&mut self, strand: Strand, prefix: Ranks) {
        Arc::make_mut(&mut self.0[strand.index()]).push(prefix);
    }

    pub(super) fn truncate(&mut self, strand: Strand, kept: usize) {
        let rows = &mut self.0[strand.index()];
        if rows.len() != kept {
            Arc::make_mut(rows).truncate(kept);
        }
    }

    pub(super) fn build(history: &History) -> Result<Self> {
        let mut index = Self::default();
        let mut pending = Strand::all().map(|s| history.ledger(s).masters().peekable());
        while pending.iter_mut().any(|iter| iter.peek().is_some()) {
            let mut advanced = false;
            for s in Strand::all() {
                let iter = &mut pending[s.index()];
                let Some(&master) = iter.peek() else { continue };
                if let Some(prefix) = index.next(history, master) {
                    index.push(s, prefix);
                    iter.next();
                    advanced = true;
                }
            }
            require(advanced, "cyclic or unresolved ticket dependencies")?;
        }
        Ok(index)
    }

    fn counts(&self, reached: Ranks, source: Strand, rank: u32) -> [u64; STRANDS] {
        std::array::from_fn(|i| {
            let past = &self.0[i][..reached[i] as usize];
            let first = past.partition_point(|p| p[source.index()] < rank);
            (past.len() - first) as u64
        })
    }
}

/// Retained confirmations at the current tips, including the funding master.
pub struct SideConfirmations {
    pub local: u64,
    /// The local strand's entry is zero to keep the side total separate.
    pub by_strand: [u64; STRANDS],
    pub locked_by_discarded_ticket: bool,
}

impl SideConfirmations {
    pub fn total(&self) -> u64 {
        self.local + self.by_strand.iter().sum::<u64>()
    }
}

impl Node {
    pub fn side_confirmations(&self, strand: Strand, height: u64) -> Result<SideConfirmations> {
        let rank = self
            .ledger(strand)
            .rank(height)
            .filter(|&r| r > 0)
            .ok_or(Error("master outside retained history"))?;
        let index = &self.history.index;
        let tips = index.0.each_ref().map(|rows| rows.len() as u32);
        let mut by_strand = index.counts(tips, strand, rank as u32);
        let locked_by_discarded_ticket = Strand::all().into_iter().any(|s| {
            let i = s.index();
            let before = u64::from(tips[i]) - by_strand[i];
            self.history.locked_rank(s) > before
        });
        let local = std::mem::take(&mut by_strand[strand.index()]);
        Ok(SideConfirmations {
            local,
            by_strand,
            locked_by_discarded_ticket,
        })
    }
}

impl History {
    pub(super) fn ticket_age(&self, strand: Strand, at: u64, tips: Tips) -> u64 {
        let local = self.ledger(strand);
        let age = local.inherited_age(at);
        let limit = age.min(at - previous_period(at));
        if limit <= 1 {
            return age;
        }
        let Some(reached) = self.index.ancestors(self, &tips) else {
            return age;
        };
        if local.rank(at - 1) != Some(u64::from(reached[strand.index()])) {
            return age;
        }
        // Every confirmation of a younger payment also confirms its
        // predecessors. The first qualifying height releases them all.
        for distance in 1..limit {
            let h = at - distance;
            let Some(master) = local.master(h) else { break };
            if master.payment_count() == 0 {
                continue;
            }
            let rank = local.rank(h).expect("retained master") as u32;
            let counts = self.index.counts(reached, strand, rank);
            if counts.iter().sum::<u64>() >= SPEND_AGE {
                return distance;
            }
        }
        age
    }

    pub(crate) fn check_payment_age(&self, master: &SignedMaster) -> Result<()> {
        let s = master.strand();
        let chain = self.ledger(s);
        let at = master.height();
        let age = master.payment_age();
        let inherited = chain.inherited_age(at);
        if age == inherited {
            return Ok(());
        }
        require(
            age < inherited
                && at - previous_period(at) > age
                && chain
                    .master(at - age)
                    .is_some_and(|m| m.payment_count() > 0),
            "invalid payment release",
        )?;
        let tips = Strand::all().map(|side| master.ticket_tip(side));
        require(age >= self.ticket_age(s, at, tips), TOO_FEW_CONFIRMATIONS.0)
    }

    pub(super) fn refresh_ages(&mut self) {
        let tips = self.tips();
        for s in Strand::all() {
            let chain = self.ledger(s);
            let age = self.ticket_age(s, chain.next_height(), tips);
            if chain.next_payment_age() != age {
                self.ledger_mut(s).set_payment_age(age);
            }
        }
    }
}

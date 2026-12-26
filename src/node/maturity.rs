//! Confirmations of a payment in the exact past of a ticket. Each strand
//! is a chain, so a master's ancestors on any strand form a prefix. A
//! particular payment's descendants within that prefix form a suffix.
//! Intersect the two once per strand, regardless of overlapping paths.
#[cfg(test)]
pub(crate) mod tests;

use super::{History, Node};
use crate::block::SignedMaster;
use crate::protocol::{
    BOOTSTRAP_HEIGHTS, HISTORY_LIMIT, REWARD_AGE, SPEND_AGE, STRANDS, SpendAges, Strand,
    previous_period,
};
use crate::ticket::Tips;
use crate::{Error, Result, require};
use std::sync::Arc;

type Ranks = [u32; STRANDS];
const _: () = assert!(HISTORY_LIMIT < u32::MAX as u64);

pub(super) const TOO_FEW_CONFIRMATIONS: Error = Error("insufficient output confirmations");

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
    /// A checkpoint must describe one possible past view. Looking up
    /// eight independent IDs alone would allow omitting a side dependency.
    #[cfg(feature = "zerosync")]
    pub(crate) fn matches_checkpoint(&self, heights: &[u64; STRANDS], tips: &Tips) -> bool {
        self.closed_view(heights, tips, false)
            && Strand::all().into_iter().all(|s| {
                self.ledger(s)
                    .rank(heights[s.index()])
                    .is_some_and(|rank| rank >= self.locked_rank(s))
            })
    }

    #[cfg(feature = "zerosync")]
    pub(crate) fn closed_view(&self, heights: &[u64; STRANDS], tips: &Tips, replay: bool) -> bool {
        let Some(reached) = self.index.ancestors(self, tips) else {
            return false;
        };
        Strand::all().into_iter().all(|s| {
            let i = s.index();
            let chain = self.ledger(s);
            let rank = u64::from(reached[i]);
            // Retained rank, not numerical label order, survives a wrap.
            chain.checkpoint_block_id(heights[i], replay) == Some(tips[i])
                && chain.rank(heights[i]) == Some(rank)
        })
    }

    pub(super) fn ticket_ages(&self, strand: Strand, at: u64, tips: Tips) -> SpendAges {
        let local = self.ledger(strand);
        let mut ages = local.inherited_ages(at);
        let offset = at - previous_period(at);
        if at <= BOOTSTRAP_HEIGHTS || offset == 1 {
            return ages;
        }
        let Some(reached) = self.index.ancestors(self, &tips) else {
            return ages;
        };
        let parent = u64::from(reached[strand.index()]);
        if parent < offset - 1 || local.rank(at - 1) != Some(parent) {
            return ages;
        }
        let confirmations = |distance: u64| {
            let rank = (parent + 1 - distance) as u32;
            self.index.counts(reached, strand, rank).iter().sum::<u64>()
        };
        // Any descendant confirming a younger master also confirms every
        // earlier master. Search for the newest qualifying coinbase.
        let limit = ages.reward.min(offset);
        let (mut low, mut high) = (1, limit);
        while low < high {
            let middle = low.midpoint(high);
            if confirmations(middle) >= REWARD_AGE {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        if low < limit {
            ages.reward = low;
        }
        // Payment heights can be sparse. Inspect at most nine of them.
        for distance in 1..ages.payment.min(offset) {
            if local
                .master(at - distance)
                .is_some_and(|m| m.payment_count() > 0)
                && confirmations(distance) >= SPEND_AGE
            {
                ages.payment = distance;
                break;
            }
        }
        ages
    }

    pub(crate) fn check_spend_ages(&self, master: &SignedMaster) -> Result<()> {
        let s = master.strand();
        let chain = self.ledger(s);
        let at = master.height();
        let ages = master.spend_ages();
        let inherited = chain.inherited_ages(at);
        if ages == inherited {
            return Ok(());
        }
        let offset = at - previous_period(at);
        require(
            !ages.stricter_than(inherited)
                && (ages.reward == inherited.reward || ages.reward < offset)
                && (ages.payment == inherited.payment
                    || (ages.payment < offset
                        && chain
                            .master(at - ages.payment)
                            .is_some_and(|m| m.payment_count() > 0))),
            "invalid output release",
        )?;
        let tips = Strand::all().map(|side| master.ticket_tip(side));
        require(
            !self.ticket_ages(s, at, tips).stricter_than(ages),
            TOO_FEW_CONFIRMATIONS.0,
        )
    }

    pub(super) fn refresh_ages(&mut self) {
        let tips = self.tips();
        for s in Strand::all() {
            let chain = self.ledger(s);
            let ages = self.ticket_ages(s, chain.next_height(), tips);
            if chain.next_spend_ages() != ages {
                self.ledger_mut(s).set_spend_ages(ages);
            }
        }
    }
}

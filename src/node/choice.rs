//! Pick the most work that can coexist across two peers' eight histories.
//! Only a strand with two competing suffixes needs a binary choice.
use super::{Fork, History, Node, history::Heights};
use crate::block::SignedMaster;
use crate::ledger::Ledger;
use crate::protocol::{STRANDS, Strand, first_retained, last_cutoff};
use crate::{Error, Result, require};

fn ancestor(ours: &Ledger, theirs: &Ledger) -> Result<u64> {
    let mut height = ours.height().min(theirs.height());
    while height != 0 {
        let remote = theirs.block_id(height);
        let local = ours.block_id(height);
        if let (Some(a), Some(b)) = (local, remote) {
            if a == b {
                return Ok(height);
            }
        } else {
            // A retained child can still point at an independently known
            // boundary even though the peer no longer serves its parent.
            let anchor = |chain: &Ledger| {
                chain
                    .block_id(height)
                    .or_else(|| chain.master(height + 1).map(SignedMaster::parent))
            };
            require(
                anchor(ours).is_some() && anchor(ours) == anchor(theirs),
                "no common retained anchor",
            )?;
            return Ok(height);
        }
        height -= 1;
    }
    require(
        theirs.replay_anchor() == Ledger::genesis(theirs.strand())
            && ours.replay_anchor() == Ledger::genesis(ours.strand()),
        "independent boundary pin required",
    )?;
    Ok(0)
}

// All blocks in a run require the same set of competing strands from
// this peer. Requirements only accumulate along a strand via its parent,
// so there are at most nine runs per suffix, regardless of chain length.
#[derive(Clone, Copy)]
struct Run {
    end: u64,
    required: u8,
    work: u128,
}

type Runs = [Vec<Run>; STRANDS];

fn runs(node: &History, common: Heights, conflicts: u8) -> Result<Runs> {
    let mut result: Runs = std::array::from_fn(|i| {
        vec![Run {
            end: common[i],
            required: 0,
            work: 0,
        }]
    });
    let mut seen = common;
    let tips = node.heights();
    while seen != tips {
        let start = seen;
        'strand: for s in Strand::all() {
            let i = s.index();
            if seen[i] == tips[i] {
                continue;
            }
            let height = seen[i] + 1;
            let chain = node.ledger(s);
            let master = chain
                .master(height)
                .ok_or(Error("missing branch history"))?;
            let prior = *result[i].last().expect("common ancestor");
            let mut required = prior.required | (conflicts & (1 << i));
            for (target, id) in master.side_links() {
                let Some(h) = node.ledger(target).position(&id) else {
                    // Genesis and authenticated discarded history precede the fork.
                    continue;
                };
                let j = target.index();
                if h > seen[j] {
                    continue 'strand;
                }
                let dependency = result[j].iter().find(|r| h <= r.end).expect("seen master");
                required |= dependency.required;
            }
            let difficulty = chain
                .block_work(height)
                .ok_or(Error("missing block work"))?;
            let run = Run {
                end: height,
                required,
                work: prior
                    .work
                    .checked_add(u128::from(difficulty))
                    .ok_or(Error("work overflow"))?,
            };
            if required == prior.required && prior.end > common[i] {
                *result[i].last_mut().expect("previous run") = run;
            } else {
                result[i].push(run);
            }
            seen[i] = height;
        }
        require(seen != start, "unresolved ticket side references")?;
    }
    Ok(result)
}

fn prefix(runs: &[Run], excluded: u8) -> Run {
    *runs
        .iter()
        .rev()
        .find(|r| r.required & excluded == 0)
        .expect("common ancestor")
}

/// Retained masters on other strands depending directly or transitively
/// on the requested master, with shared dependencies counted once.
pub struct SideConfirmations {
    pub by_strand: [u64; STRANDS],
    pub locked_by_discarded_ticket: bool,
}

impl Node {
    pub fn side_confirmations(&self, strand: Strand, height: u64) -> Result<SideConfirmations> {
        require(
            self.ledger(strand).master(height).is_some(),
            "master outside retained history",
        )?;
        // Mark only the selected suffix. The same propagation used for
        // comparing forks marks every other master that would have to go.
        let mut start = self.history.heights().map(|h| first_retained(h) - 1);
        start[strand.index()] = height - 1;
        let marked = runs(&self.history, start, 1 << strand.index())?;
        let mut result = SideConfirmations {
            by_strand: [0; STRANDS],
            locked_by_discarded_ticket: false,
        };
        for s in Strand::all() {
            let end = prefix(&marked[s.index()], u8::MAX).end;
            result.locked_by_discarded_ticket |= self.history.locked_above(s, end);
            if s != strand {
                result.by_strand[s.index()] = self.ledger(s).height() - end;
            }
        }
        Ok(result)
    }
}

pub(crate) fn best(local: &History, remote: &History) -> Result<Option<Fork>> {
    let mut common = [0; STRANDS];
    let mut conflicts = 0u8;
    for s in Strand::all() {
        let ours = local.ledger(s);
        let theirs = remote.ledger(s);
        let height = ancestor(ours, theirs)?;
        common[s.index()] = height;
        if height < ours.height().min(theirs.height()) {
            conflicts |= 1 << s.index();
        }
    }
    let ours = runs(local, common, conflicts)?;
    let theirs = runs(remote, common, conflicts)?;
    // Shared work cancels. Count each master once, even if it has many
    // incoming links. Recompute the winning work from validated blocks
    // before installing anything.
    let mut most = 0u128;
    for strand in &ours {
        most = most
            .checked_add(prefix(strand, 0).work)
            .ok_or(Error("work overflow"))?;
    }
    let mut best = None;
    'choice: for take_remote in 0..=conflicts {
        if take_remote & !conflicts != 0 {
            continue;
        }
        let mut fork = Fork {
            ancestors: common,
            heights: common,
        };
        let mut work = 0u128;
        for s in Strand::all() {
            let i = s.index();
            let kept = prefix(&ours[i], take_remote);
            let incoming = prefix(&theirs[i], !take_remote);
            fork.ancestors[i] = kept.end;
            fork.heights[i] = kept.end.max(incoming.end);
            if fork.heights[i] < last_cutoff(local.ledger(s).height())
                || local.locked_above(s, kept.end)
            {
                continue 'choice;
            }
            work = work
                .checked_add(kept.work)
                .and_then(|w| w.checked_add(incoming.work))
                .ok_or(Error("multichain work overflow"))?;
        }
        if work > most {
            most = work;
            best = Some(fork);
        }
    }
    Ok(best)
}

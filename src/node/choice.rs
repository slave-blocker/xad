//! Pick the most work that can coexist across two peers' eight histories.
//! Only a strand with two competing suffixes needs a binary choice.
use super::{Fork, History, Node, history::Heights};
use crate::ledger::Ledger;
use crate::protocol::{STRANDS, Strand, next_height};
use crate::{Error, Result, require};

fn ancestor(ours: &Ledger, theirs: &Ledger) -> Result<u64> {
    let a = ours.floor();
    let b = theirs.floor();
    for master in ours.masters().rev() {
        let h = master.height();
        if let Some(remote) = theirs.block_id(h) {
            if Some(remote) == ours.block_id(h) {
                return Ok(h);
            }
        } else if h == b && ours.block_id(h) == Some(theirs.replay_anchor()) {
            return Ok(h);
        }
    }
    let anchor = ours.replay_anchor();
    require(
        (a != 0 && theirs.block_id(a) == Some(anchor))
            || (a == b && anchor == theirs.replay_anchor()),
        "independent boundary pin required",
    )?;
    Ok(a)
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
            let height = next_height(seen[i]);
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
                let target = node.ledger(target);
                if target.rank(h) > target.rank(seen[j]) {
                    continue 'strand;
                }
                let dependency = result[j]
                    .iter()
                    .find(|r| target.rank(h) <= target.rank(r.end))
                    .expect("seen master");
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
            if required == prior.required && prior.end != common[i] {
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
        let mut start = Strand::all().map(|s| self.ledger(s).floor());
        let parent = self
            .ledger(strand)
            .master(height)
            .expect("retained master")
            .parent();
        start[strand.index()] = self
            .ledger(strand)
            .position(&parent)
            .unwrap_or(start[strand.index()]);
        let marked = runs(&self.history, start, 1 << strand.index())?;
        let mut result = SideConfirmations {
            by_strand: [0; STRANDS],
            locked_by_discarded_ticket: false,
        };
        for s in Strand::all() {
            let end = prefix(&marked[s.index()], u8::MAX).end;
            result.locked_by_discarded_ticket |= self.history.locked_above(s, end);
            if s != strand {
                result.by_strand[s.index()] =
                    crate::protocol::distance(end, self.ledger(s).height())
                        .ok_or(Error("invalid suffix"))?;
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
        if height != ours.height() && height != theirs.height() {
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
            fork.heights[i] = if incoming.end != common[i] {
                incoming.end
            } else {
                kept.end
            };
            if !local.ledger(s).can_finish(kept.end, fork.heights[i])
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Hash,
        network::Network,
        ticket::{VerifyWork, test_solution},
        wallet::Wallet,
    };

    struct Work;
    impl VerifyWork for Work {
        fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
            [0; 32]
        }
    }

    #[test]
    fn fork_choice_checks_the_shared_prefix_and_replaces_only_heavier_suffixes() -> Result<()> {
        let wallet = Wallet::new();
        let extend = |node: &mut Node, time| {
            let b = node.assemble(test_solution(node.tips()), time, &wallet)?;
            node.accept_with(b, &mut Work, time)
        };
        let mut a = Node::new();
        extend(&mut a, 120)?;
        let mut b = Node::with_history(a.history.clone());
        extend(&mut a, 240)?;
        extend(&mut b, 240)?;
        let mut network = Network::default();
        network.add(0, a)?;
        network.add(1, b)?;
        network.connect(0, 1)?;
        assert!(!network.sync_all_with(0, 1, &mut Work, 240)?);
        assert_ne!(network.node(0)?.tips(), network.node(1)?.tips());
        extend(network.node_mut(1)?, 360)?;
        assert!(network.sync_all_with(0, 1, &mut Work, 360)?);
        assert_eq!(network.node(0)?.tips(), network.node(1)?.tips());
        assert_eq!(network.node(0)?.retained_work()?, 3);
        Ok(())
    }

    #[test]
    fn permanent_genesis_does_not_replace_a_missing_boundary_pin() -> Result<()> {
        let strand = Strand::new(0)?;
        let genesis = Ledger::new(strand);
        let suffix =
            Ledger::test_parent_at_cut(strand, crate::protocol::MAX_HEIGHT, 0, Default::default())?;
        let missing = Err(Error("independent boundary pin required"));
        assert_eq!(ancestor(&genesis, &suffix), missing);
        assert_eq!(ancestor(&suffix, &genesis), missing);
        Ok(())
    }
}

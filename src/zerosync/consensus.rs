//! Paid network only. No local peer scores, optional proof cache, receipt
//! arrival times or wall clocks enter the ticket validity calculation.
use super::protocol::paid::{new_masters, paid_coverage};
use super::{Checkpoint, MAX_PACKET_BYTES, Statement, protocol};
use crate::block::SignedMaster;
use crate::codec::{Decode, Encode, Reader};
use crate::node::{History, Node};
use crate::protocol::{STRANDS, Strand};
use crate::ticket::Tips;
use crate::{Error, Result, require};
use std::sync::Arc;

pub(crate) type ReceiptRef = Arc<Checkpoint>;

pub(crate) fn write_attachment(receipt: Option<&ReceiptRef>, out: &mut Vec<u8>) {
    let bytes = receipt.map_or(&[][..], |p| p.as_bytes());
    (bytes.len() as u32).encode(out);
    out.extend_from_slice(bytes);
}

pub(crate) fn read_attachment(input: &mut Reader<'_>) -> Result<Option<ReceiptRef>> {
    let len = u32::decode(input)? as usize;
    if len == 0 {
        return Ok(None);
    }
    require(len <= MAX_PACKET_BYTES, "oversize checkpoint attachment")?;
    Ok(Some(Arc::new(Checkpoint::verify(input.take(len)?)?)))
}

impl Statement {
    pub(crate) const SIZE: usize = protocol::paid::PAID_LEN;

    pub(crate) fn write_local(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.state.paid_journal(super::IMAGE.into(), &self.payee));
    }

    pub(crate) fn read_local(input: &mut Reader<'_>) -> Result<Self> {
        Self::read(input.take(Self::SIZE)?)
    }

    /// Resolve logical heights only after checking the exact eight tips,
    /// their period seals, dependency closure and timestamp on the replay.
    pub(crate) fn bootstrap_heights(&self, history: &History) -> Result<[u64; STRANDS]> {
        require(
            self.checkpoints() > 1 && self.matches_history(history, true),
            "checkpoint does not authenticate retained history",
        )?;
        Ok(self.heights().map(protocol::label))
    }

    /// The ordinal, independent of the nonce, assigns exactly one paying
    /// strand. Competing claims for this ordinal must share a native fork.
    pub fn paying_strand(&self) -> Strand {
        Strand::all()[((self.checkpoints() - 1) % STRANDS as u64) as usize]
    }

    fn extends(&self, parent: &Self) -> bool {
        self.state.last.header[4..36] == parent.id()
            && self.chainwork() > parent.chainwork()
            && parent.checkpoints().checked_add(1) == Some(self.checkpoints())
    }

    pub(super) fn follows(&self, parent: Option<&Self>) -> bool {
        match parent {
            None => self.checkpoints() == 1,
            Some(old) => self.id() == old.id() || self.extends(old),
        }
    }
}

impl History {
    pub(crate) fn watermark(&self) -> Option<&Checkpoint> {
        let mut best: Option<&Checkpoint> = None;
        for strand in Strand::all() {
            if let Some(proof) = self.ledger(strand).settled().map(AsRef::as_ref)
                && best.is_none_or(|old| proof.preferred_to(old))
            {
                best = Some(proof);
            }
        }
        best
    }

    pub(crate) fn checkpoint_coverage(&self, tips: &Tips, proof: &Checkpoint) -> Result<u64> {
        self.coverage_at(tips, proof, false)
    }

    fn coverage_at(&self, tips: &Tips, proof: &Statement, replay: bool) -> Result<u64> {
        let labels = proof.heights().map(protocol::label);
        let mut heights = [0; STRANDS];
        let mut best: Option<&Statement> = None;
        for strand in Strand::all() {
            let i = strand.index();
            let chain = self.ledger(strand);
            let h = chain
                .checkpoint_position(&tips[i], replay)
                .ok_or(Error("checkpoint ticket outside retained history"))?;
            heights[i] = h;
            if proof.checkpoints() != 1 {
                let position = chain.rank(h).ok_or(Error("missing ticket rank"))?;
                let old = chain
                    .rank(labels[i])
                    .ok_or(Error("missing checkpoint rank"))?;
                require(old <= position, "checkpoint ahead of ticket")?;
            }
            if let Some(prior) = chain.settled_at(h)
                && best.is_none_or(|p| prior.preferred_to(p))
            {
                best = Some(prior);
            }
        }

        require(
            self.closed_view(&heights, tips, replay),
            "ticket omitted a dependency",
        )?;
        require(
            proof.checkpoints() == 1 || proof.matches_history(self, replay),
            "checkpoint outside ticket history",
        )?;
        require(
            proof.follows(best),
            "checkpoint does not extend ticket watermark",
        )?;
        // The ticket establishes ancestry only. Use logical guest heights,
        // never the ticket's distance from the local tips or the receipt.
        match best {
            None => Ok(0), // the genesis receipt covers no masters
            Some(parent) if proof.id() == parent.id() => Ok(0), // settled reference
            Some(parent) => paid_coverage(parent.heights(), proof.heights()).map_err(Error),
        }
    }

    pub(crate) fn check_paid_master(
        &self,
        master: &SignedMaster,
        proof: &Statement,
        replay: bool,
    ) -> Result<()> {
        let tips = Strand::all().map(|s| master.ticket_tip(s));
        require(
            self.coverage_at(&tips, proof, replay)? == master.checkpoint_coverage(),
            "wrong checkpoint coverage",
        )
    }
}

impl Node {
    /// The on-chain watermark, excluding locally preferred unpaid offers.
    pub fn settled_checkpoint(&self) -> Option<&Checkpoint> {
        self.history.watermark()
    }

    /// Combined logical advance since settlement. Pending offers leave this
    /// count unchanged until one of them settles on its assigned strand.
    pub fn uncheckpointed_masters(&self) -> Result<u64> {
        self.ensure_running()?;
        let parent = self
            .settled_checkpoint()
            .ok_or(Error("unsettled genesis checkpoint"))?;
        let heights = self.checkpoint_heights(Some(parent))?;
        new_masters(parent.heights(), &heights).map_err(Error)
    }

    /// New masters and one-time subsidy if the paying strand settles now.
    pub fn paid_terms(&self) -> Result<(u64, u64)> {
        self.checkpoint_terms(self.mining_checkpoint()?)
    }

    pub(super) fn checkpoint_terms(&self, proof: &Checkpoint) -> Result<(u64, u64)> {
        let covered = self.history.checkpoint_coverage(&self.tips(), proof)?;
        let payer = self.ledger(proof.paying_strand());
        let amount = payer.claim_amount(proof, covered);
        require(
            amount <= payer.prover_room(),
            "checkpoint payment awaits strand capacity",
        )?;
        Ok((covered, amount))
    }

    pub fn mining_checkpoint(&self) -> Result<&Checkpoint> {
        self.ensure_running()?;
        self.zerosync().ok_or(Error("no verified checkpoint"))
    }
}

impl History {
    pub(crate) fn check_restored_checkpoint(
        &self,
        master: &SignedMaster,
        proof: &Statement,
        authenticated: bool,
    ) -> Result<()> {
        // Only a local pin or a master inside the authenticated prefix
        // can cover a parent that has since expired.
        let expired = Strand::all().into_iter().any(|s| {
            let chain = self.ledger(s);
            chain.floor() != 0
                && (chain
                    .checkpoint_position(&master.ticket_tip(s), true)
                    .is_none()
                    || (proof.checkpoints() != 1
                        && chain
                            .checkpoint_position(&proof.tips()[s.index()], true)
                            .is_none()))
        });
        if expired && authenticated {
            return Ok(());
        }
        self.check_paid_master(master, proof, true)
    }
}

#[test]
fn paid_replay_checks_sealed_tip_time_anchor_and_settlement() -> Result<()> {
    use crate::ledger::Ledger;
    use crate::protocol::RETAIN;

    // Exercise the history checks on a synthetic successor to the real
    // genesis receipt. No synthetic statement is admitted to a node.
    let mut history = History::new();
    let strand = Strand::new(0)?;
    let time = 1_800_000_000;
    *history.ledger_mut(strand) = Ledger::test_paid_parent(RETAIN, time)?;
    let tips = history.tips();
    let mut proof = Checkpoint::verify(super::fixture::NEXT)?;
    proof.statement.state.last.view = super::genesis().last.view;
    let view = &mut proof.statement.state.last.view;
    view.heights[0] = RETAIN;
    view.tips[0] = tips[0];
    view.anchors[0] = tips[0];
    proof.statement.state.last.header[68..76].copy_from_slice(&time.to_le_bytes());
    assert_eq!(history.coverage_at(&tips, &proof, true)?, RETAIN);
    assert_eq!(proof.bootstrap_heights(&history)?, history.heights());
    proof.statement.state.last.view.anchors[0][0] ^= 1;
    assert!(history.coverage_at(&tips, &proof, true).is_err());
    assert!(proof.bootstrap_heights(&history).is_err());
    proof.statement.state.last.view.anchors[0] = tips[0];
    proof.statement.state.last.header[4] ^= 1;
    assert!(history.coverage_at(&tips, &proof, true).is_err());
    proof.statement.state.last.header[4] ^= 1;
    for wrong in [time - 1, time + crate::difficulty::MAX_FUTURE + 1] {
        proof.statement.state.last.header[68..76].copy_from_slice(&wrong.to_le_bytes());
        assert!(history.coverage_at(&tips, &proof, true).is_err());
    }
    Ok(())
}

#[test]
fn paid_bootstrap_binds_the_replayed_prefix_and_requires_a_later_settlement() -> Result<()> {
    use crate::ledger::Ledger;
    use crate::protocol::{HISTORY_LIMIT, MAX_HEIGHT, RETAIN};
    use crate::ticket::{VerifyWork, test_solution_for};
    use crate::wallet::Wallet;

    struct Work(Strand);
    impl VerifyWork for Work {
        fn digest(&mut self, _: Option<crate::Hash>, _: &[u8]) -> crate::Hash {
            let mut digest = [0; 32];
            digest[31] = self.0.index() as u8;
            digest
        }
    }

    // Exercise the post-replay checks with sparse periods and simulated
    // ticket work. The altered guest view exists only inside this test.
    let miner = Wallet::new();
    let strand = Strand::new(0)?;
    let ledgers = |node: &Node| Strand::all().map(|s| node.ledger(s).clone());
    for floor in [RETAIN, HISTORY_LIMIT, MAX_HEIGHT] {
        let mut node = Node::new();
        *node.history.ledger_mut(strand) = Ledger::test_paid_parent(floor, 100)?;
        let seal = node.tips()[0];
        let first = node.assemble(test_solution_for(node.tips(), strand), 120, &miner)?;
        node.accept_with(first, &mut Work(strand), 120)?;

        let mut proof = Checkpoint::verify(super::fixture::NEXT)?;
        proof.statement.state.last.view = super::genesis().last.view;
        proof.statement.state.last.view.heights[0] = floor + 1;
        proof.statement.state.last.view.tips[0] = node.tips()[0];
        proof.statement.state.last.view.anchors[0] = seal;
        proof.statement.state.last.header[68..76].copy_from_slice(&120u64.to_le_bytes());
        assert_eq!(
            proof.bootstrap_heights(&node.history)?,
            node.history.heights()
        );
        assert!(History::from_checkpoint(ledgers(&node), &proof).is_err());

        let payer = proof.paying_strand();
        node.checkpoint = Some(proof.clone());
        let mut solution = test_solution_for(node.tips(), payer);
        solution.candidate.bind_checkpoint(&node)?;
        let settlement = node.assemble(solution, 130, &miner)?;
        assert_eq!(settlement.master().prover_reward(), floor + 1);
        node.accept_with(settlement, &mut Work(payer), 130)?;
        let checked = History::from_checkpoint(ledgers(&node), &proof)?;
        assert_eq!(checked.tips(), node.tips());
        assert!(checked.locked_above(strand, floor));
        assert!(!checked.locked_above(payer, 0));
        proof.statement.state.last.view.anchors[0][0] ^= 1;
        assert!(History::from_checkpoint(ledgers(&node), &proof).is_err());
    }
    Ok(())
}

#[test]
fn paid_subsidy_counts_only_new_masters_across_strands() -> Result<()> {
    use crate::protocol::{HISTORY_LIMIT, MAX_PROVER_REWARD, RETAIN};
    let mut before = [0; STRANDS];
    before[0] = protocol::MAX_HEIGHT;
    let mut after = before;
    after[0] += 3;
    after[1] += 5;
    after[7] += 2;
    assert_eq!(new_masters(&before, &after), Ok(10));
    assert_eq!(new_masters(&after, &after), Ok(0));
    assert!(paid_coverage(&before, &after).is_err());
    after[0] += 10;
    assert_eq!(paid_coverage(&before, &after), Ok(20));
    after[1] += 17;
    assert_eq!(paid_coverage(&before, &after), Ok(37));
    assert!(new_masters(&after, &before).is_err());
    assert!(new_masters(&[0; STRANDS], &[u64::MAX; STRANDS]).is_err());
    let first = super::fixture::first()?;
    let root = first.receipt().unwrap().as_ref();
    let genesis = *root.heights();
    assert_eq!(genesis, [0; STRANDS]);
    let payee = root.beneficiary().bytes().try_into().unwrap();
    for (height, atoms) in [
        (RETAIN, 2_764_800),
        (HISTORY_LIMIT, 5_529_600),
        (protocol::MAX_HEIGHT, 19_353_600),
    ] {
        let tips = [height; STRANDS];
        assert_eq!(paid_coverage(&genesis, &tips), Ok(atoms));
        // Run the paid guest's transition checks on synthetic boundary
        // tips, starting from the real verified genesis receipt.
        let seals = Strand::all().map(|strand| [strand.index() as u8 + 1; 32]);
        let view = protocol::View {
            heights: tips,
            tips: seals,
            anchors: seals,
        };
        root.state
            .paid_template(&view, 1_800_000_000, &payee)
            .unwrap();
    }
    assert_eq!(
        paid_coverage(&genesis, &[protocol::MAX_HEIGHT; STRANDS]),
        Ok(MAX_PROVER_REWARD)
    );
    Ok(())
}

#[test]
fn paid_minimum_applies_to_the_proven_view_even_after_more_mining() -> Result<()> {
    use super::fixture;
    use crate::ticket::RandomX;

    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let mut blocks = fixture::blocks()?;
    let last = blocks.pop().unwrap();
    for block in blocks {
        node.accept(block, &mut rx, fixture::NOW)?;
    }
    let valid = Checkpoint::verify(fixture::NEXT)?;
    let mut short = valid.clone();
    // Exercise native validation independently of the seal. This synthetic
    // view names an actual closed prefix, one master short of the minimum.
    short.statement.state.last.view.heights = node.history.heights();
    short.statement.state.last.view.tips = node.tips();
    assert!(short.matches_history(&node.history, false));
    let check = |node: &Node| {
        for replay in [false, true] {
            assert_eq!(
                node.history.coverage_at(&node.tips(), &short, replay),
                Err(Error(
                    "paid checkpoint requires at least 20 new masters across all strands"
                ))
            );
        }
    };
    check(&node);
    node.accept(last, &mut rx, fixture::NOW)?;
    check(&node);
    assert_eq!(node.checkpoint_terms(&valid)?, (20, 20));
    Ok(())
}

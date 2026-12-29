//! Retained-history revalidation and transactional branch replacement.
use super::{Boundary, Ledger, LiveSupply, Stored};
use crate::block::{Block, SignedMaster};
use crate::codec::{Decode, Encode, Reader};
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::output::RingRecord;
use crate::protocol::{HISTORY_LIMIT, RETAIN, Strand};
use crate::ticket::{RandomX, VerifyWork};
use crate::{Error, Hash, Result, require};
use std::sync::Arc;

/// A peer can supply this entire structure. It cannot supply its own trust
/// anchor. A receiver must already know the expected parent independently.
#[derive(Clone)]
pub struct Replay {
    strand: Strand,
    boundary: Option<Arc<Boundary>>,
    blocks: Vec<Arc<Block>>,
}

/// Evidence for the part of a history that can still be checked in full.
/// A report alone never installs ledger state or authenticates earlier work.
pub struct SegmentReport {
    pub strand: Strand,
    pub parent: Hash,
    pub parent_height: u64,
    pub tip: Hash,
    pub verified_blocks: usize,
    pub verified_transactions: usize,
    pub verified_work: u128,
}

impl Encode for Replay {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        if let Some(boundary) = &self.boundary {
            1u8.encode(out);
            boundary.encode(out);
        } else {
            0u8.encode(out);
        }
        (self.blocks.len() as u32).encode(out);
        for block in &self.blocks {
            let bytes = block.bytes();
            (bytes.len() as u32).encode(out);
            out.extend_from_slice(&bytes);
        }
    }
}

impl Decode for Replay {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let strand = Strand::decode(input)?;
        let boundary = match u8::decode(input)? {
            0 => None,
            1 => Some(Arc::new(Boundary::decode(input)?)),
            _ => return Err(Error("invalid replay type")),
        };
        let count = u32::decode(input)? as u64;
        require(count < HISTORY_LIMIT, "too much retained history")?;
        let mut blocks = Vec::new();
        for _ in 0..count {
            let size = u32::decode(input)? as usize;
            require(size <= MAX_BLOCK_BYTES, "oversized replay block")?;
            blocks.push(Arc::new(Block::from_bytes(input.take(size)?)?));
        }
        Ok(Self {
            strand,
            boundary,
            blocks,
        })
    }
}

impl Replay {
    /// Inspect public backing before installing any state. Use the expected
    /// tip height to detect missing masters. This ignores the sender's
    /// boundary entirely and cannot authenticate the chain or its imports.
    pub fn audit_live_supply(&self, tip: u64) -> Result<LiveSupply> {
        LiveSupply::from_masters(self.strand, tip, self.blocks.iter().map(|b| b.master()))
    }

    pub fn audit(&self, now: u64, engine: &mut RandomX) -> Result<SegmentReport> {
        self.audit_with(now, engine)
    }

    pub(crate) fn audit_with(
        &self,
        now: u64,
        engine: &mut impl VerifyWork,
    ) -> Result<SegmentReport> {
        let (parent, parent_height) = match &self.boundary {
            Some(b) => (b.seal(), b.height),
            None => (Ledger::genesis(self.strand), 0),
        };
        let ledger = self.verify_with(parent, now, engine)?;
        Ok(SegmentReport {
            strand: self.strand,
            parent,
            parent_height,
            tip: ledger.tip(),
            verified_blocks: self.blocks.len(),
            verified_transactions: self.blocks.iter().map(|b| b.transaction_count()).sum(),
            verified_work: ledger.work(),
        })
    }

    pub fn verify(&self, expected_parent: Hash, now: u64, engine: &mut RandomX) -> Result<Ledger> {
        self.verify_with(expected_parent, now, engine)
    }

    pub(crate) fn verify_with(
        &self,
        expected_parent: Hash,
        now: u64,
        engine: &mut impl VerifyWork,
    ) -> Result<Ledger> {
        self.verify_context(expected_parent, now, engine, None)
    }

    /// Check a segment with the other strands supplied by a validated
    /// node. The same parent is still required independently of the sender.
    pub fn verify_against(
        &self,
        expected_parent: Hash,
        now: u64,
        engine: &mut RandomX,
        node: &crate::node::Node,
    ) -> Result<Ledger> {
        self.verify_context(expected_parent, now, engine, Some(&node.history))
    }

    pub(crate) fn verify_context(
        &self,
        expected_parent: Hash,
        now: u64,
        engine: &mut impl VerifyWork,
        history: Option<&crate::node::History>,
    ) -> Result<Ledger> {
        let mut ledger = Ledger::start_replay(
            self.strand,
            self.boundary.clone(),
            expected_parent,
            self.blocks.len(),
        )?;
        self.replay_blocks(&mut ledger, now, engine, history)?;
        require(!ledger.replaying, "incomplete replay")?;
        ledger.check_supply()?;
        Ok(ledger)
    }

    fn replay_blocks(
        &self,
        ledger: &mut Ledger,
        now: u64,
        engine: &mut impl VerifyWork,
        history: Option<&crate::node::History>,
    ) -> Result<()> {
        for block in &self.blocks {
            #[cfg(feature = "paid-checkpoints")]
            {
                if let Some(proof) =
                    ledger.resolve_checkpoint(block.master(), block.checkpoint_statement())?
                {
                    let history =
                        history.ok_or(Error("paid replay requires verified side history"))?;
                    history.check_paid_master(block.master(), proof, true)?;
                }
            }
            if block.master().spend_ages() != ledger.inherited_ages(ledger.next_height()) {
                let history =
                    history.ok_or(Error("early release requires verified side history"))?;
                require(
                    history.ledger(self.strand).block_id(ledger.height()) == Some(ledger.tip()),
                    "confirmations belong to a different parent",
                )?;
                history.check_ticket_confirmations(block.master())?;
            }
            ledger.append_stored(Stored::Full(block.clone()), engine, now)?;
        }
        Ok(())
    }
}

impl Ledger {
    /// Build an untrusted candidate from wire data. Only the eight-strand
    /// checkpoint check can authenticate its opening seal and side links.
    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn stage_retained(
        &self,
        window: u64,
        zerosync_window: u64,
        mut fetch: impl FnMut(&SignedMaster) -> Result<Block>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<Self> {
        let boundary = self
            .retained
            .as_deref()
            .map(|b| Boundary::from_bytes(&b.bytes()).map(Arc::new))
            .transpose()?;
        let parent = self
            .masters()
            .next()
            .map_or_else(|| Self::genesis(self.strand), SignedMaster::parent);
        let mut staged = Self::start_replay(self.strand, boundary, parent, self.entries.len())?;
        staged.set_slave_window(window)?;
        staged.set_zerosync_window(zerosync_window)?;
        for master in self.masters() {
            staged.append_confirmed(fetch(master)?, engine, now)?;
        }
        staged.finish_branch(self.height())?;
        require(staged.tip() == self.tip(), "bootstrap tip mismatch")?;
        staged.check_supply()?;
        Ok(staged)
    }

    pub(super) fn start_replay(
        strand: Strand,
        boundary: Option<Arc<Boundary>>,
        expected_parent: Hash,
        count: usize,
    ) -> Result<Self> {
        let mut ledger = Ledger::new(strand);
        require(count < HISTORY_LIMIT as usize, "too much retained history")?;
        if let Some(boundary) = boundary {
            require(boundary.strand == strand, "wrong boundary strand")?;
            require(count >= RETAIN as usize, "invalid retained segment")?;
            ledger.tip = boundary.seal();
            ledger.height = boundary.height;
            ledger.history = boundary.history.clone();
            ledger.pools = boundary.pools.clone();
            ledger.pending = Some(boundary);
            ledger.replaying = true;
            ledger.next_ages = ledger.inherited_ages(ledger.next_height());
        }
        require(ledger.tip == expected_parent, "unrecognized boundary")?;
        Ok(ledger)
    }
}

impl Ledger {
    /// An independent replay always includes every slave and proof.
    pub fn replay(&self) -> Result<Replay> {
        let blocks = self
            .entries
            .iter()
            .map(|entry| {
                entry
                    .block
                    .full()
                    .cloned()
                    .ok_or(Error("replay requires pruned slaves"))
            })
            .collect::<Result<_>>()?;
        Ok(Replay {
            strand: self.strand,
            boundary: self.retained.clone(),
            blocks,
        })
    }

    /// Check the entire retained segment with full proofs, holding at most
    /// one fetched master and its slaves at a time.
    pub(crate) fn audit_stream(
        &self,
        mut fetch: impl FnMut(&SignedMaster) -> Result<Block>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<SegmentReport> {
        let parent = self.replay_anchor();
        let mut check = Self::start_replay(
            self.strand,
            self.retained.clone(),
            parent,
            self.entries.len(),
        )?;
        check.window = 0;
        #[cfg(feature = "paid-checkpoints")]
        check.set_zerosync_window(0)?;
        let parent_height = check.height;
        let mut verified_transactions = 0;
        for entry in &self.entries {
            let block = if let Some(full) = entry.block.full() {
                full.clone()
            } else {
                let recovered = fetch(entry.block.master())?;
                if let Some(record) = entry.block.compact() {
                    record.check_recovered(&recovered)?;
                }
                #[cfg(feature = "paid-checkpoints")]
                if entry.block.missing_proof_bytes() != 0 {
                    let slot = entry
                        .block
                        .master()
                        .checkpoint_slave_index()
                        .expect("pruned proof slot");
                    entry.block.check_recovered_proof(
                        recovered
                            .slave(slot)
                            .ok_or(Error("missing recovered checkpoint"))?,
                    )?;
                }
                Arc::new(recovered)
            };
            verified_transactions += block.transaction_count();
            check.append_stored(Stored::Full(block), engine, now)?;
            require(check.tip == entry.id, "audit master mismatch")?;
        }
        require(
            check.check_supply()? == self.check_supply()?,
            "audit supply mismatch",
        )?;
        require(
            !check.replaying && check.work == self.work,
            "incomplete audit",
        )?;
        Ok(SegmentReport {
            strand: self.strand,
            parent,
            parent_height,
            tip: check.tip,
            verified_blocks: check.entries.len(),
            verified_transactions,
            verified_work: check.work,
        })
    }

    pub fn replay_anchor(&self) -> Hash {
        match self.boundary() {
            Some(boundary) => boundary.seal(),
            None => Self::genesis(self.strand),
        }
    }

    // A replacement may need old ring members that our own retained
    // history never used. Authenticate those against our own boundary.
    pub(crate) fn recover_witnesses(&mut self, peer: &Ledger, block: &Block) -> Result<()> {
        if !self.replaying {
            return Ok(());
        }
        let local = self
            .pending
            .as_mut()
            .ok_or(Error("missing fork boundary"))?;
        for id in block.transactions().flat_map(|tx| tx.references()) {
            if crate::protocol::previous_period(id.height) != local.height - RETAIN
                || local.witnesses.contains_key(&id)
            {
                continue;
            }
            let record = peer
                .retained
                .as_ref()
                .and_then(|b| b.witnesses.get(&id))
                .ok_or(Error("missing branch witness"))?;
            let record = RingRecord::from_bytes(&record.bytes())?;
            local.check_witness(id, record)?;
            Arc::make_mut(local).witnesses.insert(id, record);
        }
        Ok(())
    }

    pub(crate) fn begin_branch(&mut self, ancestor: u64, new_tip: u64) -> Result<()> {
        require(
            self.can_finish(ancestor, new_tip),
            "invalid or expired branch",
        )?;
        if ancestor != self.height {
            self.rewind(ancestor)?;
        }
        Ok(())
    }

    pub(crate) fn finish_branch(&self, new_tip: u64) -> Result<()> {
        require(
            self.height == new_tip && !self.replaying,
            "incomplete branch",
        )
    }

    // Only the private candidate is rewound. No caller can spend from it
    // until the replacement reaches at least the last completed cutoff.
    fn rewind(&mut self, height: u64) -> Result<()> {
        let floor = self.floor();
        let kept = self
            .rank(height)
            .ok_or(Error("fork predates retained boundary"))?;
        while self.entries.len() > kept as usize {
            let removed = self
                .entries
                .pop_back()
                .ok_or(Error("missing branch history"))?;
            self.positions.remove(&removed.id);
            self.work -= u128::from(removed.sample.difficulty);
        }
        self.height = height;
        self.tip = self
            .entries
            .back()
            .map_or_else(|| self.replay_anchor(), |e| e.id);
        self.history = self
            .boundary()
            .map_or_else(Default::default, |b| b.history.clone());
        self.pools = self
            .boundary()
            .map_or_else(Default::default, |b| b.pools.clone());
        self.ferry_round.take();
        self.seats.clear();
        self.trail = super::trail::Trail::default();
        for entry in &self.entries {
            if entry.block.master().height().is_multiple_of(RETAIN) {
                self.seats.clear();
            } else {
                super::ferries::record_changes(
                    &mut self.seats,
                    entry.block.master().height(),
                    entry.block.ferry_changes(),
                );
            }
            self.history.record(entry.sample);
            let trail = self.trail.prepare(&entry.block, &self.pools)?;
            self.pools.apply(&entry.block)?;
            self.trail.commit(trail);
        }
        let retained = |h| crate::protocol::distance(floor, h).is_some_and(|d| d <= kept);
        self.keys.retain(|_, h| retained(*h));
        self.images.retain(|_, h| retained(*h));
        self.locks.retain(|_, h| retained(*h));
        if self.pending.as_ref().is_some_and(|p| !retained(p.height)) {
            self.pending = None;
        }
        if self.retained.is_some() && kept < RETAIN {
            self.pending = self.retained.take();
            self.replaying = true;
            // Locks created before the boundary may have been settled in
            // the retained prefix. Restore their consumption for replay only.
            for entry in &self.entries {
                for action in entry.block.settlements() {
                    if let Some(id) = action.lock() {
                        self.locks.insert(id, entry.block.master().height());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_first_retained_master_replays_from_the_sealed_parent() -> Result<()> {
    use crate::node::Node;
    use crate::protocol::{HISTORY_LIMIT, MAX_HEIGHT, next_height};
    use crate::ticket::{VerifyWork, test_solution};
    use crate::wallet::Wallet;

    struct Work;
    impl VerifyWork for Work {
        fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
            [0; 32]
        }
    }

    let miner = Wallet::new();
    for height in [RETAIN, HISTORY_LIMIT, MAX_HEIGHT] {
        let mut parent = Ledger::test_paid_parent(height, 100)?;
        let strand = parent.strand();
        let seal = parent.tip();
        let mut node = Node::new();
        *node.history.ledger_mut(strand) = parent.clone();
        let tips = node.tips();
        let proof = node.ledger(strand).settled().unwrap().clone();
        assert_eq!(node.history.checkpoint_coverage(&tips, &proof)?, 0);
        let mut solution = test_solution(tips);
        solution.candidate.bind_checkpoint(&node)?;
        let block = node.assemble(solution, 120, &miner)?;
        assert_eq!(block.height(), next_height(height));
        assert_eq!(block.parent(), seal);
        assert_eq!(block.master().checkpoint_id(), proof.id());
        assert_eq!(block.master().prover_reward(), 0);
        node.accept_with(block.clone(), &mut Work, 120)?;
        // Model the completed cut with just its first retained master.
        // Use the same block loop as verify_against, keeping the full
        // segment length check in verify_context intact.
        let chain = node.history.ledger_mut(strand);
        chain.retained = chain.pending.take();
        chain.replaying = false;
        assert_eq!(chain.position(&seal), None);
        assert_eq!(chain.settled_at(height).unwrap().id(), proof.id());
        let replay = Replay::from_bytes(&chain.replay()?.bytes())?;
        assert!(node.history.checkpoint_coverage(&tips, &proof).is_err());
        assert!(
            replay
                .replay_blocks(&mut parent, 120, &mut Work, None)
                .is_err()
        );
        replay.replay_blocks(&mut parent, 120, &mut Work, Some(&node.history))?;
        assert_eq!(parent.tip(), node.ledger(strand).tip());
        assert_eq!(parent.supply().prover_issued, 0);

        let mut bad = block.bytes();
        // One byte in the selected parent, then one in the covered count.
        let tips_at = 1 + 8 + 8;
        for offset in [tips_at + 32 * strand.index(), tips_at + 32 * 8 + 32] {
            bad[offset] ^= 1;
            let changed = Block::from_bytes(&bad)?;
            assert!(
                node.history
                    .check_paid_master(changed.master(), &proof, true)
                    .is_err()
            );
            bad[offset] ^= 1;
        }
    }
    Ok(())
}

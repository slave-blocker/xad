//! All eight tips form one candidate. A side reference is an edge to an
//! exact master, even if its strand has advanced since ticket creation.
use super::maturity::{ConfirmationIndex, TOO_FEW_CONFIRMATIONS};
use crate::block::{Block, SignedMaster};
use crate::crypto::hash;
use crate::ledger::Ledger;
use crate::protocol::{HISTORY_LIMIT, RETAIN, STRANDS, Strand};
use crate::ticket::{Tips, VerifyWork};
use crate::{Error, Hash, Result, require};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) type Heights = [u64; STRANDS];

#[derive(Clone)]
pub(crate) struct History {
    // Share unchanged ledgers while validating a private replacement.
    chains: [Arc<Ledger>; STRANDS],
    pub(super) index: ConfirmationIndex,
    // A discarded source can never be detached. Record its highest
    // surviving dependency on each strand, even when cuts are far apart.
    floors: Heights,
    // Only IDs still named by retained tickets beyond the last boundary.
    older: Arc<[BTreeSet<Hash>; STRANDS]>,
}

pub(crate) struct Fork {
    pub ancestors: Heights,
    pub heights: Heights,
}

impl History {
    pub fn new() -> Self {
        Self {
            chains: Strand::all().map(|s| Arc::new(Ledger::new(s))),
            index: ConfirmationIndex::default(),
            floors: [0; STRANDS],
            older: Arc::default(),
        }
    }

    fn indexed(ledgers: [Ledger; STRANDS]) -> Result<Self> {
        require(
            ledgers
                .iter()
                .enumerate()
                .all(|(i, l)| l.strand().index() == i),
            "misordered strand ledgers",
        )?;
        let mut history = Self {
            chains: ledgers.map(Arc::new),
            index: ConfirmationIndex::default(),
            floors: [0; STRANDS],
            older: Arc::default(),
        };
        history.index = ConfirmationIndex::build(&history)?;
        Ok(history)
    }

    pub fn from_ledgers(ledgers: [Ledger; STRANDS], pins: Option<(Heights, Hash)>) -> Result<Self> {
        let mut history = Self::indexed(ledgers)?;
        if let Some((floors, digest)) = pins {
            history.floors = floors;
            history.refresh_older();
            require(
                history.side_digest() == digest,
                "incorrect side confirmation pins",
            )?;
            require(
                Strand::all().into_iter().all(|s| {
                    floors[s.index()] == 0 || history.ledger(s).master(floors[s.index()]).is_some()
                }),
                "side confirmation above tip",
            )?;
        } else {
            require(
                !history.chains.iter().any(|l| l.needs_side_pins()),
                "missing side confirmation pins",
            )?;
        }
        history.validate_links([if pins.is_some() { usize::MAX } else { 0 }; STRANDS])?;
        Ok(history)
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn from_checkpoint(
        ledgers: [Ledger; STRANDS],
        proof: &crate::zerosync::Checkpoint,
    ) -> Result<Self> {
        let mut history = Self::indexed(ledgers)?;
        let heights = proof.bootstrap_heights(&history)?;
        let mut covered = [0; STRANDS];
        for s in Strand::all() {
            let i = s.index();
            covered[i] = history
                .ledger(s)
                .rank(heights[i])
                .ok_or(Error("checkpoint outside retained history"))?
                as usize;
        }
        let payer = proof.paying_strand();
        require(
            history
                .watermark()
                .is_some_and(|p| p.id() == proof.id() && p.chainwork() == proof.chainwork())
                && history
                    .ledger(payer)
                    .masters()
                    .skip(covered[payer.index()])
                    .any(|m| m.checkpoint_id() == proof.id() && m.prover_reward() > 0),
            "missing checkpoint settlement after covered tips",
        )?;
        if history.chains.iter().any(|c| c.floor() != 0) {
            // Discarded tickets can lock dependencies on other strands.
            // Pin the authenticated prefixes locally, never a peer's floors.
            history.floors = std::array::from_fn(|i| if covered[i] > 0 { heights[i] } else { 0 });
            history.collect_older(covered);
            require(
                Strand::all()
                    .into_iter()
                    .all(|s| history.older[s.index()].is_empty() || history.ledger(s).floor() != 0),
                "unknown side reference on uncut strand",
            )?;
            history.validate_links(covered)?;
        } else {
            history.validate_links([0; STRANDS])?;
        }
        Ok(history)
    }

    fn validate_links(&mut self, authenticated: [usize; STRANDS]) -> Result<()> {
        self.work()?;
        for chain in &self.chains {
            for (index, master) in chain.masters().enumerate() {
                let covered = index < authenticated[chain.strand().index()];
                require(self.ready(master), "unknown ticket side reference")?;
                #[cfg(feature = "paid-checkpoints")]
                if master.checkpoint_id() != [0; 32] {
                    let proof = chain
                        .checkpoint_at(master.height())
                        .ok_or(Error("missing checkpoint"))?;
                    self.check_restored_checkpoint(master, proof, covered)?;
                }
                if let Err(error) = self.check_spend_ages(master) {
                    // Confirmations can expire before the spend they authorized.
                    if error != TOO_FEW_CONFIRMATIONS
                        || !covered
                        || !self.chains.iter().any(|c| c.needs_side_pins())
                    {
                        return Err(error);
                    }
                }
            }
        }
        self.refresh_ages();
        Ok(())
    }

    pub fn ledger(&self, strand: Strand) -> &Ledger {
        &self.chains[strand.index()]
    }

    pub fn ledger_mut(&mut self, strand: Strand) -> &mut Ledger {
        Arc::make_mut(&mut self.chains[strand.index()])
    }

    pub(super) fn locked_rank(&self, strand: Strand) -> u64 {
        let floor = self.floors[strand.index()];
        self.ledger(strand).rank(floor).unwrap_or(0)
    }

    pub fn locked_above(&self, strand: Strand, height: u64) -> bool {
        self.locked_rank(strand) > self.ledger(strand).rank(height).unwrap_or(0)
    }

    pub fn tips(&self) -> Tips {
        self.chains.each_ref().map(|l| l.tip())
    }

    pub fn heights(&self) -> Heights {
        self.chains.each_ref().map(|l| l.height())
    }

    pub fn work(&self) -> Result<u128> {
        self.chains.iter().try_fold(0u128, |sum, chain| {
            sum.checked_add(chain.work())
                .ok_or(Error("multichain work overflow"))
        })
    }

    pub fn knows(&self, strand: Strand, id: &Hash) -> bool {
        let chain = self.ledger(strand);
        chain.position(id).is_some()
            || chain.recognizes_past(id)
            || self.older[strand.index()].contains(id)
    }

    pub(crate) fn check_ticket_confirmations(&self, master: &SignedMaster) -> Result<()> {
        require(self.ready(master), "unknown ticket side reference")?;
        self.check_spend_ages(master)
    }

    fn ready(&self, master: &SignedMaster) -> bool {
        master.side_links().all(|(s, id)| self.knows(s, &id))
    }

    // At a cut all retained links have already been checked.
    fn refresh_older(&mut self) {
        self.collect_older([usize::MAX; STRANDS]);
    }

    fn collect_older(&mut self, authenticated: [usize; STRANDS]) {
        let mut older: [BTreeSet<Hash>; STRANDS] = Default::default();
        for chain in &self.chains {
            let count = authenticated[chain.strand().index()];
            for (s, id) in chain
                .masters()
                .take(count)
                .flat_map(SignedMaster::side_links)
            {
                let target = self.ledger(s);
                if target.position(&id).is_none() && !target.recognizes_past(&id) {
                    older[s.index()].insert(id);
                }
            }
        }
        self.older = Arc::new(older);
    }

    fn side_digest(&self) -> Hash {
        let mut bytes = Vec::new();
        for (i, ids) in self.older.iter().enumerate() {
            bytes.extend_from_slice(&self.floors[i].to_le_bytes());
            bytes.extend_from_slice(&(ids.len() as u64).to_le_bytes());
            for id in ids {
                bytes.extend_from_slice(id);
            }
        }
        // When confirming history is missing, a pin from the previous
        // difficulty-weighted rule cannot vouch for a ten-confirmation release.
        // Paid snapshots also pin every signed tip, transitively binding
        // checkpoint IDs and lags whose side parents may expire later.
        #[cfg(feature = "paid-checkpoints")]
        for tip in self.tips() {
            bytes.extend_from_slice(&tip);
        }
        let original_len = bytes.len();
        for chain in &self.chains {
            for master in chain.masters() {
                if master.spend_ages() != crate::protocol::SpendAges::default()
                    && self.check_spend_ages(master) == Err(TOO_FEW_CONFIRMATIONS)
                {
                    bytes.extend_from_slice(&master.raw_id());
                }
            }
        }
        if bytes.len() == original_len {
            hash(b"snapshot/side-links", &[&bytes])
        } else {
            hash(b"snapshot/count-confirmations", &[&bytes])
        }
    }

    pub fn side_pins(&self) -> Option<(Heights, Hash)> {
        (self
            .chains
            .iter()
            .any(|l| l.needs_side_pins() || (cfg!(feature = "paid-checkpoints") && l.floor() != 0))
            || self.older.iter().any(|set| !set.is_empty()))
        .then(|| (self.floors, self.side_digest()))
    }

    fn floors_after_cut(&self, source: Strand) -> Heights {
        let mut floors = self.floors;
        for master in self.ledger(source).masters().take(RETAIN as usize) {
            for (s, id) in master.side_links() {
                if let Some(height) = self.ledger(s).position(&id) {
                    let chain = self.ledger(s);
                    if chain.rank(height) > chain.rank(floors[s.index()]) {
                        floors[s.index()] = height;
                    }
                }
            }
        }
        floors
    }

    pub fn append(&mut self, block: Block, engine: &mut impl VerifyWork, now: u64) -> Result<()> {
        let strand = block.strand();
        require(self.ready(block.master()), "unknown ticket side reference")?;
        #[cfg(feature = "paid-checkpoints")]
        {
            if let Some(proof) = self
                .ledger(strand)
                .resolve_checkpoint(block.master(), block.checkpoint_statement())?
            {
                self.check_paid_master(block.master(), proof, false)?;
            }
        }
        let work = self.work()?;
        if work > u128::MAX - u128::from(u64::MAX) {
            work.checked_add(u128::from(self.ledger(strand).difficulty()?))
                .ok_or(Error("multichain work overflow"))?;
        }
        let height = block.height();
        // Re-crossing a cut during replay only seals the already retained
        // half again. No additional masters leave the active history.
        let cut = height >= HISTORY_LIMIT
            && height.is_multiple_of(RETAIN)
            && self.ledger(strand).masters().len() >= RETAIN as usize;
        let floors = cut.then(|| self.floors_after_cut(strand));
        self.check_spend_ages(block.master())?;
        let prefix = self
            .index
            .next(self, block.master())
            .ok_or(Error("unresolved ticket ancestors"))?;
        self.ledger_mut(strand)
            .append_confirmed(block, engine, now)?;
        if let Some(floors) = floors {
            self.floors = floors;
            if self
                .ledger(strand)
                .master(self.floors[strand.index()])
                .is_none()
            {
                self.floors[strand.index()] = 0;
            }
            self.refresh_older();
            // The input was already a verified DAG. Deleting its oldest
            // vertices cannot create a cycle or add a new dependency.
            self.index = ConfirmationIndex::build(self).expect("retained dependency order");
        } else {
            self.index.push(strand, prefix);
        }
        self.refresh_ages();
        Ok(())
    }

    // A set of suffixes can be detached dependents first exactly when no
    // surviving edge points into it. Checking the cut once also covers
    // indirect locks, with no recursion or double counting of shared paths.
    fn check_unlock(&self, ancestors: Heights) -> Result<()> {
        for target in Strand::all() {
            let i = target.index();
            if ancestors[i] == self.ledger(target).height() {
                continue;
            }
            require(
                !self.locked_above(target, ancestors[i]),
                "locked by discarded ticket",
            )?;
            for source in Strand::all().into_iter().filter(|s| *s != target) {
                let kept = self.ledger(source).masters().take_while(|m| {
                    self.ledger(source).rank(m.height())
                        <= self.ledger(source).rank(ancestors[source.index()])
                });
                for master in kept {
                    let link = master.ticket_tip(target);
                    if self.ledger(target).position(&link).is_some_and(|h| {
                        self.ledger(target).rank(h) > self.ledger(target).rank(ancestors[i])
                    }) {
                        return Err(Error("master locked by side confirmation"));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn replace(
        &self,
        fork: &Fork,
        peer: Option<&Self>,
        mut fetch: impl FnMut(Strand, u64) -> Result<Block>,
        #[cfg(feature = "paid-checkpoints")] mut fetch_receipt: impl FnMut(
            &SignedMaster,
            usize,
        ) -> Result<
            crate::block::Slave,
        >,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<Self> {
        self.check_unlock(fork.ancestors)?;
        let mut next = self.clone();
        for s in Strand::all() {
            let i = s.index();
            if self.ledger(s).height() != fork.ancestors[i] || fork.ancestors[i] != fork.heights[i]
            {
                next.ledger_mut(s)
                    .begin_branch(fork.ancestors[i], fork.heights[i])?;
                #[cfg(feature = "paid-checkpoints")]
                next.ledger_mut(s)
                    .recover_live_receipts(&mut fetch_receipt)?;
                let kept = next.ledger(s).masters().len();
                next.index.truncate(s, kept);
            }
        }

        // Shared prefixes cancel. Count validated additions separately so
        // a cut cannot erase work midway through comparing the suffixes.
        let removed = self
            .work()?
            .checked_sub(next.work()?)
            .ok_or(Error("invalid branch work"))?;
        let mut added = 0u128;
        // Hold at most one waiting block per strand. Dependencies determine
        // the processing order, never strand number or wall clock time.
        let mut waiting: [Option<Block>; STRANDS] = Default::default();
        while next.heights() != fork.heights {
            let mut advanced = false;
            for s in Strand::all() {
                let i = s.index();
                let height = next.ledger(s).height();
                if height == fork.heights[i] {
                    continue;
                }
                let block = match waiting[i].take() {
                    Some(block) => block,
                    None => fetch(s, crate::protocol::next_height(height))?,
                };
                require(
                    block.strand() == s && block.height() == crate::protocol::next_height(height),
                    "wrong branch block",
                )?;
                if !next.ready(block.master()) {
                    waiting[i] = Some(block);
                    continue;
                }
                if let Some(peer) = peer {
                    next.ledger_mut(s)
                        .recover_witnesses(peer.ledger(s), &block)?;
                }
                let work = next.ledger(s).difficulty()?;
                next.append(block, engine, now)?;
                added = added
                    .checked_add(u128::from(work))
                    .ok_or(Error("branch work overflow"))?;
                advanced = true;
            }
            require(advanced, "unresolved ticket side references")?;
        }
        for s in Strand::all() {
            let i = s.index();
            next.ledger(s).finish_branch(fork.heights[i])?;
            // Recheck a replaced history before adoption. Simple extensions
            // already check each new master and every period seal.
            if fork.ancestors[i] != self.ledger(s).height()
                || (fork.ancestors[i] == 0 && fork.heights[i] != 0)
            {
                next.ledger(s).audit_live_supply()?;
            }
        }
        require(added > removed, "insufficient branch work")?;
        if next.older.iter().any(|ids| !ids.is_empty()) {
            next.refresh_older();
        }
        next.refresh_ages();
        Ok(next)
    }
}

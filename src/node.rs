//! A node runs all eight ledgers locally. It never initiates mining or
//! opens any connections. Its owner supplies isolated transport links.
mod admission;
pub use admission::RelayQuote;
pub(crate) mod choice;
mod ferries;
pub(crate) use ferries::FerryReceipt;
pub use ferries::{FerryProposal, FerryReputation, FerryService};
mod ferry_evidence;
mod funding;
mod history;
pub(crate) mod maturity;
#[cfg(all(test, feature = "paid-checkpoints"))]
mod payment_tests;
pub use funding::FundingMode;
use funding::{Checked, FundingCache};
pub(crate) mod templates;
use crate::block::Block;
use crate::codec::Encode;
use crate::ledger::Ledger;
use crate::output::Address;
use crate::protocol::{STRANDS, Strand};
use crate::relay::{
    Direction, Dispatch, Forward, Inventory, MAX_INVENTORY, Packet, Peer, Phase, Reputation, Router,
};
use crate::ticket::{Difficulties, RandomX, Solution, Tips, VerifyWork};
use crate::transaction::{Effects, Transaction};
use crate::{Error, Hash, Result, require};
pub(crate) use history::{Fork, History};
pub use maturity::SideConfirmations;
use rand_core::OsRng;
use std::collections::BTreeMap;
use std::sync::Arc;
use templates::{Agreement, Signer};

struct Pending {
    tx: Arc<Transaction>,
    embargo: Option<u64>,
    bytes: usize,
    // First public template window, never the private stem arrival time.
    advertised: Option<u64>,
    funding: Option<Checked>,
}

#[derive(Default)]
struct Pool {
    entries: BTreeMap<Hash, Pending>,
    public_usage: admission::Usage,
    stem_usage: admission::Usage,
    effects: Effects,
    agreement: Agreement,
}

impl Pool {
    fn public(&self, id: &Hash) -> Option<&Arc<Transaction>> {
        self.entries
            .get(id)
            .filter(|p| p.embargo.is_none())
            .map(|p| &p.tx)
    }
}

pub struct Node {
    pub(crate) history: History,
    pools: [Pool; STRANDS],
    router: Router,
    signer: Signer,
    halt: Option<crate::SafetyProof>,
    announce_halt: bool,
    funding_mode: FundingMode,
    funding: [FundingCache; STRANDS],
    #[cfg(feature = "zerosync")]
    pub(crate) checkpoint: Option<crate::zerosync::Checkpoint>,
}

/// One part of an atomic multichain replacement. An empty suffix rolls
/// the strand back to its ancestor if the combined candidate wins.
pub struct Branch {
    pub strand: Strand,
    pub ancestor: u64,
    pub blocks: Vec<Block>,
}

impl Default for Node {
    fn default() -> Self {
        Self::new()
    }
}

impl Node {
    pub fn new() -> Self {
        Self {
            history: History::new(),
            pools: std::array::from_fn(|_| Pool::default()),
            router: Router::default(),
            signer: Signer::new(),
            halt: None,
            announce_halt: false,
            funding_mode: FundingMode::Off,
            funding: Default::default(),
            #[cfg(feature = "zerosync")]
            checkpoint: None,
        }
    }

    pub fn from_ledgers(ledgers: [Ledger; STRANDS]) -> Result<Self> {
        Ok(Self::with_history(History::from_ledgers(ledgers, None)?))
    }

    pub(crate) fn with_history(history: History) -> Self {
        Self {
            history,
            ..Self::new()
        }
    }

    pub fn halt_proof(&self) -> Option<&crate::SafetyProof> {
        self.halt.as_ref()
    }

    pub fn report(&mut self, proof: crate::SafetyProof) -> Result<()> {
        proof.verify(self)?;
        self.halt.get_or_insert(proof);
        self.pools = std::array::from_fn(|_| Pool::default());
        #[cfg(feature = "zerosync")]
        {
            self.checkpoint = None;
        }
        Ok(())
    }

    pub(crate) fn ensure_running(&self) -> Result<()> {
        require(self.halt.is_none(), "node halted by verified safety proof")
    }

    // Test only committed balances. A rejected candidate can never trigger
    // a halt. On a mismatch repeat the audit through the peer verifier.
    pub(crate) fn guard_supply(&mut self) -> Result<()> {
        self.ensure_running()?;
        for strand in Strand::all() {
            let chain = self.ledger(strand);
            if chain.check_pool_tip().is_err() {
                self.report(crate::SafetyProof::accounting(chain))?;
                self.announce_halt = true;
                return Err(Error("halted on inconsistent accepted balances"));
            }
        }
        Ok(())
    }

    pub(crate) fn take_halt_notice(&mut self) -> Option<crate::SafetyProof> {
        if std::mem::take(&mut self.announce_halt) {
            return self.halt;
        }
        None
    }

    pub fn ledger(&self, strand: Strand) -> &Ledger {
        self.history.ledger(strand)
    }

    pub fn set_slave_window(&mut self, strand: Strand, heights: u64) -> Result<()> {
        self.history.ledger_mut(strand).set_slave_window(heights)
    }

    #[cfg(feature = "paid-checkpoints")]
    pub fn set_zerosync_window(&mut self, strand: Strand, heights: u64) -> Result<()> {
        self.history.ledger_mut(strand).set_zerosync_window(heights)
    }

    pub(crate) fn refill(&mut self, refill: crate::ledger::Refill) -> Result<()> {
        self.history.ledger_mut(refill.strand).refill(refill)
    }

    pub fn tips(&self) -> Tips {
        self.history.tips()
    }

    pub fn retained_work(&self) -> Result<u128> {
        self.history.work()
    }

    pub fn difficulties(&self) -> Result<Difficulties> {
        self.ensure_running()?;
        let mut result = [0; STRANDS];
        for strand in Strand::all() {
            result[strand.index()] = self.ledger(strand).difficulty()?;
        }
        Ok(result)
    }

    pub fn connect(&mut self, peer: Peer, direction: Direction) -> Result<()> {
        self.router.connect(peer, direction)
    }

    pub fn disconnect(&mut self, peer: Peer) {
        self.router.disconnect(peer);
        self.drop_templates();
    }

    pub fn reputation(&self, peer: Peer) -> Option<Reputation> {
        self.router.reputation(peer)
    }

    pub fn strand_reputation(&self, peer: Peer, strand: Strand) -> Reputation {
        self.router.strand_reputation(peer, strand)
    }

    /// Fill unused ticket slots by public fee rate across all strands.
    /// Closed groups collected locally can be supplied before the search.
    pub fn renewal_candidates(&self, local: impl IntoIterator<Item = Hash>) -> Vec<Hash> {
        let mut ids = std::collections::BTreeSet::new();
        let mut bids: Vec<_> = self
            .pools
            .iter()
            .flat_map(|pool| pool.entries.values())
            .filter(|entry| entry.embargo.is_none())
            .filter_map(|entry| {
                let id = entry.tx.renewal_commitment()?;
                Some((id, (entry.tx.fee(), entry.bytes)))
            })
            .collect();
        bids.sort_by(|a, b| templates::bid_order(a.1, b.1));
        for id in local.into_iter().chain(bids.into_iter().map(|(id, _)| id)) {
            ids.insert(id);
            if ids.len() == crate::ticket::MAX_RENEWALS {
                break;
            }
        }
        ids.into_iter().collect()
    }

    pub fn inventory(&self, strand: Strand) -> Inventory {
        let pool = &self.pools[strand.index()];
        Inventory::new(
            strand,
            pool.entries
                .iter()
                .filter_map(|(&id, p)| p.embargo.is_none().then_some(id)),
        )
    }

    pub fn observe(&mut self, peer: Peer, advertised: &Inventory) -> Result<()> {
        let pool = &self.pools[advertised.strand.index()];
        let remote = Inventory::new(
            advertised.strand,
            advertised
                .ids()
                .iter()
                .copied()
                .filter(|id| pool.entries.get(id).is_none_or(|p| p.embargo.is_none())),
        );
        self.router
            .observe(peer, &self.inventory(advertised.strand), &remote)
    }

    pub fn public_transaction(&self, strand: Strand, id: &Hash) -> Option<&Transaction> {
        self.pools[strand.index()].public(id).map(Arc::as_ref)
    }

    pub fn submit(&mut self, tx: Transaction, now_ms: u64) -> Result<Option<Dispatch>> {
        let packet = Packet {
            phase: Phase::Stem,
            transaction: Arc::new(tx),
        };
        self.relay(None, packet, now_ms)
    }

    pub fn receive(&mut self, from: Peer, packet: Packet, now_ms: u64) -> Result<Option<Dispatch>> {
        self.router.check(from)?;
        self.relay(Some(from), packet, now_ms)
    }

    fn relay(&mut self, from: Option<Peer>, packet: Packet, now: u64) -> Result<Option<Dispatch>> {
        self.guard_supply()?;
        let strand = packet.transaction.strand();
        let pool = &mut self.pools[strand.index()];
        let id = packet.transaction.id();
        let chain = self.history.ledger(strand);
        if let Some(known) = pool.entries.get(&id) {
            // A looped stem or an observed broadcast ends the embargo.
            if from.is_some() && known.embargo.is_some() {
                if pool.promote(chain, id)? {
                    self.router.retain(strand, |id| pool.public(id).is_some());
                }
                self.router.diffuse(strand, id, from, now, &mut OsRng);
            }
            return Ok(None);
        }
        let forward = match packet.phase {
            Phase::Stem => self.router.forward(from, now, &mut OsRng),
            Phase::Fluff => Forward::Fluff,
        };
        match forward {
            Forward::Stem { to, embargo } => {
                pool.insert(chain, packet.transaction.clone(), Some(embargo))?;
                Ok(Some(Dispatch { to, packet }))
            }
            Forward::Fluff => {
                if pool.insert(chain, packet.transaction, None)? {
                    self.router.retain(strand, |id| pool.public(id).is_some());
                }
                self.router.diffuse(strand, id, from, now, &mut OsRng);
                Ok(None)
            }
        }
    }

    /// Drive fail-safe embargoes and randomized per-link diffusion batches.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Dispatch> {
        if self.guard_supply().is_err() {
            return Vec::new();
        }
        for strand in Strand::all() {
            let pool = &mut self.pools[strand.index()];
            pool.agreement.expire(now_ms);
            let expired: Vec<_> = pool
                .entries
                .iter()
                .filter_map(|(&id, p)| p.embargo.is_some_and(|time| time <= now_ms).then_some(id))
                .collect();
            let mut evicted = false;
            for id in expired {
                if let Ok(changed) = pool.promote(self.history.ledger(strand), id) {
                    evicted |= changed;
                    self.router.diffuse(strand, id, None, now_ms, &mut OsRng);
                }
            }
            if evicted {
                self.router.retain(strand, |id| pool.public(id).is_some());
            }
        }
        self.router
            .flush(now_ms)
            .into_iter()
            .filter_map(|(to, strand, id)| {
                let tx = self.pools[strand.index()].public(&id)?;
                Some(Dispatch {
                    to,
                    packet: Packet {
                        phase: Phase::Fluff,
                        transaction: tx.clone(),
                    },
                })
            })
            .collect()
    }

    /// Only the payout address is needed, even with no public payments.
    pub fn assemble(
        &self,
        solution: Solution,
        timestamp: u64,
        miner: impl Into<Address>,
    ) -> Result<Block> {
        self.ensure_running()?;
        let miner = miner.into();
        let strand = solution.strand();
        let chain = self.ledger(strand);
        require(
            solution.ticket().parent(strand) == chain.tip(),
            "stale ticket",
        )?;
        require(
            Strand::all()
                .into_iter()
                .all(|s| self.history.knows(s, &solution.ticket().parent(s))),
            "unknown ticket side reference",
        )?;
        let tips = Strand::all().map(|s| solution.ticket().parent(s));
        #[cfg(feature = "paid-checkpoints")]
        let solution = {
            let mut solution = solution;
            if let Some(proof) = solution.candidate.receipt.as_deref() {
                require(
                    proof.id() == solution.ticket().checkpoint
                        && self.history.checkpoint_coverage(&tips, proof)?
                            == solution.ticket().covered,
                    "wrong ticket checkpoint",
                )?;
                solution.candidate.prover_reward =
                    chain.claim_amount(proof, solution.ticket().covered);
                solution.candidate.attach = chain
                    .active_checkpoint()
                    .is_none_or(|old| old.id() != proof.id());
            }
            solution
        };
        let ages = self.history.ticket_ages(strand, chain.next_height(), tips);
        #[cfg(feature = "paid-checkpoints")]
        let pays_prover = solution.candidate.prover_reward > 0;
        #[cfg(not(feature = "paid-checkpoints"))]
        let pays_prover = false;
        let (packing, _) = self.pools[strand.index()].select(
            chain,
            solution.extra_bytes(),
            pays_prover,
            solution.ticket().renewals(),
            ages,
        );
        let block = Block::assemble(solution, timestamp, miner, packing, &mut OsRng)?;
        #[cfg(feature = "paid-checkpoints")]
        chain.resolve_checkpoint(block.master(), block.checkpoint_statement())?;
        // Every selected payment passed its own trail check at admission.
        // A new tip or stricter side confirmations recheck the pool. Only
        // a combination or stricter ticket can add constraints here.
        // Acceptance always validates the entire block independently.
        if block.master().payment_count() > 1 || ages.stricter_than(chain.next_spend_ages()) {
            chain.check_trail_with_ages(block.transactions(), ages)?;
        }
        let bytes = block.bytes().len();
        block.check_sender_budget(bytes, chain.weight_baseline())?;
        require(
            bytes <= block.master().weight_limit(chain.weight_limit()),
            "assembled block exceeds weight",
        )?;
        Ok(block)
    }

    pub fn accept(&mut self, block: Block, engine: &mut RandomX, now_sec: u64) -> Result<()> {
        self.accept_with(block, engine, now_sec)
    }

    pub(crate) fn accept_with(
        &mut self,
        block: Block,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        self.guard_supply()?;
        let strand = block.strand();
        if let Some(omission) = self.omission(&block) {
            // Validate on a private candidate before recording a local delay.
            self.history.clone().append(block, engine, now)?;
            return self.review(vec![omission]);
        }
        let positions = self.pending_positions(&block);
        let ancestor = self.ledger(strand).height();
        let before = Strand::all().map(|s| self.ledger(s).next_spend_ages());
        self.history.append(block, engine, now)?;
        self.guard_supply()?;
        #[cfg(feature = "zerosync")]
        self.retain_zerosync();
        for side in Strand::all() {
            if side != strand
                && self
                    .ledger(side)
                    .next_spend_ages()
                    .stricter_than(before[side.index()])
            {
                self.recheck(side, self.ledger(side).height(), false);
            }
        }
        self.confirm_positions(strand, positions);
        self.recheck(strand, ancestor, false);
        Ok(())
    }

    fn recheck(&mut self, strand: Strand, ancestor: u64, replaced: bool) {
        self.refresh_funding(strand, ancestor, replaced);
        let pool = &mut self.pools[strand.index()];
        pool.recheck(self.history.ledger(strand));
        self.router.retain(strand, |id| pool.public(id).is_some());
    }

    pub fn reorganize(
        &mut self,
        strand: Strand,
        ancestor: u64,
        blocks: Vec<Block>,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<()> {
        self.reorganize_with(strand, ancestor, blocks, engine, now_sec)
    }

    pub(crate) fn reorganize_with(
        &mut self,
        strand: Strand,
        ancestor: u64,
        blocks: Vec<Block>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        self.reorganize_many_with(
            vec![Branch {
                strand,
                ancestor,
                blocks,
            }],
            engine,
            now,
        )
    }

    /// Validate all replacement suffixes together. Unlisted strands stay put.
    pub fn reorganize_many(
        &mut self,
        branches: Vec<Branch>,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<()> {
        self.reorganize_many_with(branches, engine, now_sec)
    }

    pub(crate) fn reorganize_many_with(
        &mut self,
        branches: Vec<Branch>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        self.guard_supply()?;
        let mut ancestors = self.history.heights();
        let mut heights = ancestors;
        let multiple = branches.len() > 1;
        let mut pending: [Option<std::vec::IntoIter<Block>>; STRANDS] = Default::default();
        for branch in branches {
            let i = branch.strand.index();
            require(pending[i].is_none(), "duplicate branch strand")?;
            ancestors[i] = branch.ancestor;
            heights[i] = crate::protocol::advance(branch.ancestor, branch.blocks.len() as u64)
                .ok_or(Error("branch beyond retained history"))?;
            pending[i] = Some(branch.blocks.into_iter());
        }
        let fork = Fork { ancestors, heights };
        let mut omissions = Vec::new();
        let next = self.history.replace(
            &fork,
            None,
            |s, _| {
                let block = pending[s.index()]
                    .as_mut()
                    .and_then(Iterator::next)
                    .ok_or(Error("missing branch block"))?;
                omissions.extend(self.omission(&block));
                Ok(block)
            },
            #[cfg(feature = "paid-checkpoints")]
            |_, _| Err(Error("branch requires a pruned checkpoint slave")),
            engine,
            now,
        )?;
        // Independent additions could otherwise pay for an unnecessary
        // rollback. Apply the same comparison used by peer synchronization.
        if multiple && ancestors != self.history.heights() {
            require(
                choice::best(&next, &self.history)?.is_none(),
                "replacement discards compatible work",
            )?;
        }
        self.review(omissions)?;
        self.install(fork, next)
    }

    pub(crate) fn install(&mut self, fork: Fork, next: History) -> Result<()> {
        self.guard_supply()?;
        for strand in Strand::all() {
            next.ledger(strand).check_pool_tip()?;
        }
        let previous = std::mem::replace(&mut self.history, next);
        #[cfg(feature = "zerosync")]
        self.retain_zerosync();
        for strand in Strand::all() {
            let old = previous.ledger(strand);
            if old.tip() == self.ledger(strand).tip() {
                if self
                    .ledger(strand)
                    .next_spend_ages()
                    .stricter_than(old.next_spend_ages())
                {
                    self.recheck(strand, old.height(), false);
                }
                continue;
            }
            let ancestor = fork.ancestors[strand.index()];
            self.recheck(strand, ancestor, ancestor != old.height());
            if ancestor == old.height() {
                continue;
            }
            // Only transactions still locally available can be requeued.
            let pool = &mut self.pools[strand.index()];
            for tx in old
                .payment_blocks()
                .filter(|b| old.rank(b.height()) > old.rank(ancestor))
                .flat_map(Block::transactions)
            {
                let _ = pool.insert(self.history.ledger(strand), Arc::new(tx.clone()), None);
            }
            self.router.retain(strand, |id| pool.public(id).is_some());
        }
        Ok(())
    }
}

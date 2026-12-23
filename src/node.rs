//! A node runs all eight ledgers locally. It never initiates mining or
//! opens any connections. Its owner supplies isolated transport links.
pub(crate) mod choice;
mod funding;
mod history;
pub use funding::FundingMode;
use funding::{Checked, FundingCache};
pub(crate) mod templates;
use crate::block::{Block, Packing};
use crate::codec::Encode;
use crate::ledger::Ledger;
use crate::output::Address;
use crate::protocol::{STRANDS, Strand};
use crate::relay::{
    Direction, Dispatch, Forward, Inventory, MAX_INVENTORY, Packet, Peer, Phase, Reputation, Router,
};
use crate::ticket::{Difficulties, RandomX, Solution, Tips, VerifyWork};
use crate::transaction::{Effects, Transaction};
use crate::wallet::Wallet;
use crate::{Error, Hash, Result, require};
pub use choice::SideConfirmations;
pub(crate) use history::{Fork, History};
use rand_core::OsRng;
use std::collections::BTreeMap;
use std::sync::Arc;
use templates::{Agreement, Signer};

const POOL_BYTES: usize = 64 * 1024 * 1024;

/// An address suffices if the selected payments meet the minimum. Supplying
/// a wallet also authorizes zero-fee transfers back to that wallet.
pub struct Miner<'a> {
    address: Address,
    wallet: Option<&'a Wallet>,
}

impl From<Address> for Miner<'_> {
    fn from(address: Address) -> Self {
        Self {
            address,
            wallet: None,
        }
    }
}

impl<'a> From<&'a Wallet> for Miner<'a> {
    fn from(wallet: &'a Wallet) -> Self {
        Self {
            address: wallet.address(),
            wallet: Some(wallet),
        }
    }
}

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
    bytes: usize,
    effects: Effects,
    agreement: Agreement,
}

impl Pool {
    fn insert(
        &mut self,
        chain: &Ledger,
        tx: Arc<Transaction>,
        embargo: Option<u64>,
    ) -> Result<Hash> {
        let bytes = tx.bytes().len();
        let id = tx.id();
        require(!self.entries.contains_key(&id), "already in pool")?;
        require(
            self.entries.len() < MAX_INVENTORY && bytes <= POOL_BYTES - self.bytes,
            "pool full",
        )?;
        let limit = if tx.signed_payments() == crate::transaction::BATCH_SIZE {
            chain.weight_limit().max(crate::block::BATCH_BLOCK_FLOOR)
        } else {
            chain.weight_limit()
        };
        require(bytes <= limit, "transaction too heavy")?;
        let effects = tx.verify(chain)?;
        chain.check_payment_trail([tx.as_ref()])?;
        self.effects.merge(effects)?;
        self.bytes += bytes;
        self.entries.insert(
            id,
            Pending {
                tx,
                embargo,
                bytes,
                advertised: None,
                funding: None,
            },
        );
        Ok(id)
    }

    fn public(&self, id: &Hash) -> Option<&Arc<Transaction>> {
        self.entries
            .get(id)
            .filter(|p| p.embargo.is_none())
            .map(|p| &p.tx)
    }

    // Recheck the new spend context, especially activation, deadlines,
    // removed commitments and ring references changed by a reorganization.
    fn recheck(&mut self, chain: &Ledger) {
        let old = std::mem::take(self);
        for pending in old.entries.into_values() {
            if let Ok(id) = self.insert(chain, pending.tx, pending.embargo) {
                let entry = self.entries.get_mut(&id).expect("just inserted");
                entry.advertised = pending.advertised;
                entry.funding = pending.funding;
            }
        }
    }

    fn select(&self, chain: &Ledger, proof_bytes: usize) -> Packing {
        let (mut selected, reserved) = self.reserved(chain, proof_bytes);
        let mut available: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(id, p)| (p.embargo.is_none() && !reserved.contains(id)).then_some(p))
            .collect();
        available.sort_by(|a, b| {
            let left = u128::from(a.tx.fee()) * b.bytes as u128;
            let right = u128::from(b.tx.fee()) * a.bytes as u128;
            right.cmp(&left)
        });
        for p in available {
            selected.push_public(&p.tx, p.bytes);
        }
        selected
    }
}

pub struct Node {
    pub(crate) history: History,
    pools: [Pool; STRANDS],
    router: Router,
    signer: Signer,
    halt: Option<crate::SafetyProof>,
    funding_mode: FundingMode,
    funding: [FundingCache; STRANDS],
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
            funding_mode: FundingMode::Off,
            funding: Default::default(),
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
        Ok(())
    }

    pub(crate) fn ensure_running(&self) -> Result<()> {
        require(self.halt.is_none(), "node halted by verified safety proof")
    }

    pub fn ledger(&self, strand: Strand) -> &Ledger {
        self.history.ledger(strand)
    }

    pub fn set_slave_window(&mut self, strand: Strand, heights: u64) -> Result<()> {
        self.history.ledger_mut(strand).set_slave_window(heights)
    }

    pub(crate) fn refill(&mut self, block: Block) -> Result<()> {
        self.history.ledger_mut(block.strand()).refill(block)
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
        self.ensure_running()?;
        let strand = packet.transaction.strand();
        let pool = &mut self.pools[strand.index()];
        let id = packet.transaction.id();
        if let Some(known) = pool.entries.get_mut(&id) {
            // A looped stem or an observed broadcast ends the embargo.
            if from.is_some() && known.embargo.take().is_some() {
                self.router.diffuse(strand, id, from, now, &mut OsRng);
            }
            return Ok(None);
        }
        let forward = match packet.phase {
            Phase::Stem => self.router.forward(from, now, &mut OsRng),
            Phase::Fluff => Forward::Fluff,
        };
        let chain = self.history.ledger(strand);
        match forward {
            Forward::Stem { to, embargo } => {
                pool.insert(chain, packet.transaction.clone(), Some(embargo))?;
                Ok(Some(Dispatch { to, packet }))
            }
            Forward::Fluff => {
                pool.insert(chain, packet.transaction, None)?;
                self.router.diffuse(strand, id, from, now, &mut OsRng);
                Ok(None)
            }
        }
    }

    pub(crate) fn rebase_clock(&mut self, elapsed: u64) {
        self.router.rebase_clock(elapsed);
        // Renew the local signing key before reusing round numbers.
        self.signer = templates::Signer::new();
        for pool in &mut self.pools {
            pool.agreement = templates::Agreement::default();
            for entry in pool.entries.values_mut() {
                if let Some(deadline) = entry.embargo.as_mut() {
                    *deadline = deadline.saturating_sub(elapsed);
                }
                if entry.advertised.is_some() {
                    entry.advertised = Some(0);
                }
            }
        }
    }

    /// Drive fail-safe embargoes and randomized per-link diffusion batches.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Dispatch> {
        if self.halt.is_some() {
            return Vec::new();
        }
        for pool in &mut self.pools {
            pool.agreement.expire(now_ms);
            for (&id, pending) in &mut pool.entries {
                if pending.embargo.is_some_and(|time| time <= now_ms) {
                    pending.embargo = None;
                    self.router
                        .diffuse(pending.tx.strand(), id, None, now_ms, &mut OsRng);
                }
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

    /// Assemble from the local public mempool and any required miner payments.
    pub fn assemble<'a>(
        &self,
        solution: Solution,
        timestamp: u64,
        miner: impl Into<Miner<'a>>,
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
        let mut packing = self.pools[strand.index()].select(chain, solution.extra_bytes());
        let missing = packing.missing_payments();
        if missing > 0 {
            let wallet = miner
                .wallet
                .ok_or(Error("miner wallet required for missing payments"))?;
            let pending = &self.pools[strand.index()].effects.images;
            for tx in wallet.mining_payments(chain, missing, pending)? {
                require(
                    packing.push(&tx, tx.bytes().len()),
                    "required payments exceed block weight",
                )?;
            }
        }
        let block = Block::assemble(solution, timestamp, miner.address, packing, &mut OsRng)?;
        chain.check_payment_trail(block.transactions())?;
        require(
            block.bytes().len() <= block.master().weight_limit(chain.weight_limit()),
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
        self.ensure_running()?;
        let strand = block.strand();
        if let Some(omission) = self.omission(&block) {
            // Validate on a private candidate before recording a local delay.
            self.history.clone().append(block, engine, now)?;
            return self.review(vec![omission]);
        }
        let positions = self.pending_positions(&block);
        let ancestor = self.ledger(strand).height();
        self.history.append(block, engine, now)?;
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
        self.ensure_running()?;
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
        self.install(fork, next);
        Ok(())
    }

    pub(crate) fn install(&mut self, fork: Fork, next: History) {
        let previous = std::mem::replace(&mut self.history, next);
        for strand in Strand::all() {
            let old = previous.ledger(strand);
            if old.tip() == self.ledger(strand).tip() {
                continue;
            }
            let ancestor = fork.ancestors[strand.index()];
            self.recheck(strand, ancestor, ancestor != old.height());
            if ancestor == old.height() {
                continue;
            }
            // Only transactions still locally available can be requeued.
            for tx in old
                .blocks()
                .filter(|b| old.rank(b.height()) > old.rank(ancestor))
                .flat_map(Block::transactions)
            {
                let _ = self.pools[strand.index()].insert(
                    self.history.ledger(strand),
                    Arc::new(tx.clone()),
                    None,
                );
            }
        }
    }
}

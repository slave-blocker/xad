//! One strand's active chain. No initial balance, premined rewards or test
//! acceptance path is available in normal builds.
mod boundary;
mod compact;
mod ferries;
pub use ferries::{FERRY_CHOICES, FERRY_ROUND_BLOCKS, FerryRound};
mod live;
mod pools;
mod replay;
mod storage;
mod trail;
pub(crate) use trail::FundingPayment;
pub use trail::{Spend, SpendPool, TrailReport};

use crate::amount::DecimalScale;
use crate::block::{Block, SignedMaster, Slave};
use crate::crypto::curve::Compressed;
use crate::difficulty::{History, Sample};
use crate::output::{Output, RingRecord};
use crate::protocol::{
    GENESIS_BLOCKS, GenesisBlock, HISTORY_LIMIT, OutputId, RETAIN, REWARD_AGE, SPEND_AGE, STRANDS,
    SpendAges, Strand,
};
use crate::ticket::VerifyWork;
use crate::transaction::{Effects, FerryState, Transaction, View};
use crate::{Error, Hash, Result, require};
use boundary::Boundary;
pub use compact::StorageStats;
use compact::Stored;
#[cfg(test)]
pub(crate) use compact::{check_pruned_batch, check_pruned_registration};
pub use live::LiveSupply;
pub use pools::{PoolLedger, Supply};
pub use replay::{Replay, SegmentReport};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, OnceLock};
pub use storage::Pins;

#[derive(Clone)]
struct Entry {
    #[cfg(feature = "paid-checkpoints")]
    checkpoint: Option<crate::zerosync::ReceiptRef>,
    #[cfg(feature = "paid-checkpoints")]
    settled: Option<crate::zerosync::ReceiptRef>,
    block: Stored,
    id: Hash,
    sample: Sample,
}

#[derive(Clone)]
pub struct Ledger {
    strand: Strand,
    height: u64,
    tip: Hash,
    work: u128,
    // Wallet/relay preview from the current eight tips. Block validation
    // always supplies its own independently checked ticket context.
    next_ages: SpendAges,
    history: History,
    entries: VecDeque<Entry>,
    // Canonical IDs, including sealed boundary IDs, survive slave pruning.
    positions: HashMap<Hash, u64>,
    pools: PoolLedger,
    trail: trail::Trail,
    window: u64,
    images: BTreeMap<Compressed, u64>,
    keys: BTreeMap<Compressed, u64>,
    locks: BTreeMap<OutputId, u64>,
    // Both registration and redemption happen within one spending period.
    seats: BTreeMap<OutputId, FerryState>,
    ferry_round: OnceLock<Result<Arc<FerryRound>>>,
    // At most one active proof from the previous cutoff and one set being
    // prepared for the next cutoff. Only a historical replay opens witnesses.
    retained: Option<Arc<Boundary>>,
    pending: Option<Arc<Boundary>>,
    replaying: bool,
}

impl Ledger {
    /// Confirmed in an earlier master on this branch, still available.
    pub fn ferry_registered(&self, id: OutputId) -> bool {
        self.ferry_state(id) == Some(FerryState::Registered)
    }

    pub fn ferry_redeemed(&self, id: OutputId) -> bool {
        self.ferry_state(id) == Some(FerryState::Redeemed)
    }

    pub fn ferry_seats(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.seats
            .iter()
            .filter_map(|(&id, &state)| (state == FerryState::Registered).then_some(id))
    }

    pub fn genesis_block(strand: Strand) -> &'static GenesisBlock {
        &GENESIS_BLOCKS[strand.index()]
    }

    pub fn genesis(strand: Strand) -> Hash {
        static IDS: OnceLock<[Hash; STRANDS]> = OnceLock::new();
        IDS.get_or_init(|| GENESIS_BLOCKS.map(|block| block.id()))[strand.index()]
    }

    pub fn new(strand: Strand) -> Self {
        Self {
            strand,
            height: 0,
            tip: Self::genesis(strand),
            work: 0,
            next_ages: SpendAges::default(),
            history: History::default(),
            entries: VecDeque::new(),
            positions: HashMap::new(),
            pools: PoolLedger::default(),
            trail: trail::Trail::default(),
            window: HISTORY_LIMIT,
            images: BTreeMap::new(),
            keys: BTreeMap::new(),
            locks: BTreeMap::new(),
            seats: BTreeMap::new(),
            ferry_round: OnceLock::new(),
            retained: None,
            pending: None,
            replaying: false,
        }
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn checkpoint_at(&self, h: u64) -> Option<&crate::zerosync::Checkpoint> {
        self.entry(h).and_then(|e| e.checkpoint.as_deref())
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn current_receipt(&self) -> Option<&crate::zerosync::ReceiptRef> {
        self.entries
            .back()
            .and_then(|e| e.checkpoint.as_ref())
            .or_else(|| {
                self.retained
                    .as_deref()
                    .or_else(|| self.historical())
                    .and_then(|b| b.checkpoint.as_ref())
            })
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn active_checkpoint(&self) -> Option<&crate::zerosync::Checkpoint> {
        self.current_receipt().map(Arc::as_ref)
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn settled_at(&self, h: u64) -> Option<&crate::zerosync::Checkpoint> {
        if h != 0 && h == self.floor() {
            return self.boundary()?.settled.as_deref();
        }
        self.entry(h).and_then(|e| e.settled.as_deref())
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn settled(&self) -> Option<&crate::zerosync::ReceiptRef> {
        self.entries
            .back()
            .and_then(|e| e.settled.as_ref())
            .or_else(|| {
                self.retained
                    .as_deref()
                    .or_else(|| self.historical())
                    .and_then(|b| b.settled.as_ref())
            })
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn claim_amount(&self, proof: &crate::zerosync::Checkpoint, covered: u64) -> u64 {
        if self.strand == proof.paying_strand()
            && self
                .settled()
                .is_none_or(|old| old.checkpoints() < proof.checkpoints())
        {
            covered
        } else {
            0
        }
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn resolve_checkpoint<'a>(
        &'a self,
        block: &'a SignedMaster,
    ) -> Result<Option<&'a crate::zerosync::ReceiptRef>> {
        let id = block.checkpoint_id();
        if id == [0; 32] {
            require(
                block.attachment.is_none()
                    && block.checkpoint_coverage() == 0
                    && block.prover_reward() == 0,
                "invalid empty checkpoint",
            )?;
            return Ok(None);
        }
        let old = self.current_receipt();
        let same = old.is_some_and(|prior| prior.id() == id);
        require(
            same == block.attachment.is_none(),
            "missing or redundant checkpoint proof",
        )?;
        let proof = block
            .attachment
            .as_ref()
            .or(old)
            .ok_or(Error("missing checkpoint receipt"))?;
        require(proof.id() == id, "wrong checkpoint ID")?;
        if let Some(settled) = self.settled() {
            require(
                settled.id() == id
                    || proof.checkpoints() > settled.checkpoints()
                        && proof.chainwork() > settled.chainwork(),
                "checkpoint already superseded",
            )?;
        }
        require(
            self.claim_amount(proof, block.checkpoint_coverage()) == block.prover_reward(),
            "wrong checkpoint issuance",
        )?;
        Ok(Some(proof))
    }

    pub fn strand(&self) -> Strand {
        self.strand
    }
    pub fn height(&self) -> u64 {
        self.height
    }

    /// Public numbers restart at one after each pair of periods.
    pub fn number(&self) -> u64 {
        crate::protocol::block_number(self.height)
    }

    pub fn anchor_at(&self, height: u64) -> Option<Hash> {
        self.master(height)?;
        self.master(crate::protocol::previous_period(height) + 1)
            .map(SignedMaster::parent)
    }

    fn boundary(&self) -> Option<&Boundary> {
        self.retained.as_deref().or_else(|| self.historical())
    }

    pub(crate) fn floor(&self) -> u64 {
        self.boundary().map_or(0, |b| b.height)
    }

    // Replay can use the authenticated parent at rank zero. Never put it in
    // positions: the confirmation index has rows only for retained masters.
    #[cfg(feature = "zerosync")]
    pub(crate) fn checkpoint_block_id(&self, height: u64, replay: bool) -> Option<Hash> {
        if (replay || self.replaying) && height != 0 && height == self.floor() {
            // start_replay checked the seal. The first retained master
            // preserves it after the ledger advances beyond that parent.
            return Some(
                self.entries
                    .front()
                    .map_or(self.tip, |e| e.block.master().parent()),
            );
        }
        self.block_id(height)
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn checkpoint_position(&self, id: &Hash, replay: bool) -> Option<u64> {
        self.position(id).or_else(|| {
            let floor = self.floor();
            (self.checkpoint_block_id(floor, replay) == Some(*id)).then_some(floor)
        })
    }

    #[cfg(feature = "zerosync")]
    pub(crate) fn checkpoint_time(&self, height: u64) -> Option<u64> {
        if height == 0 {
            return Some(0);
        }
        if height == self.floor() {
            return self.boundary()?.history.last_timestamp();
        }
        self.master(height).map(SignedMaster::timestamp)
    }

    /// Position relative to the oldest independently validated parent.
    pub(crate) fn rank(&self, height: u64) -> Option<u64> {
        if height == self.floor() {
            return Some(0);
        }
        self.entry(height)?;
        crate::protocol::distance(self.floor(), height)
    }

    pub(crate) fn can_finish(&self, ancestor: u64, new_tip: u64) -> bool {
        let Some(kept) = self.rank(ancestor) else {
            return false;
        };
        let Some(added) = crate::protocol::distance(ancestor, new_tip) else {
            return false;
        };
        self.retained.is_none() || kept + added >= RETAIN
    }

    pub fn first_height(&self) -> u64 {
        self.masters().next().map_or(1, SignedMaster::height)
    }

    pub fn resolve_number(&self, number: u64) -> Option<u64> {
        if !(1..=HISTORY_LIMIT).contains(&number) {
            return None;
        }
        let start = crate::protocol::block_number(self.first_height());
        let index = (number + HISTORY_LIMIT - start) % HISTORY_LIMIT;
        self.entries
            .get(index as usize)
            .map(|e| e.block.master().height())
    }

    /// For schedule previews only. Prefer a retained master. Otherwise
    /// return the next occurrence of the requested public number.
    pub fn scheduled_height(&self, number: u64) -> Option<u64> {
        if number == 0 {
            return Some(0);
        }
        if number > HISTORY_LIMIT {
            return None;
        }
        self.resolve_number(number).or_else(|| {
            let next = self.next_height();
            let offset =
                (number + HISTORY_LIMIT - crate::protocol::block_number(next)) % HISTORY_LIMIT;
            crate::protocol::advance(next, offset)
        })
    }

    pub fn next_height(&self) -> u64 {
        crate::protocol::next_height(self.height)
    }

    /// The sealed parent immediately before the current payment period.
    pub fn period_anchor(&self) -> Hash {
        match &self.pending {
            None => Self::genesis(self.strand),
            Some(_) if self.replaying => self
                .entries
                .front()
                .map_or(self.tip, |e| e.block.master().parent()),
            Some(b) => self.block_id(b.height).expect("pending seal is retained"),
        }
    }

    /// Minimum local distances for a ticket built on this node's tips.
    pub fn next_spend_ages(&self) -> SpendAges {
        self.next_ages
    }

    pub fn next_payment_age(&self) -> u64 {
        self.next_ages.payment
    }

    pub(crate) fn set_spend_ages(&mut self, ages: SpendAges) {
        self.next_ages = ages;
    }

    // Use retained order even when the previous height was MAX_HEIGHT.
    pub(crate) fn master_before(&self, at: u64, age: u64) -> Option<&SignedMaster> {
        let rank = crate::protocol::distance(self.floor(), at)?.checked_sub(age)?;
        let entry = self.entries.get(rank.checked_sub(1)? as usize)?;
        Some(entry.block.master())
    }

    pub(crate) fn inherited_ages(&self, at: u64) -> SpendAges {
        if let Some(parent) = self.master_before(at, 1) {
            return parent.spend_ages().later(1);
        }
        self.boundary()
            .filter(|b| crate::protocol::next_height(b.height) == at)
            .map_or_else(SpendAges::default, |b| b.pools.immature.ages.later(1))
    }

    /// Scale to use for payments and rewards in the next master.
    pub fn next_scale(&self) -> DecimalScale {
        self.pools.scale(self.next_height())
    }
    pub fn tip(&self) -> Hash {
        self.tip
    }
    pub fn work(&self) -> u128 {
        self.work
    }
    pub fn difficulty(&self) -> Result<u64> {
        self.history.difficulty()
    }
    pub(crate) fn weight_baseline(&self) -> usize {
        self.history.weight_baseline()
    }

    pub fn weight_limit(&self) -> usize {
        self.history.weight_limit()
    }

    pub fn masters(&self) -> impl DoubleEndedIterator<Item = &SignedMaster> + ExactSizeIterator {
        self.entries.iter().map(|entry| entry.block.master())
    }

    pub fn master(&self, height: u64) -> Option<&SignedMaster> {
        Some(self.entry(height)?.block.master())
    }

    /// Only locally complete blocks. Use masters() for the retained chain.
    pub fn blocks(&self) -> impl DoubleEndedIterator<Item = &Block> {
        self.entries
            .iter()
            .filter_map(|entry| entry.block.full().map(Arc::as_ref))
    }

    fn entry(&self, height: u64) -> Option<&Entry> {
        let offset = crate::protocol::distance(self.first_height(), height)? as usize;
        self.entries
            .get(offset)
            .filter(|e| e.block.master().height() == height)
    }

    pub fn block(&self, height: u64) -> Option<&Block> {
        self.entry(height)?.block.full().map(Arc::as_ref)
    }

    pub fn block_id(&self, height: u64) -> Option<Hash> {
        if height == 0 {
            return Some(Self::genesis(self.strand));
        }
        self.entry(height).map(|entry| entry.id)
    }

    pub(crate) fn block_work(&self, height: u64) -> Option<u64> {
        Some(self.entry(height)?.sample.difficulty)
    }

    pub(crate) fn position(&self, id: &Hash) -> Option<u64> {
        self.positions.get(id).copied()
    }

    pub(crate) fn recognizes_past(&self, id: &Hash) -> bool {
        if *id == Self::genesis(self.strand) {
            return true;
        }
        let boundary = self.retained.as_deref().or_else(|| self.historical());
        boundary.is_some_and(|b| {
            let anchor = self
                .entries
                .front()
                .map_or(self.tip, |e| e.block.master().parent());
            *id == anchor || b.contains_master(id)
        })
    }

    pub(crate) fn needs_side_pins(&self) -> bool {
        let Some(boundary) = &self.retained else {
            return false;
        };
        // A retained renewal can rely on a funding master that has
        // since expired, even if that master had no side links itself.
        boundary.has_side_links()
            || (1..REWARD_AGE).zip(self.masters()).any(|(offset, master)| {
                let ages = master.spend_ages();
                (offset..REWARD_AGE).contains(&ages.reward)
                    || (offset..SPEND_AGE).contains(&ages.payment)
            })
    }

    /// The final slave remains available for decoys and wallet scans after
    /// pruning the payment proofs.
    pub fn slave(&self, height: u64, index: usize) -> Option<&Slave> {
        let stored = &self.entry(height)?.block;
        if index == stored.master().slave_count() - 1 {
            Some(stored.miner_slave())
        } else {
            stored.full()?.slave(index)
        }
    }

    pub fn output(&self, id: OutputId) -> Option<&Output> {
        self.entry(id.height)?
            .block
            .outputs()
            .find_map(|(index, output)| (index == id.index).then_some(output))
    }

    // Rewards have no wire binding. Retain the checked public credit with
    // the ring witness so a renewal can still be replayed after truncation.
    fn ring_record(&self, id: OutputId, output: &Output) -> RingRecord {
        use crate::protocol::FIRST_PAYMENT_INDEX;
        use crate::transaction::fail_stop::funding::compact::Credit;
        let mut record = output.record();
        if id.index < FIRST_PAYMENT_INDEX {
            let value = self
                .master(id.height)
                .and_then(|master| master.reward_amount(id.index))
                .expect("validated retained reward slot");
            record.credit = Credit::reward(output, value);
        }
        record
    }

    pub fn outputs(&self) -> impl Iterator<Item = (OutputId, &Output)> {
        self.entries.iter().flat_map(|entry| {
            let height = entry.block.master().height();
            entry
                .block
                .outputs()
                .map(move |(index, output)| (OutputId { height, index }, output))
        })
    }

    // Wallet rescans need the confirmed spend height, including after pruning.
    pub(crate) fn spend_height(&self, image: &Compressed) -> Option<u64> {
        self.images.get(image).copied()
    }

    pub(crate) fn settlement_height(&self, lock: OutputId) -> Option<u64> {
        self.locks.get(&lock).copied()
    }

    pub(crate) fn ordinary_outputs(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.outputs()
            .filter_map(|(id, output)| output.terms().is_none().then_some(id))
    }

    pub(crate) fn decoys(&self) -> Vec<OutputId> {
        self.ordinary_outputs().collect()
    }

    pub fn validate_transaction(&self, tx: &Transaction) -> Result<()> {
        tx.verify(self)?;
        self.check_payment_trail([tx])
    }

    #[cfg(test)]
    pub(crate) fn append(
        &mut self,
        block: Block,
        verifier: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        require(
            block.master().spend_ages() == self.inherited_ages(self.next_height()),
            "missing side confirmations",
        )?;
        self.append_confirmed(block, verifier, now)
    }

    // Only History can authorize new releases against the other strands.
    pub(crate) fn append_confirmed(
        &mut self,
        block: Block,
        verifier: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        self.append_stored(Stored::Full(Arc::new(block)), verifier, now)
    }

    fn append_stored(
        &mut self,
        stored: Stored,
        verifier: &mut impl VerifyWork,
        now: u64,
    ) -> Result<()> {
        let block = stored.master();
        require(block.strand() == self.strand, "wrong block strand")?;
        require(block.height() == self.next_height(), "wrong block height")?;
        require(block.parent() == self.tip, "stale master parent")?;
        self.history.check_time(block.timestamp(), now)?;
        let bytes = stored.weight();
        require(
            bytes <= block.weight_limit(self.weight_limit()),
            "dynamic block weight exceeded",
        )?;
        if let Some(full) = stored.full() {
            full.check_sender_budget(bytes, self.weight_baseline())?;
        }
        let difficulty = self.difficulty()?;
        let next_work = self
            .work
            .checked_add(u128::from(difficulty))
            .ok_or(Error("work overflow"))?;
        block.verify(self.tip, difficulty, verifier)?;
        #[cfg(feature = "paid-checkpoints")]
        {
            if let Some(proof) = self.resolve_checkpoint(block)? {
                stored.miner_slave().check_prover(
                    block.paid_ticket(),
                    proof,
                    self.next_scale(),
                    block.prover_reward(),
                )?;
            }
        }
        let ages = block.spend_ages();
        require(
            !ages.stricter_than(self.inherited_ages(block.height())),
            "relocked output",
        )?;
        let preview = std::mem::replace(&mut self.next_ages, ages);
        let checked = stored.effects(self);
        self.next_ages = preview;
        let effects = checked?;
        let trail = self.trail.prepare(&stored, &self.pools)?;
        self.apply_pools(&stored)?;
        self.trail.commit(trail);
        let sample = Sample {
            timestamp: block.timestamp(),
            difficulty,
            bytes,
        };
        self.commit(stored, sample, next_work, effects);
        self.next_ages = self.inherited_ages(self.next_height());
        Ok(())
    }

    // Everything fallible happens before this mutation.
    fn commit(&mut self, block: Stored, sample: Sample, work: u128, effects: Effects) {
        self.height = block.master().height();
        self.work = work;
        self.history.record(sample);
        self.images
            .extend(effects.images.into_iter().map(|i| (i, self.height)));
        self.keys
            .extend(effects.keys.into_iter().map(|k| (k, self.height)));
        self.locks
            .extend(effects.locks.into_iter().map(|id| (id, self.height)));
        self.seats.extend(effects.seats);
        if ferries::starts_round(self.height) {
            self.ferry_round.take();
        }
        self.tip = block.master().raw_id();
        #[cfg(feature = "paid-checkpoints")]
        let referenced = self
            .resolve_checkpoint(block.master())
            .expect("validated checkpoint");
        #[cfg(feature = "paid-checkpoints")]
        let settled = referenced
            .filter(|p| p.paying_strand() == self.strand)
            .or_else(|| self.settled())
            .cloned();
        #[cfg(feature = "paid-checkpoints")]
        let checkpoint = referenced.or_else(|| self.current_receipt()).cloned();
        self.entries.push_back(Entry {
            #[cfg(feature = "paid-checkpoints")]
            checkpoint,
            #[cfg(feature = "paid-checkpoints")]
            settled,
            block,
            id: self.tip,
            sample,
        });

        if self.height.is_multiple_of(RETAIN) {
            // All registered sources now expire. The sealed suffix starts
            // with an empty registry, even when height labels wrap.
            self.seats.clear();
            // Every cutoff also seals the parent for the next cutoff.
            // Finish the old replay and discard expired state first.
            if self.height >= HISTORY_LIMIT {
                self.truncate();
            }
            let pending = Boundary::capture(self, self.tip);
            self.tip = pending.seal();
            self.entries.back_mut().expect("just appended").id = self.tip;
            self.pending = Some(Arc::new(pending));
        }
        self.positions.insert(self.tip, self.height);
        self.prune_next();
    }

    fn truncate(&mut self) {
        let cut = self.height - RETAIN;
        self.trail.expire(cut);
        let mut boundary = self.pending.take().expect("cut has an earlier boundary");
        let mut witnesses = BTreeMap::new();
        for id in self
            .entries
            .iter()
            .filter(|e| crate::protocol::previous_period(e.block.master().height()) == cut)
            .flat_map(|e| e.block.references())
            .filter(|id| crate::protocol::previous_period(id.height) != cut)
        {
            if witnesses.contains_key(&id) {
                continue;
            }
            let record = self
                .output(id)
                .map(|output| self.ring_record(id, output))
                .or_else(|| boundary.witnesses.get(&id).copied())
                .expect("every verified input has a ring statement");
            witnesses.insert(id, record);
        }
        Arc::make_mut(&mut boundary).witnesses = witnesses;
        self.entries
            .retain(|entry| crate::protocol::previous_period(entry.block.master().height()) == cut);
        // Only work on the retained suffix survives, including during replay.
        self.work = self
            .entries
            .iter()
            .map(|e| u128::from(e.sample.difficulty))
            .sum();
        self.positions
            .retain(|_, height| crate::protocol::previous_period(*height) == cut);
        self.keys
            .retain(|_, height| crate::protocol::previous_period(*height) == cut);
        self.images
            .retain(|_, height| crate::protocol::previous_period(*height) == cut);
        self.locks
            .retain(|id, _| crate::protocol::previous_period(id.height) == cut);
        self.retained = Some(boundary);
        self.replaying = false;
    }

    fn historical(&self) -> Option<&Boundary> {
        self.pending.as_deref().filter(|_| self.replaying)
    }
}

impl View for Ledger {
    fn ferry_state(&self, id: OutputId) -> Option<FerryState> {
        self.seats.get(&id).copied()
    }

    fn spend_ages(&self) -> SpendAges {
        self.next_ages
    }
    fn next_scale(&self) -> DecimalScale {
        self.next_scale()
    }

    fn strand(&self) -> Strand {
        self.strand
    }
    fn next_height(&self) -> u64 {
        self.next_height()
    }
    fn tip(&self) -> Hash {
        self.tip
    }
    fn difficulty(&self) -> Result<u64> {
        self.difficulty()
    }
    fn period_anchor(&self) -> Hash {
        self.period_anchor()
    }
    fn record(&self, id: OutputId) -> Option<RingRecord> {
        self.output(id)
            .map(|output| self.ring_record(id, output))
            .or_else(|| self.historical()?.witnesses.get(&id).copied())
    }
    fn retained_output(&self, id: OutputId) -> Option<&Output> {
        self.output(id)
    }
    fn spent(&self, image: &Compressed) -> bool {
        self.images.contains_key(image) || self.historical().is_some_and(|b| b.spent(image))
    }
    fn consumed(&self, lock: OutputId) -> bool {
        self.locks.contains_key(&lock) || self.historical().is_some_and(|b| b.consumed(lock))
    }
    fn used(&self, key: &Compressed) -> bool {
        self.keys.contains_key(key) || self.historical().is_some_and(|b| b.used(key))
    }
}

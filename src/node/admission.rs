//! Per-strand relay policy. Only public occupancy can affect a public bid.
//! Block acceptance and historical replay never consult these limits.
use super::{MAX_INVENTORY, Node, Pending, Pool, templates::bid_order};
use crate::block::BATCH_BLOCK_FLOOR;
use crate::codec::Encode;
use crate::ledger::Ledger;
use crate::protocol::Strand;
use crate::transaction::{MAX_LEVEL, Transaction, WorkLevel};
use crate::{Error, Hash, Result, require};
use std::collections::BTreeSet;

const STEPS: usize = MAX_LEVEL as usize;
const POOL_BYTES: usize = 64 * 1024 * 1024;
const BYTES_PER_ATOM: usize = 16 * 1024;

/// A public, local estimate. It never includes private stem transactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayQuote {
    pub public_bytes: usize,
    pub base_bytes: usize,
    pub limit_bytes: usize,
    pub minimum_fee: u64,
    pub evictions: usize,
}

#[derive(Clone, Copy)]
struct Limits {
    base: usize,
    count: usize,
}

impl Limits {
    fn for_chain(chain: &Ledger, private: bool) -> Self {
        // Reserve a separate eighth for stems. A new stem must never force
        // a visible eviction before it becomes public.
        let share = if private { 1 } else { 7 };
        let maximum = POOL_BYTES / 8 * share;
        let base = (2 * chain.weight_baseline()).clamp(BATCH_BLOCK_FLOOR, maximum / 2);
        Self {
            base,
            count: MAX_INVENTORY / 8 * share,
        }
    }

    fn ceiling(self, tier: usize) -> usize {
        self.base * (STEPS + tier) / STEPS
    }
}

/// At tier k charge all entries authorized for levels 0 through k.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Usage {
    through: [usize; STEPS + 1],
    count: usize,
}

impl Usage {
    fn add(&mut self, level: usize, bytes: usize) {
        for charged in &mut self.through[level..] {
            *charged += bytes;
        }
        self.count += 1;
    }

    fn remove(&mut self, level: usize, bytes: usize) {
        for charged in &mut self.through[level..] {
            *charged -= bytes;
        }
        self.count -= 1;
    }

    fn over(&self, limits: Limits, tier: usize) -> bool {
        self.through[tier] > limits.ceiling(tier) || (tier == STEPS && self.count > limits.count)
    }

    fn fits(&self, limits: Limits) -> bool {
        (0..=STEPS).all(|tier| !self.over(limits, tier))
    }
}

#[derive(Clone, Copy)]
struct Bid {
    id: Hash,
    fee: u64,
    bytes: usize,
    level: usize,
}

impl Bid {
    fn public((&id, p): (&Hash, &Pending)) -> Option<Self> {
        p.embargo.is_none().then(|| Self {
            id,
            fee: p.tx.fee(),
            bytes: p.bytes,
            level: usize::from(p.tx.work_level().level()),
        })
    }
}

/// Plan displacements without mutating state. Only fully verified,
/// nonconflicting payments commit.
struct Plan {
    fee: u64,
    victims: BTreeSet<Hash>,
}

impl Plan {
    fn public(
        limits: Limits,
        mut usage: Usage,
        existing: impl Iterator<Item = Bid>,
        bytes: usize,
        level: WorkLevel,
    ) -> Result<Self> {
        let level = usize::from(level.level());
        require(
            bytes > 0 && bytes <= limits.ceiling(level),
            "payment exceeds relay capacity",
        )?;
        let mut plan = Self {
            fee: bytes.div_ceil(BYTES_PER_ATOM) as u64,
            victims: BTreeSet::new(),
        };
        usage.add(level, bytes);
        if usage.fits(limits) {
            return Ok(plan);
        }

        // First repair the narrowest overflowing band. Only its occupants
        // release space there. Evict lowest rates first, breaking ties by ID.
        let mut bids: Vec<_> = existing.collect();
        bids.sort_unstable_by(|a, b| {
            bid_order((b.fee, b.bytes), (a.fee, a.bytes)).then_with(|| a.id.cmp(&b.id))
        });
        for tier in level..=STEPS {
            if !usage.over(limits, tier) {
                continue;
            }
            for bid in &bids {
                if bid.level > tier || !plan.victims.insert(bid.id) {
                    continue;
                }
                // The new rate must strictly beat each displaced rate.
                let floor = u128::from(bid.fee) * bytes as u128 / bid.bytes as u128 + 1;
                let minimum = u64::try_from(floor).map_err(|_| Error("relay bid overflow"))?;
                plan.fee = plan.fee.max(minimum);
                usage.remove(bid.level, bid.bytes);
                if !usage.over(limits, tier) {
                    break;
                }
            }
            require(!usage.over(limits, tier), "relay capacity exhausted")?;
        }
        // Some resident rates would require an impossible total bid.
        crate::transaction::check_payment_fee(plan.fee, 1)?;
        Ok(plan)
    }
}

impl Pool {
    fn public_plan(&self, limits: Limits, bytes: usize, level: WorkLevel) -> Result<Plan> {
        Plan::public(
            limits,
            self.public_usage,
            self.entries.iter().filter_map(Bid::public),
            bytes,
            level,
        )
    }

    pub(super) fn preflight(
        &self,
        chain: &Ledger,
        tx: &Transaction,
        bytes: usize,
    ) -> Result<BTreeSet<Hash>> {
        let limit = if tx.signed_payments() == crate::transaction::BATCH_SIZE {
            chain.weight_limit().max(BATCH_BLOCK_FLOOR)
        } else {
            chain.weight_limit()
        };
        require(bytes <= limit, "transaction too heavy")?;
        let plan = self.public_plan(Limits::for_chain(chain, false), bytes, tx.work_level())?;
        require(
            tx.fee() >= plan.fee,
            "insufficient relay fee per byte for this work level",
        )?;
        Ok(plan.victims)
    }

    fn usage(&mut self, pending: &Pending) -> &mut Usage {
        if pending.embargo.is_some() {
            &mut self.stem_usage
        } else {
            &mut self.public_usage
        }
    }

    fn charge(&mut self, id: Hash, pending: Pending) {
        self.usage(&pending)
            .add(usize::from(pending.tx.work_level().level()), pending.bytes);
        self.entries.insert(id, pending);
    }

    fn release(&mut self, id: Hash) -> Pending {
        let pending = self.entries.remove(&id).expect("known pending payment");
        self.usage(&pending)
            .remove(usize::from(pending.tx.work_level().level()), pending.bytes);
        pending
    }

    fn evict(&mut self, victims: BTreeSet<Hash>) -> bool {
        if victims.is_empty() {
            return false;
        }
        self.agreement.forget(&victims);
        for id in victims {
            let removed = self.release(id);
            self.effects.forget(&removed.tx);
        }
        true
    }

    // Private arrivals check the public floor, but have their own budget
    // and never evict a public payment during the stem phase.
    pub(super) fn insert(
        &mut self,
        chain: &Ledger,
        tx: std::sync::Arc<Transaction>,
        embargo: Option<u64>,
    ) -> Result<bool> {
        let bytes = tx.bytes().len();
        let id = tx.id();
        require(!self.entries.contains_key(&id), "already in pool")?;
        let mut victims = self.preflight(chain, &tx, bytes)?;
        if embargo.is_some() {
            let mut used = self.stem_usage;
            used.add(usize::from(tx.work_level().level()), bytes);
            require(
                used.fits(Limits::for_chain(chain, true)),
                "private relay capacity exhausted",
            )?;
            victims.clear();
        }
        let effects = tx.verify(chain)?;
        chain.check_payment_trail([tx.as_ref()])?;
        // Merge checks conflicts against every pending payment, including
        // candidates for eviction, before touching any index.
        self.effects.merge(effects)?;
        let evicted = self.evict(victims);
        self.charge(
            id,
            Pending {
                tx,
                embargo,
                bytes,
                advertised: None,
                funding: None,
            },
        );
        Ok(evicted)
    }

    /// The public queue may have changed since the stem was admitted.
    /// On failure release its private reservation without announcing it.
    pub(super) fn promote(&mut self, chain: &Ledger, id: Hash) -> Result<bool> {
        let mut pending = self.release(id);
        let victims = match self.preflight(chain, &pending.tx, pending.bytes) {
            Ok(victims) => victims,
            Err(error) => {
                self.effects.forget(&pending.tx);
                return Err(error);
            }
        };
        let evicted = self.evict(victims);
        pending.embargo = None;
        self.charge(id, pending);
        Ok(evicted)
    }

    // Rebuild after a tip change. If the median contracts, keep the best
    // still valid rates in each queue. Preserve the embargo and public age.
    pub(super) fn recheck(&mut self, chain: &Ledger) {
        let old = std::mem::take(self);
        let mut entries: Vec<_> = old.entries.into_values().collect();
        entries.sort_by(|a, b| bid_order((a.tx.fee(), a.bytes), (b.tx.fee(), b.bytes)));
        for pending in entries {
            let id = pending.tx.id();
            if self.insert(chain, pending.tx, pending.embargo).is_ok() {
                let entry = self.entries.get_mut(&id).expect("just inserted");
                entry.advertised = pending.advertised;
                entry.funding = pending.funding;
            }
        }
    }
}

impl Node {
    /// Estimate the public relay floor for a complete serialized transaction
    /// at this tip. A batch must additionally cover every member's minimum.
    pub fn relay_quote(
        &self,
        strand: Strand,
        bytes: usize,
        level: WorkLevel,
    ) -> Result<RelayQuote> {
        let pool = &self.pools[strand.index()];
        let chain = self.ledger(strand);
        require(
            bytes <= chain.weight_limit().max(BATCH_BLOCK_FLOOR),
            "transaction too heavy",
        )?;
        let limits = Limits::for_chain(chain, false);
        let plan = pool.public_plan(limits, bytes, level)?;
        Ok(RelayQuote {
            public_bytes: pool.public_usage.through[STEPS],
            base_bytes: limits.base,
            limit_bytes: limits.ceiling(STEPS),
            minimum_fee: plan.fee,
            evictions: plan.victims.len(),
        })
    }
}

#[cfg(test)]
mod tests;

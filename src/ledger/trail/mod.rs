//! Two necessary conditions on a fixed, ordered strand. Every input
//! needs a distinct eligible output. Every observable withdrawal must
//! have enough value upstream, even when several paths share an origin.
//! Neither calculation reads a commitment, a proof or a private key.
mod flow;
mod integrity;
mod network;
mod records;
mod spending;
mod support;
pub use spending::{Spend, SpendPool};

use super::{Ledger, Stored};
use crate::amount::DecimalScale;
use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId, previous_period};
use crate::{Error, Result, require};
use flow::Flow;
use network::{Graph, Input, Origin, Vertex};
pub(super) use records::Transfer;
use records::{Bodies, Frame};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

/// Counts only. The hypothetical matches and routes stay inside validation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrailReport {
    pub masters: u64,
    pub payments: u64,
    pub inputs: u64,
    pub fee_atoms: u128,
    /// Minimum renewal debit implied by the signed fees and positive credits.
    pub minimum_renewal_atoms: u128,
    pub widened_payments: u64,
}

#[derive(Default, Clone)]
pub(super) struct Trail {
    frames: VecDeque<Arc<Frame>>,
    assigned: BTreeMap<OutputId, Input>,
    funding: Flow<Vertex>,
}

// Every retained frame keeps its physical position across a wrap.
fn frame_at(frames: &VecDeque<Arc<Frame>>, height: u64) -> Option<&Frame> {
    let offset = crate::protocol::distance(frames.front()?.height, height)?;
    let frame = frames.get(offset as usize)?;
    (frame.height == height).then_some(frame)
}

/// Failed blocks leave both graphs unchanged. Only changes to the
/// candidate's alternating paths need to be held separately.
pub(super) struct Changes {
    frame: Frame,
    assigned: BTreeMap<OutputId, Input>,
    funding: Flow<Vertex>,
}

/// A spent receipt still fixes an amount at its creation height. Only
/// an unspent receipt also removes a source from downstream uses.
#[derive(Default)]
struct Claims {
    known: u64,
    reserved: u64,
    complete: bool,
    unreserved: u8,
}

impl Claims {
    fn for_payment(
        height: u64,
        first: u32,
        end: u32,
        held: &BTreeMap<OutputId, u64>,
        receipts: &BTreeMap<OutputId, u64>,
    ) -> Result<Self> {
        let all = (end - first) as u8;
        if receipts.is_empty() {
            return Ok(Self {
                unreserved: all,
                ..Self::default()
            });
        }
        let mut claims = Self {
            unreserved: all,
            ..Self::default()
        };
        let range = OutputId {
            height,
            index: first,
        }..OutputId { height, index: end };
        let mut count = 0;
        for (id, &amount) in receipts.range(range) {
            claims.known = claims
                .known
                .checked_add(amount)
                .ok_or(Error("payment receipts overflow"))?;
            if held.contains_key(id) {
                claims.reserved += amount;
                claims.unreserved -= 1;
            }
            count += 1;
        }
        claims.complete = count == all;
        Ok(claims)
    }
}

fn prior_units(moved: u64, scale: DecimalScale) -> Result<u64> {
    let ratio = scale.ratio();
    let product = u128::from(moved) * u128::from(ratio.before);
    let minimum = product
        .saturating_sub(u128::from(ratio.offset()))
        .div_ceil(u128::from(ratio.kept));
    u64::try_from(minimum).map_err(|_| Error("migration exceeds nominal funding"))
}

impl Trail {
    pub(super) fn source(&self, ledger: &Ledger, id: OutputId) -> Option<crate::pool::Source> {
        use crate::pool::Source;
        if let Some(frame) = frame_at(&self.frames, id.height) {
            if let Some(reward) = frame.miner(id.index) {
                return Some(Source::single(id, reward));
            }
            let n = frame.group(id.index)?;
            let group = &frame.groups[n];
            let first = if n == 0 {
                FIRST_PAYMENT_INDEX
            } else {
                frame.groups[n - 1].end
            };
            return Some(Source {
                first: OutputId {
                    height: id.height,
                    index: first,
                },
                pair: group.end - first == 2,
                total: group.available.min(crate::amount::CAPACITY),
            });
        }
        // A retained replay authenticates each referenced older slot.
        if let Some(amount) = ledger
            .master(id.height)
            .and_then(|m| m.reward_amount(id.index))
        {
            return Some(Source::single(id, amount));
        }
        ledger.boundary()?.witnesses.get(&id)?.source(id)
    }

    pub fn prepare(&self, stored: &Stored, ledger: &Ledger) -> Result<Changes> {
        let scale = ledger.pools.scale(stored.master().height());
        let frame = Frame::read(stored, scale, |id| self.source(ledger, id))?;
        self.check_frame(frame, ledger)
    }

    fn check_frame(&self, frame: Frame, ledger: &Ledger) -> Result<Changes> {
        let pools = &ledger.pools;
        let pool = self.spend_pool(frame.height, frame.ages, pools)?;
        let changes = self.stage(frame, pools.scale(pool.next_height), &BTreeMap::new())?;
        changes.frame.check_sources(|id| self.source(ledger, id))?;
        pool.check(changes.frame.debit)?;
        Ok(changes)
    }

    fn stage(
        &self,
        frame: Frame,
        scale: DecimalScale,
        held: &BTreeMap<OutputId, u64>,
    ) -> Result<Changes> {
        self.stage_observed(frame, scale, held, held)
    }

    fn fit_inputs(
        &self,
        graph: &Graph<'_>,
        payment: Origin,
        lower: &[u64],
        assigned: &mut BTreeMap<OutputId, Input>,
        funding: &mut Flow<Vertex>,
    ) -> Result<()> {
        for (index, &amount) in lower.iter().enumerate() {
            let input = Input {
                payment,
                index: index as u8,
            };
            let owner = |id| {
                assigned
                    .get(&id)
                    .or_else(|| self.assigned.get(&id))
                    .copied()
            };
            // The first free eligible slot is exactly the length-one path
            // chosen by augment. Only overlapping rows need a search.
            if let Some(id) = graph.funding_choices(input).find(|&id| owner(id).is_none()) {
                assigned.insert(id, input);
            } else {
                let changes = crate::matching::augment(input, owner, |&row, visit| {
                    graph.funding_choices(row).for_each(visit)
                })
                .ok_or(Error("more inputs than distinct possible sources"))?;
                assigned.extend(changes);
            }
            funding.require(&self.funding, graph, Vertex::Current(input), amount)?;
        }
        Ok(())
    }

    fn stage_observed(
        &self,
        mut frame: Frame,
        scale: DecimalScale,
        held: &BTreeMap<OutputId, u64>,
        receipts: &BTreeMap<OutputId, u64>,
    ) -> Result<Changes> {
        let height = frame.height;
        let mut assigned = BTreeMap::new();
        let mut funding = Flow::default();
        let mut first = FIRST_PAYMENT_INDEX;
        for ordinal in 0..frame.groups.len() {
            let payment = Origin::payment(height, ordinal);
            let graph = Graph {
                previous: &self.frames,
                candidate: &frame,
                scale,
                held,
                receipts,
            };
            let tx = frame.payment(ordinal);
            let end = frame.groups[ordinal].end;
            let claims = Claims::for_payment(height, first, end, held, receipts)?;
            first = end;
            let budget = graph.budget(payment, &claims)?;
            self.fit_inputs(
                &graph,
                payment,
                &budget.lower[..tx.count()],
                &mut assigned,
                &mut funding,
            )?;

            // All outputs from a payment can jointly draw at most its
            // remaining limit. Its own fee and any held receipts have
            // priority over all downstream uses of those same funds.
            let moved = if frame.groups[ordinal].private_max > 0 {
                tx.fee()
                    .checked_add(claims.known.max(1))
                    .ok_or(Error("private debit overflow"))?
            } else {
                0
            };
            if moved > 0 && graph.includes(previous_period(height)) {
                funding.require(
                    &self.funding,
                    &graph,
                    Vertex::Withdraw(payment),
                    prior_units(moved, scale)?,
                )?;
            }
            funding.require(
                &self.funding,
                &graph,
                Vertex::Pay(payment),
                budget.additional,
            )?;
            let minimum = claims
                .reserved
                .checked_add(budget.prepaid)
                .ok_or(Error("payment minimum overflow"))?;
            frame.debit.include(moved, tx.fee(), minimum)?;
            let group = &mut frame.groups[ordinal];
            group.available = budget.available;
            group.prepaid = budget.prepaid;
            group.unreserved = claims.unreserved;
            group.widened = budget.widened;
            group.runs = budget.runs;
        }
        if frame.groups.len() > 1 {
            let graph = Graph {
                previous: &self.frames,
                candidate: &frame,
                scale,
                held,
                receipts,
            };
            frame.debit = graph.batch_debit()?;
        }
        Ok(Changes {
            frame,
            assigned,
            funding,
        })
    }

    pub fn commit(&mut self, changes: Changes) {
        self.assigned.extend(changes.assigned);
        self.funding.merge(changes.funding);
        self.frames.push_back(Arc::new(changes.frame));
    }

    pub fn expire(&mut self, through: u64) {
        while self
            .frames
            .front()
            .is_some_and(|frame| previous_period(frame.height) != through)
        {
            self.frames.pop_front();
        }
        // Keep every constraint made by a retained payment, including its
        // old alternatives. An assignment of a subset is still feasible.
        self.assigned
            .retain(|_, row| previous_period(row.payment.height) == through);
        self.funding
            .retain(|v| previous_period(v.period_end_or_later()) == through);
    }

    pub fn refresh_body(&mut self, stored: &Stored) {
        if let Some(first) = self.frames.front() {
            let index = crate::protocol::distance(first.height, stored.master().height())
                .expect("retained frame") as usize;
            // A payment frame must not retain an earlier block with a
            // now-pruned ZeroSync receipt through its shared reference.
            let frame = &mut self.frames[index];
            // A restored compact frame uses transfer indexes, even after
            // its payment bodies were refilled. Preserve that representation.
            if matches!(frame.bodies, Bodies::Full(_)) {
                Arc::make_mut(frame).bodies = match stored {
                    Stored::Full(block) => Bodies::Full(block.clone()),
                    Stored::Compact(record) => Bodies::Local(record.trail.clone()),
                };
            }
        }
    }
}

/// Public facts available both before and after pruning.
#[derive(Clone, Copy)]
pub(crate) struct FundingPayment<'a> {
    payment: records::Payment<'a>,
    pub boundary: u64,
    pub outputs: usize,
    pub private_max: u64,
}

impl<'a> FundingPayment<'a> {
    pub fn fee(self) -> u64 {
        self.payment.fee()
    }

    // Swap settlement names exactly one source. Ordinary rows keep all 16.
    pub fn sources(self) -> impl ExactSizeIterator<Item = &'a [OutputId]> {
        (0..self.payment.count()).map(move |i| self.payment.row(i))
    }
}

impl Ledger {
    pub(crate) fn funding_payments(
        &self,
        height: u64,
    ) -> Option<impl Iterator<Item = FundingPayment<'_>>> {
        let frame = frame_at(&self.trail.frames, height)?;
        let boundary = previous_period(height);
        let mut start = FIRST_PAYMENT_INDEX;
        Some(
            frame
                .groups
                .iter()
                .enumerate()
                .map(move |(ordinal, group)| {
                    let outputs = (group.end - start) as usize;
                    start = group.end;
                    FundingPayment {
                        payment: frame.payment(ordinal),
                        boundary,
                        outputs,
                        private_max: group.private_max,
                    }
                }),
        )
    }

    /// Also used before relay and before returning a completed template.
    /// All changes stay private to this check until a block is confirmed.
    pub(crate) fn check_payment_trail<'a>(
        &self,
        txs: impl IntoIterator<Item = &'a crate::transaction::Transaction>,
    ) -> Result<()> {
        self.check_trail_with_ages(txs, self.next_spend_ages())
    }

    pub(crate) fn check_trail_with_ages<'a>(
        &self,
        txs: impl IntoIterator<Item = &'a crate::transaction::Transaction>,
        ages: crate::protocol::SpendAges,
    ) -> Result<()> {
        let mut frame = Frame::pending(self.next_height(), ages, txs)?;
        let limits = frame.limits(self.next_scale(), |id| self.trail.source(self, id))?;
        require(
            self.renewals_fit(limits.minimum(), limits.upper(self.next_scale())?, ages, 0),
            "insufficient private renewal room",
        )?;
        self.trail.check_frame(frame, self).map(|_| ())
    }

    /// Replay the public integer trails without consulting cached choices.
    pub fn audit_trail(&self) -> Result<TrailReport> {
        self.review_trail(&BTreeMap::new(), &BTreeMap::new())
            .map_err(|(_, error)| error)
    }

    /// Wallet obligations never enter a peer message or a block. In a
    /// wallet review each held receipt is unavailable to all other spends.
    pub(crate) fn review_trail(
        &self,
        held: &BTreeMap<OutputId, u64>,
        receipts: &BTreeMap<OutputId, u64>,
    ) -> std::result::Result<TrailReport, (u64, Error)> {
        let mut trail = Trail::default();
        let mut report = TrailReport::default();
        let mut pools = self
            .retained
            .as_ref()
            .map_or_else(Default::default, |b| b.pools.clone());
        for entry in &self.entries {
            let block = &entry.block;
            let height = block.master().height();
            let scale = pools.scale(height);
            // A wallet's observations may tighten a local bound, but never
            // alter the public ceiling checked against a signed master.
            let public = if held.is_empty() && receipts.is_empty() {
                &trail
            } else {
                &self.trail
            };
            let frame =
                Frame::read(block, scale, |id| public.source(self, id)).map_err(|e| (height, e))?;
            report.masters += 1;
            report.payments += frame.groups.len() as u64;
            for ordinal in 0..frame.groups.len() {
                let tx = frame.payment(ordinal);
                report.inputs += tx.count() as u64;
                report.fee_atoms += u128::from(tx.fee());
                report.minimum_renewal_atoms += u128::from(tx.minimum_renewal_debit());
            }
            let changes = trail
                .stage_observed(frame, scale, held, receipts)
                .map_err(|e| (height, e))?;
            if held.is_empty() && receipts.is_empty() {
                changes
                    .frame
                    .check_sources(|id| public.source(self, id))
                    .map_err(|e| (height, e))?;
            }
            trail
                .spend_pool(height, block.master().spend_ages(), &pools)
                .and_then(|pool| pool.check(changes.frame.debit))
                .map_err(|e| (height, e))?;
            pools.apply(block).map_err(|e| (height, e))?;
            report.widened_payments +=
                changes.frame.groups.iter().filter(|g| g.widened).count() as u64;
            trail.commit(changes);
        }
        require(
            trail.assigned.len() as u64 == report.inputs,
            "payment trail count mismatch",
        )
        .map_err(|e| (self.height, e))?;
        require(pools == self.pools, "public pool replay mismatch")
            .map_err(|e| (self.height, e))?;
        if held.is_empty() && receipts.is_empty() {
            self.trail
                .check_replay(&trail)
                .map_err(|e| (self.height, e))?;
        }
        self.check_supply().map_err(|e| (self.height, e))?;
        Ok(report)
    }
}

impl Ledger {
    // Master images and retained rows have the same canonical input order.
    // Require a pre-existing, still retained source. A later output cannot
    // retroactively contradict a spend, even if a key has been reused.
    pub(crate) fn excluded_master(
        &self,
        source: OutputId,
        image: crate::crypto::curve::Point,
    ) -> Result<crate::Hash> {
        let image = image.compress();
        let height = self
            .spend_height(&image)
            .ok_or(Error("no confirmed spend"))?;
        require(
            self.rank(source.height)
                .is_some_and(|rank| Some(rank) < self.rank(height)),
            "source must predate spend",
        )?;
        let missing = Error("missing confirmed input");
        let master = self.master(height).ok_or(missing)?;
        let mut index = master.images().position(|v| v == image).ok_or(missing)?;
        let frame = frame_at(&self.trail.frames, height).ok_or(missing)?;
        for ordinal in 0..frame.groups.len() {
            let tx = frame.payment(ordinal);
            if index < tx.count() {
                require(
                    !tx.row(index).contains(&source),
                    "source is a possible signer",
                )?;
                return Ok(master.raw_id());
            }
            index -= tx.count();
        }
        Err(missing)
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../../tests/unit/ledger/trail/mod.rs");

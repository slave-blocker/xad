//! A batch is one atomic payment in the pool and in a slave. Its 64
//! component signatures are independent. Each sender can leave
//! after submitting one signed payment and its masked contribution.
//! Only a complete, registered batch can be included in a block.
use super::work::FerryWork;
use super::*;
use crate::ledger::{FerryCertificate, Ledger};
use crate::output::Address;
use crate::protocol::{FIRST_PAYMENT_INDEX, RETAIN};
use bls12_381::Scalar as Fr;
use rand_core::OsRng;
use std::collections::BTreeMap;

mod booking;
mod ferry;
mod masks;
pub use booking::FerryReservation;
pub use ferry::{FerryRoster, FerrySeat};
use masks::Share;

pub(super) const LANES: usize = 4;
pub const BATCH_SIZE: usize = LANES * RING_SIZE;
const _: () = assert!(BATCH_SIZE == 64);

// Never pair both sides of the same split in a group. Keep public
// rewards separate so they cannot disclose a private residual.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Reward,
    First,
    Other,
}

impl Source {
    fn new(id: OutputId, first: bool) -> Self {
        if id.index < FIRST_PAYMENT_INDEX {
            Self::Reward
        } else if first {
            Self::First
        } else {
            Self::Other
        }
    }

    fn from_record(view: &impl View, id: OutputId) -> Result<Self> {
        let record = view.record(id).ok_or(Error("missing renewal member"))?;
        let credit = record.credit.ok_or(Error("missing renewal credit"))?;
        Ok(Self::new(id, credit.first_split()))
    }
}

struct Directory {
    id: Hash,
    rings: Vec<References>,
    keys: Vec<Point>,
}

impl Directory {
    fn check_registered(&self, view: &impl View) -> Result<()> {
        require(
            self.rings
                .iter()
                .flatten()
                .all(|&id| view.ferry_state(id) == Some(FerryState::Registered)),
            "unconfirmed or redeemed ferry seat",
        )
    }

    fn checked(view: &impl View, rings: Vec<References>, plan: Hash) -> Result<Self> {
        let at = view.next_height();
        let boundary = previous_period(at);
        require(
            rings.len() == LANES && rings.windows(2).all(|p| p[0] < p[1]),
            "invalid renewal directory",
        )?;
        crate::protocol::validate_rings_with(&rings, at, view.spend_ages(), RingPolicy::Renewal)?;
        let mut statement = Vec::new();
        view.strand().encode(&mut statement);
        view.next_scale().encode(&mut statement);
        boundary.encode(&mut statement);
        view.period_anchor().encode(&mut statement);
        let source = Source::from_record(view, rings[0][0])?;
        let mut keys = Vec::with_capacity(BATCH_SIZE);
        let mut seen = BTreeSet::new();
        for ring in &rings {
            for &id in ring {
                let record = view.record(id).ok_or(Error("missing renewal member"))?;
                let credit = record.credit.ok_or(Error("missing renewal credit"))?;
                require(
                    Source::new(id, credit.first_split()) == source,
                    "mixed renewal sources",
                )?;
                let key = record.public(Role::Ordinary)?;
                require(seen.insert(key.compress()), "duplicate renewal key")?;
                keys.push(key);
                id.encode(&mut statement);
                record.encode(&mut statement);
            }
        }
        Ok(Self {
            id: hash(b"renewal/certified-directory/v1", &[&plan, &statement]),
            rings,
            keys,
        })
    }
}

// The collector orders all 64 independently stamped submissions.
fn link(tip: Hash, row: Hash) -> Hash {
    hash(b"renewal/link/v11", &[&tip, &row])
}

fn closing_statement(
    view: &impl View,
    directory: Hash,
    prefix: Hash,
    construction: FerryCertificate,
) -> Result<Hash> {
    let difficulty = view.difficulty()?;
    require(difficulty > 0, "zero renewal difficulty")?;
    Ok(hash(
        b"renewal/close/v3",
        &[
            &directory,
            &prefix,
            &construction.bytes(),
            &view.tip(),
            &difficulty.to_le_bytes(),
        ],
    ))
}

#[derive(Clone)]
pub struct RenewalSubmission {
    member: Transaction,
    share: Share,
    construction: FerryCertificate,
}

impl Encode for RenewalSubmission {
    fn encode(&self, out: &mut Vec<u8>) {
        self.member.encode(out);
        self.share.encode(out);
        self.construction.encode(out);
    }
}

impl Decode for RenewalSubmission {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let member = Transaction::decode(r)?;
        member.member_directory()?;
        member.check_sender_work()?;
        let share = Share::decode(r)?;
        require(
            share.commitment() == member.core.proofs[0].nonce,
            "wrong renewal contribution",
        )?;
        let construction = FerryCertificate::decode(r)?;
        Ok(Self {
            member,
            share,
            construction,
        })
    }
}

impl RenewalSubmission {
    pub(crate) fn for_roster(
        chain: &Ledger,
        roster: &FerryRoster,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
    ) -> Result<Self> {
        let construction = chain.check_assignment(spend.id, roster)?;
        Self::make(
            chain,
            &roster.checked(chain)?,
            spend,
            to,
            fee,
            level,
            construction,
        )
    }

    fn make(
        view: &impl View,
        directory: &Directory,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
        construction: FerryCertificate,
    ) -> Result<Self> {
        directory.check_registered(view)?;
        let slot = directory
            .rings
            .iter()
            .flatten()
            .position(|&id| id == spend.id)
            .ok_or(Error("missing renewal slot"))?;
        let value = spend.units(view.next_scale())?;
        check_fee_bounds(fee, RENEWAL_FEE)?;
        require(value > fee, "renewal does not cover fee")?;
        let amount = value - fee;
        let (output, mask) =
            Payment::ordinary(to, amount).seal(view.strand(), view.next_scale(), &mut OsRng)?;
        let share = Share::masked(directory, slot, spend.opening.secret, value, mask)?;
        let mode = Mode::Member {
            directory: directory.id,
            commitment: share.commitment(),
        };
        let member = finish(
            view,
            &[spend],
            &[directory.rings[slot / RING_SIZE]],
            vec![output],
            Zeroizing::new(vec![(amount, mask)]),
            mode,
            fee,
            level,
            &mut OsRng,
        )?;
        Ok(Self {
            member,
            share,
            construction,
        })
    }

    pub fn id(&self) -> Hash {
        self.member.id()
    }

    pub fn directory(&self) -> Hash {
        self.member.member_directory().expect("checked member")
    }

    pub fn ferry_certificate(&self) -> FerryCertificate {
        self.construction
    }

    pub fn strand(&self) -> Strand {
        self.member.strand()
    }
}

impl Transaction {
    pub fn ferry_certificate(&self) -> Option<FerryCertificate> {
        match &self.projection {
            Projection::Batch(seal) => Some(seal.construction),
            _ => None,
        }
    }

    pub fn renewal_commitment(&self) -> Option<Hash> {
        match &self.projection {
            Projection::Batch(seal) => Some(seal.tip),
            _ => None,
        }
    }

    fn member_directory(&self) -> Result<Hash> {
        let Projection::Member(id) = self.projection else {
            return Err(Error("expected renewal submission"));
        };
        require(
            self.core.inputs.len() == 1
                && self.outputs().len() == 1
                && self.core.old()
                && self.core.proofs.len() == 1
                && matches!(self.core.inputs[0].action, Action::Ordinary),
            "invalid renewal dimensions",
        )?;
        Ok(id)
    }

    fn member(&self, i: usize, directory: Hash, fee: u64, stamp: Stamp) -> Self {
        Self {
            core: Core {
                strand: self.strand(),
                scale: self.scale(),
                fee,
                boundary: self.expiry_boundary(),
                stamp,
                anchor: self.core.anchor,
                inputs: vec![self.core.inputs[i].clone()],
                outputs: vec![self.outputs()[i].clone()],
                proofs: vec![self.core.proofs[i].clone()],
            },
            projection: Projection::Member(directory),
            auth: vec![self.auth[i].clone()],
        }
    }
}

/// Miner-local, one instance per candidate directory. A failed submission
/// leaves the prior work and all counters intact.
pub struct RenewalBatch {
    directory: Hash,
    // The verified seed commits to the entire snapshot on this branch.
    // Checking its ID on a new tip avoids rebuilding an older plan per row.
    seed_id: Option<Hash>,
    closed: Option<Box<Seal>>,
    prefix: Hash,
    members: Vec<RenewalSubmission>,
    effects: Effects,
    counts: BTreeMap<References, usize>,
}

impl RenewalBatch {
    pub fn new(directory: Hash) -> Self {
        Self {
            directory,
            seed_id: None,
            closed: None,
            prefix: directory,
            members: Vec::new(),
            effects: Effects::default(),
            counts: BTreeMap::new(),
        }
    }

    pub fn count(&self) -> usize {
        self.members.len()
    }

    pub fn append(&mut self, chain: &Ledger, submission: RenewalSubmission) -> Result<()> {
        let seed = chain
            .block_id(submission.construction.seed_height)
            .ok_or(Error("missing ferry seed"))?;
        if let Some(expected) = self.seed_id {
            require(seed == expected, "replaced ferry seed")?;
        } else {
            chain.check_construction(
                submission.construction,
                submission.member.core.inputs[0].ids[0],
                self.directory,
            )?;
        }
        self.push(chain, submission)?;
        self.seed_id = Some(seed);
        Ok(())
    }

    fn push(&mut self, view: &impl View, submission: RenewalSubmission) -> Result<()> {
        require(
            self.count() < BATCH_SIZE && submission.directory() == self.directory,
            "wrong or completed directory",
        )?;
        require(
            self.members
                .first()
                .is_none_or(|row| row.construction == submission.construction),
            "mixed ferry certificates",
        )?;
        submission.member.check_sender_work()?;
        let tx = &submission.member;
        let ring = tx.core.inputs[0].ids;
        let count = self.counts.get(&ring).copied().unwrap_or(0);
        require(
            count < RING_SIZE && (count > 0 || self.counts.len() < LANES),
            "full renewal ring",
        )?;
        let mut effects = self.effects.clone();
        effects.merge(tx.effects(view)?)?;
        tx.verify_payment(view)?;
        self.effects = effects;
        self.counts.insert(ring, count + 1);
        self.prefix = link(self.prefix, submission.id());
        self.members.push(submission);
        Ok(())
    }

    pub fn close(&mut self, chain: &Ledger) -> Result<()> {
        self.close_with(chain)
    }

    fn close_with(&mut self, view: &impl View) -> Result<()> {
        self.expire(view.tip());
        require(self.closed.is_none(), "batch already closed")?;
        require(self.count() == BATCH_SIZE, "need 64 renewal submissions")?;
        let construction = self.members[0].construction;
        let directory = Directory::checked(
            view,
            self.counts.keys().copied().collect(),
            construction.plan,
        )?;
        require(
            directory.id == self.directory,
            "different renewal directory",
        )?;
        directory.check_registered(view)?;
        view.check_construction(construction, directory.rings[0][0], directory.id)?;
        // A reorganization can remove a registration or invalidate an input.
        let mut effects = Effects::default();
        for row in &self.members {
            effects.merge(row.member.effects(view)?)?;
        }
        // A signed share digest does not establish that the shares cancel.
        // Check both aggregate openings before spending the miner's work.
        let fees = std::array::from_fn(|i| self.members[i].member.fee());
        let core = self.batch_core(view, &fees)?;
        let mut total = self.members[0].share.clone();
        for row in &self.members[1..] {
            total.add(&row.share);
        }
        let moved = total.value;
        compact::check_aggregate(&core.outputs, core.fee, moved, total.audit)?;
        let proof = Proof::prove_debit(&core.projection_message(moved), total.ordinary, &mut OsRng);
        core.verify_debit(moved, proof)?;
        let statement = closing_statement(view, self.directory, self.prefix, construction)?;
        let (closing_nonce, tip) = FerryWork::Close.solve(&statement)?;
        self.closed = Some(Box::new(Seal {
            moved,
            proof,
            audit: total.audit,
            parent: view.tip(),
            construction,
            fees,
            stamps: std::array::from_fn(|i| self.members[i].member.core.stamp),
            closing_nonce,
            tip,
        }));
        Ok(())
    }

    fn expire(&mut self, parent: Hash) {
        if self.closed.as_ref().is_some_and(|c| c.parent != parent) {
            self.closed = None;
        }
    }

    /// Keep confirmed submissions across missed blocks. The collector can
    /// close again without asking any passenger to come back online.
    pub fn refresh(&mut self, chain: &Ledger) -> bool {
        self.expire(chain.tip());
        !self.effects.images.iter().any(|image| chain.spent(image))
            && self
                .counts
                .keys()
                .flatten()
                .all(|&id| chain.ferry_registered(id))
            && self.members.first().is_none_or(|row| {
                chain.block_id(row.construction.seed_height) == self.seed_id
                    && row.member.period_anchor() == chain.period_anchor()
                    && row.member.scale() == chain.next_scale()
                    && row.member.strand() == chain.strand()
            })
    }

    fn closed(&self) -> Result<&Seal> {
        self.closed
            .as_deref()
            .ok_or(Error("missing renewal closure"))
    }

    pub fn commitment(&self) -> Result<Hash> {
        Ok(self.closed()?.tip)
    }

    pub fn commitment_at(&self, chain: &Ledger) -> Result<Hash> {
        let closed = self.closed()?;
        require(closed.parent == chain.tip(), "stale renewal closure")?;
        Ok(closed.tip)
    }

    /// Build a complete transaction and recheck every member at the current
    /// tip before giving it to the ordinary relay and miner packing code.
    pub fn settle(&self, chain: &Ledger) -> Result<Transaction> {
        let tx = self.combine(chain)?;
        chain.validate_transaction(&tx)?;
        Ok(tx)
    }

    fn combine(&self, view: &impl View) -> Result<Transaction> {
        let closed = self.closed()?;
        require(closed.parent == view.tip(), "stale renewal closure")?;
        Ok(Transaction {
            core: self.batch_core(view, &closed.fees)?,
            projection: Projection::Batch(Box::new(closed.clone())),
            auth: self
                .members
                .iter()
                .map(|row| row.member.auth[0].clone())
                .collect(),
        })
    }

    fn batch_core(&self, view: &impl View, fees: &[u64; BATCH_SIZE]) -> Result<Core> {
        Ok(Core {
            strand: view.strand(),
            scale: view.next_scale(),
            boundary: previous_period(view.next_height()),
            stamp: Stamp::default(),
            anchor: view.period_anchor(),
            fee: batch_fee(fees)?,
            inputs: self
                .members
                .iter()
                .map(|row| row.member.core.inputs[0].clone())
                .collect(),
            outputs: self
                .members
                .iter()
                .map(|row| row.member.outputs()[0].clone())
                .collect(),
            proofs: self
                .members
                .iter()
                .map(|row| row.member.core.proofs[0].clone())
                .collect(),
        })
    }
}

fn batch_fee(fees: &[u64; BATCH_SIZE]) -> Result<u64> {
    let mut total = 0u64;
    for &fee in fees {
        // A higher bid from another passenger cannot cover a shortfall.
        check_fee_bounds(fee, RENEWAL_FEE)?;
        total = total
            .checked_add(fee)
            .ok_or(Error("renewal fee overflow"))?;
    }
    check_fee_bounds(total, MIN_BATCH_FEE)?;
    Ok(total)
}

#[derive(Clone)]
pub(super) struct Seal {
    pub moved: u64,
    proof: Proof,
    audit: Fr,
    pub(super) parent: Hash,
    construction: FerryCertificate,
    pub(super) fees: [u64; BATCH_SIZE],
    stamps: [Stamp; BATCH_SIZE],
    closing_nonce: u32,
    tip: Hash,
}

impl Encode for Seal {
    fn encode(&self, out: &mut Vec<u8>) {
        self.moved.encode(out);
        self.proof.encode(out);
        self.audit.encode(out);
        self.parent.encode(out);
        self.construction.encode(out);
        for fee in self.fees {
            crate::codec::write_varint(fee, out);
        }
        for stamp in self.stamps {
            stamp.bits().encode(out);
        }
        self.closing_nonce.encode(out);
        self.tip.encode(out);
    }
}

impl Decode for Seal {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let moved = u64::decode(r)?;
        let proof = Proof::decode(r)?;
        let audit = Fr::decode(r)?;
        let parent = r.array()?;
        let construction = FerryCertificate::decode(r)?;
        let mut fees = [0; BATCH_SIZE];
        for fee in &mut fees {
            *fee = crate::codec::read_varint(r)?;
        }
        let mut stamps = [Stamp::default(); BATCH_SIZE];
        for stamp in &mut stamps {
            *stamp = Stamp::from_bits(u32::decode(r)?)?;
        }
        let closing_nonce = u32::decode(r)?;
        let tip = r.array()?;
        Ok(Self {
            moved,
            proof,
            audit,
            parent,
            construction,
            fees,
            stamps,
            closing_nonce,
            tip,
        })
    }
}

impl Seal {
    pub(super) fn check_fees(&self, claimed: u64) -> Result<()> {
        require(batch_fee(&self.fees)? == claimed, "wrong renewal fee total")
    }

    pub(super) fn level(&self) -> WorkLevel {
        self.stamps
            .iter()
            .map(|s| s.level())
            .min()
            .expect("fixed batch")
    }

    pub(super) fn verify(&self, tx: &Transaction, view: &impl View) -> Result<()> {
        self.check_fees(tx.fee())?;
        require(
            tx.core.proofs.len() == BATCH_SIZE
                && self.moved > tx.fee()
                && self.moved <= crate::amount::CAPACITY,
            "invalid renewal total or fees",
        )?;
        let mut counts = BTreeMap::new();
        for ring in tx.rings() {
            *counts.entry(*ring).or_insert(0usize) += 1;
        }
        require(
            counts.values().all(|&n| n == RING_SIZE),
            "incomplete renewal ring",
        )?;
        let directory =
            Directory::checked(view, counts.into_keys().collect(), self.construction.plan)?;
        // Reject even a bad final stamp or link before checking the
        // aggregate opening and the 64 individual payment proofs.
        let mut members = Vec::with_capacity(BATCH_SIZE);
        let mut tip = directory.id;
        for (i, &stamp) in self.stamps.iter().enumerate() {
            let member = tx.member(i, directory.id, self.fees[i], stamp);
            member.member_directory()?;
            member.check_sender_work()?;
            tip = link(tip, member.id());
            members.push(member);
        }
        let statement = closing_statement(view, directory.id, tip, self.construction)?;
        let tip = FerryWork::Close.check(&statement, self.closing_nonce)?;
        require(tip == self.tip, "invalid renewal work chain")?;
        // Check the cheap proof of work before reconstructing a potentially
        // historical snapshot. A valid nonce alone cannot choose the list.
        view.check_construction(self.construction, directory.rings[0][0], directory.id)?;
        tx.core.verify_debit(self.moved, self.proof)?;
        compact::check_aggregate(tx.outputs(), tx.fee(), self.moved, self.audit)?;
        for member in members {
            member.verify_payment(view)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

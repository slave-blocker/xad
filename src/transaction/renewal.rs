//! A batch is one atomic payment in the pool and in a slave. Its 64
//! component signatures are independent. Incomplete submissions can never
//! be included as standalone transactions. Anyone with all submissions
//! learns the total, including a miner who never wins a ticket.
use super::*;
use crate::ledger::Ledger;
use crate::output::Address;
use crate::protocol::{BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, RETAIN};
use bls12_381::Scalar as Fr;
use rand_core::{OsRng, RngCore};
use std::collections::BTreeMap;
pub(crate) const RENEWAL_FEE: u64 = PAYMENT_FEE;
mod masks;
use masks::Share;

const LANES: usize = 4;
pub const BATCH_SIZE: usize = LANES * RING_SIZE;
const _: () = assert!(BATCH_SIZE == 64 && RETAIN == RING_SIZE as u64 * BLOCKS_PER_MONTH);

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
    fn for_coin(chain: &Ledger, id: OutputId) -> Result<Self> {
        Self::select(chain, || chain.outputs(), id)
    }

    // Use stable monthly ranks including spent outputs. Two passes keep
    // memory bounded even if a period contains millions of payments.
    fn select<'a, I: Iterator<Item = (OutputId, &'a Output)>>(
        chain: &impl View,
        outputs: impl Fn() -> I,
        id: OutputId,
    ) -> Result<Self> {
        let boundary = previous_period(chain.next_height());
        let start = previous_period(id.height);
        require(
            start != boundary && id.eligible(chain.next_height()),
            "not an old receipt",
        )?;
        let source = Source::from_record(chain, id)?;
        let matching = || {
            outputs().filter_map(|(i, output)| {
                (i.height > start
                    && i.height <= start + RETAIN
                    && output.terms().is_none()
                    && Source::new(i, output.bounds.is_some_and(|b| b.first_split)) == source)
                    .then_some(i)
            })
        };
        let month = |i: OutputId| ((i.height - start - 1) / BLOCKS_PER_MONTH) as usize;
        let rank = matching()
            .filter(|&i| month(i) == month(id))
            .position(|i| i == id)
            .ok_or(Error("missing renewal receipt"))?;
        let first = rank / LANES * LANES;
        let mut counts = [0usize; RING_SIZE];
        let mut rings = vec![[id; RING_SIZE]; LANES];
        for i in matching() {
            let m = month(i);
            let next = counts[m];
            if (first..first + LANES).contains(&next) {
                rings[next - first][m] = i;
            }
            counts[m] += 1;
        }
        require(
            counts.iter().all(|n| *n >= first + LANES),
            "incomplete monthly renewal directory",
        )?;
        Self::checked(chain, rings)
    }

    fn checked(view: &impl View, rings: Vec<References>) -> Result<Self> {
        let at = view.next_height();
        let boundary = previous_period(at);
        require(
            rings.len() == LANES && rings.windows(2).all(|p| p[0] < p[1]),
            "invalid renewal directory",
        )?;
        validate_transaction_rings(&rings, at)?;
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
                require(
                    previous_period(id.height) != boundary,
                    "renewal needs older inputs",
                )?;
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
            id: hash(b"renewal/directory/v7", &[&statement]),
            rings,
            keys,
        })
    }
}

// The collector orders already signed, stamped submissions. No collector
// nonce search contributes to admission or expansion.
fn link(tip: Hash, row: Hash) -> Hash {
    hash(b"renewal/link/v10", &[&tip, &row])
}

#[derive(Clone)]
pub struct RenewalSubmission {
    member: Transaction,
    share: Share,
}

impl Encode for RenewalSubmission {
    fn encode(&self, out: &mut Vec<u8>) {
        self.member.encode(out);
        self.share.encode(out);
    }
}

impl Decode for RenewalSubmission {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let member = Transaction::decode(r)?;
        member.member_directory()?;
        let sub = Self {
            member,
            share: Share::decode(r)?,
        };
        sub.check_share()?;
        Ok(sub)
    }
}

impl RenewalSubmission {
    pub(crate) fn for_coin(
        chain: &Ledger,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
    ) -> Result<Self> {
        let directory = Directory::for_coin(chain, spend.id)?;
        Self::make(chain, &directory, spend, to, fee, level)
    }

    fn make(
        view: &impl View,
        directory: &Directory,
        spend: Spend,
        to: Address,
        fee: u64,
        level: WorkLevel,
    ) -> Result<Self> {
        let slot = directory
            .rings
            .iter()
            .flatten()
            .position(|&id| id == spend.id)
            .ok_or(Error("missing renewal slot"))?;
        let value = spend.units(view.next_scale())?;
        check_payment_fee(fee, 1)?;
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
        Ok(Self { member, share })
    }

    pub fn directory(&self) -> Hash {
        self.member.member_directory().expect("checked member")
    }

    pub fn strand(&self) -> Strand {
        self.member.strand()
    }

    fn check_share(&self) -> Result<Hash> {
        self.member.member_directory()?;
        require(
            self.member.core.proofs[0].nonce == self.share.commitment(),
            "wrong renewal contribution",
        )?;
        self.member.check_sender_work()?;
        Ok(self.member.id())
    }
}

impl Transaction {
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
    seed: Hash,
    tip: Hash,
    members: Vec<RenewalSubmission>,
    effects: Effects,
    counts: BTreeMap<References, usize>,
}

impl RenewalBatch {
    pub fn new(directory: Hash) -> Self {
        let mut seed = [0; 32];
        OsRng.fill_bytes(&mut seed);
        Self {
            directory,
            seed,
            tip: seed,
            members: Vec::new(),
            effects: Effects::default(),
            counts: BTreeMap::new(),
        }
    }

    pub fn count(&self) -> usize {
        self.members.len()
    }

    pub fn append(&mut self, chain: &Ledger, submission: RenewalSubmission) -> Result<()> {
        self.push(chain, submission)
    }

    fn push(&mut self, view: &impl View, submission: RenewalSubmission) -> Result<()> {
        require(
            self.count() < BATCH_SIZE && submission.directory() == self.directory,
            "wrong or completed directory",
        )?;
        let row = submission.check_share()?;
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
        self.tip = link(self.tip, row);
        self.members.push(submission);
        Ok(())
    }

    /// Build a complete transaction and recheck every member at the current
    /// tip before giving it to the ordinary relay and miner packing code.
    pub fn settle(&self, chain: &Ledger) -> Result<Transaction> {
        let tx = self.combine(chain)?;
        chain.validate_transaction(&tx)?;
        Ok(tx)
    }

    fn combine(&self, view: &impl View) -> Result<Transaction> {
        require(self.count() == BATCH_SIZE, "incomplete renewal batch")?;
        let directory = Directory::checked(view, self.counts.keys().copied().collect())?;
        require(
            self.directory == directory.id,
            "different renewal directory",
        )?;
        let mut total = Share::zero();
        let fees = std::array::from_fn(|i| self.members[i].member.fee());
        let mut core = Core {
            strand: view.strand(),
            scale: view.next_scale(),
            boundary: previous_period(view.next_height()),
            stamp: Stamp::default(),
            anchor: view.period_anchor(),
            fee: batch_fee(&fees)?,
            inputs: vec![],
            outputs: vec![],
            proofs: vec![],
        };
        let mut auth = Vec::new();
        let mut stamps = [Stamp::default(); BATCH_SIZE];
        for (i, s) in self.members.iter().enumerate() {
            total.add(&s.share);
            let tx = &s.member;
            core.inputs.push(tx.core.inputs[0].clone());
            core.outputs.push(tx.core.outputs[0].clone());
            core.proofs.push(tx.core.proofs[0].clone());
            auth.push(tx.auth[0].clone());
            stamps[i] = tx.core.stamp;
        }
        let moved = total.value;
        compact::check_aggregate(&core.outputs, core.fee, moved, total.audit)?;
        let proof = Proof::prove_debit(&core.projection_message(moved), total.ordinary, &mut OsRng);
        core.verify_debit(moved, proof)?;
        let seal = Seal {
            moved,
            proof,
            audit: total.audit,
            seed: self.seed,
            fees,
            stamps,
            tip: self.tip,
        };
        Ok(Transaction {
            core,
            projection: Projection::Batch(Box::new(seal)),
            auth,
        })
    }
}

fn batch_fee(fees: &[u64; BATCH_SIZE]) -> Result<u64> {
    let mut total = 0u64;
    for &fee in fees {
        check_payment_fee(fee, 1)?;
        total = total
            .checked_add(fee)
            .ok_or(Error("renewal fee overflow"))?;
    }
    check_payment_fee(total, BATCH_SIZE)?;
    Ok(total)
}

#[derive(Clone)]
pub(super) struct Seal {
    pub moved: u64,
    proof: Proof,
    audit: Fr,
    seed: Hash,
    fees: [u64; BATCH_SIZE],
    stamps: [Stamp; BATCH_SIZE],
    tip: Hash,
}

impl Encode for Seal {
    fn encode(&self, out: &mut Vec<u8>) {
        self.moved.encode(out);
        self.proof.encode(out);
        self.audit.encode(out);
        self.seed.encode(out);
        for fee in self.fees {
            crate::codec::write_varint(fee, out);
        }
        for stamp in self.stamps {
            stamp.bits().encode(out);
        }
        self.tip.encode(out);
    }
}

impl Decode for Seal {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let moved = u64::decode(r)?;
        let proof = Proof::decode(r)?;
        let audit = Fr::decode(r)?;
        let seed = r.array()?;
        let mut fees = [0; BATCH_SIZE];
        for fee in &mut fees {
            *fee = crate::codec::read_varint(r)?;
        }
        let mut stamps = [Stamp::default(); BATCH_SIZE];
        for stamp in &mut stamps {
            *stamp = Stamp::from_bits(u32::decode(r)?)?;
        }
        let tip = r.array()?;
        Ok(Self {
            moved,
            proof,
            audit,
            seed,
            fees,
            stamps,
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
        let directory = Directory::checked(view, counts.into_keys().collect())?;
        // Reject even a bad final stamp or link before checking the
        // aggregate opening and the 64 individual payment proofs.
        let mut members = Vec::with_capacity(BATCH_SIZE);
        let mut tip = self.seed;
        for (i, &stamp) in self.stamps.iter().enumerate() {
            let member = tx.member(i, directory.id, self.fees[i], stamp);
            member.member_directory()?;
            member.check_sender_work()?;
            tip = link(tip, member.id());
            members.push(member);
        }
        require(tip == self.tip, "invalid renewal work chain")?;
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

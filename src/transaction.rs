//! Confidential payments. Verification reads the parent state without
//! mutating it. A block can accumulate conflicts and apply all changes once.
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    amounts::Conversion,
    clsag::{Member, Ring, Signature, Statement, key_image},
    curve::{Compressed, H, Point, Scalar, WIDTH, commitment, random, scalar},
    hash,
    range::{MAX_OUTPUTS, RangeProof},
    relation::Proof,
};
use crate::output::{Opening, Output, Payment, RingRecord, Role};
use crate::protocol::{OutputId, References, RingPolicy, Strand, previous_period};
use crate::{Error, Hash, RING_SIZE, Result, require, select};
use rand::seq::SliceRandom;
use rand_core::CryptoRngCore;
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// Default and minimum fee in atoms per ordinary payment or registered seat.
pub const PAYMENT_FEE: u64 = 1;
/// This part of each seat's existing registration fee permanently leaves
/// the current pool, including when the payer mines the registration.
pub const REGISTRATION_BURN: u64 = 1;
const _: () = assert!(REGISTRATION_BURN <= PAYMENT_FEE);
/// Default and minimum fee in atoms per signed renewal, paid on settlement.
pub const RENEWAL_FEE: u64 = 2;
pub const MIN_BATCH_FEE: u64 = BATCH_SIZE as u64 * RENEWAL_FEE;

/// Limit per payment. Every renewal member is a separate 1 → 1 payment.
pub const PAYMENT_LIMIT: usize = 2;
pub const MAX_INPUTS: usize = PAYMENT_LIMIT;
const MAX_EMBEDDED_PROOF: usize = 16 * 1024;
const _: () = assert!(PAYMENT_LIMIT <= MAX_OUTPUTS);
// Minimum for a non-batch payment, counting only the ring, action, image,
// and mandatory CLSAG. Batches independently carry 64 authorizations.
pub(crate) const MIN_SIGNED_INPUT_BYTES: usize =
    references::BYTES + 1 + WIDTH + Signature::PAYMENT_BYTES;
mod expiry;
mod renewal;
pub use renewal::{
    BATCH_SIZE, FerryReservation, FerryRoster, FerrySeat, RenewalBatch, RenewalSubmission,
};
mod references;
mod wire;
mod work;
use expiry::Projection;
use fail_stop::funding::compact::{self, Credit};
use fail_stop::funding::serial::{Possession, Serial};
use work::Stamp;
pub use work::WorkLevel;
pub(crate) use work::{FerryWork, MAX_LEVEL};

pub mod fail_stop;
pub use fail_stop::funding::{FundingInvoice, FundingProof};

const VERSION: u8 = if cfg!(feature = "experimental-v15") {
    15
} else {
    14
};

pub(crate) const fn by_version(v14: usize, v15: usize) -> usize {
    if VERSION == 15 { v15 } else { v14 }
}

pub(crate) fn check_payment_fee(fee: u64, signed: usize) -> Result<()> {
    check_fee_bounds(fee, PAYMENT_FEE * signed as u64)
}

/// An admissible fee leaves room for a positive payment.
pub(crate) fn check_fee_bounds(fee: u64, minimum: u64) -> Result<()> {
    require(
        (minimum..crate::amount::CAPACITY).contains(&fee),
        "payment fee outside monetary bounds",
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FerryState {
    Registered,
    Redeemed,
}

impl Projection {
    fn check_rings<'a>(
        &self,
        view: &impl View,
        rings: impl IntoIterator<Item = &'a References>,
    ) -> Result<()> {
        let policy = match self {
            Self::Current | Self::Registration(_) => RingPolicy::Payment,
            Self::Member(_) | Self::Batch(_) | Self::Solo(_) => RingPolicy::Renewal,
        };
        crate::protocol::validate_rings_with(rings, view.next_height(), view.spend_ages(), policy)
    }
}

pub(crate) trait View {
    fn ferry_state(&self, id: OutputId) -> Option<FerryState>;
    fn check_construction(
        &self,
        proof: crate::ledger::FerryCertificate,
        seat: OutputId,
        directory: Hash,
    ) -> Result<()>;
    fn strand(&self) -> Strand;
    fn next_height(&self) -> u64;
    fn spend_ages(&self) -> crate::protocol::SpendAges {
        crate::protocol::SpendAges::default()
    }
    fn period_anchor(&self) -> Hash;
    fn tip(&self) -> Hash;
    fn difficulty(&self) -> Result<u64>;
    fn next_scale(&self) -> DecimalScale;
    fn record(&self, id: OutputId) -> Option<RingRecord>;
    // Swaps settle in their funding period. Only a retained output can
    // supply the lock binding, never an expired ring witness.
    fn retained_output(&self, id: OutputId) -> Option<&Output>;
    fn credit(&self, id: OutputId) -> Option<Credit> {
        self.record(id)?.credit
    }
    fn spent(&self, image: &Compressed) -> bool;
    fn consumed(&self, lock: OutputId) -> bool;
    fn used(&self, key: &Compressed) -> bool;
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Ordinary,
    Claim(OutputId, Hash),
    Refund(OutputId),
}

impl Action {
    pub fn lock(self) -> Option<OutputId> {
        match self {
            Self::Ordinary => None,
            Self::Claim(id, _) | Self::Refund(id) => Some(id),
        }
    }

    fn validate(self, output: RingRecord, at: u64) -> Result<Role> {
        let terms = output.terms().ok_or(Error("missing swap lock"))?;
        match self {
            Self::Claim(_, preimage) => {
                require(at < terms.refund_at, "claim expired")?;
                require(
                    hash(b"swap/condition", &[&preimage]) == terms.condition,
                    "wrong swap witness",
                )?;
                Ok(Role::Claim)
            }
            Self::Refund(_) => {
                require(at >= terms.refund_at, "premature refund")?;
                Ok(Role::Refund)
            }
            Self::Ordinary => Err(Error("missing swap action")),
        }
    }
}

#[derive(Clone)]
struct Input {
    ids: References,
    action: Action,
    serial: Option<Serial>,
    image: Point,
    pseudo: Point,
    conversion: Option<Conversion>,
}

impl Input {
    fn ring(&self, view: &impl View) -> Result<Ring> {
        let mut ring = Vec::with_capacity(RING_SIZE);
        if let Some(lock) = self.action.lock() {
            require(self.ids.contains(&lock), "swap outside ring")?;
            require(!view.consumed(lock), "swap already settled")?;
        }
        for id in self.ids {
            let output = view.record(id).ok_or(Error("unknown ring member"))?;
            let role = if self.action.lock() == Some(id) {
                self.action.validate(output, view.next_height())?
            } else {
                // A conditional key may never bypass its lock as an ordinary input.
                Role::Ordinary
            };
            ring.push(Member {
                destination: output.public(role)?,
                commitment: output.value,
            });
        }
        ring.try_into().map_err(|_| Error("invalid ring"))
    }

    fn bind(&self, ring: &mut Ring, scale: DecimalScale, message: Hash) -> Result<Scalar> {
        require(
            self.conversion.is_some() == Conversion::required(self.ids[0], scale)?,
            "wrong conversion proof count",
        )?;
        let Some(conversion) = self.conversion else {
            return Ok(Scalar::ZERO);
        };
        let mut records = Vec::new();
        for row in ring.iter() {
            row.destination.encode(&mut records);
            row.commitment.encode(&mut records);
        }
        let digest = hash(
            b"transaction/rounding/v7",
            &[&message, &self.image.compress(), &records],
        );
        Ok(conversion.bind(ring, &self.ids, scale, self.pseudo, digest))
    }

    fn statement<'a>(&self, ring: &'a Ring, message: Hash) -> Statement<'a> {
        Statement {
            message,
            ring,
            pseudo: self.conversion.map_or(self.pseudo, |c| c.original),
            image: self.image,
        }
    }

    fn verify(&self, view: &impl View, message: Hash, auth: &Authorization) -> Result<()> {
        let mut ring = self.ring(view)?;
        self.bind(&mut ring, view.next_scale(), message)?;
        if let Some(lock) = self.action.lock() {
            // Without this equality proof a decoy owner could burn another
            // party's lock by naming it while signing for a different member.
            let i = self
                .ids
                .binary_search(&lock)
                .map_err(|_| Error("missing lock"))?;
            let link = auth.link.ok_or(Error("missing swap binding"))?;
            link.verify_binding(&message, ring[i].destination, self.image)?;
        } else {
            require(auth.link.is_none(), "extraneous swap binding")?;
        }
        match (self.serial, &auth.possession) {
            (Some(serial), Some(proof)) => proof.verify(&message, serial)?,
            (None, None) => {}
            _ => return Err(Error("missing serial possession")),
        }
        self.statement(&ring, message).verify(&auth.clsag)
    }
}

#[derive(Clone)]
struct Authorization {
    clsag: Signature,
    possession: Option<Possession>,
    link: Option<Proof>,
}

#[derive(Clone)]
pub struct Transaction {
    core: Core,
    projection: Projection,
    auth: Vec<Authorization>,
}

/// The part signed by the expiry proofs, before CLSAG signs the full statement.
#[derive(Clone)]
struct Core {
    strand: Strand,
    scale: DecimalScale,
    fee: u64,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    boundary: u64,
    stamp: Stamp,
    anchor: Hash,
    // One joint proof for a payment, independent proofs for batch members.
    proofs: Vec<PaymentProof>,
}

#[derive(Clone)]
struct PaymentProof {
    range: RangeProof,
    nonce: Hash,
    funding: FundingProof,
}

#[derive(Default, Clone)]
pub(crate) struct Effects {
    pub seats: BTreeMap<OutputId, FerryState>,
    pub images: BTreeSet<Compressed>,
    pub locks: BTreeSet<OutputId>,
    pub keys: BTreeSet<Compressed>,
}

impl Effects {
    // All checks use the parent. Registrations in this same block can
    // never satisfy a redemption, regardless of transaction ordering.
    pub fn check_seats(&self, view: &impl View) -> Result<()> {
        for (&id, &state) in &self.seats {
            match state {
                FerryState::Registered => {
                    require(view.ferry_state(id).is_none(), "seat already registered")?
                }
                FerryState::Redeemed => require(
                    view.ferry_state(id) == Some(FerryState::Registered),
                    "unconfirmed or redeemed ferry seat",
                )?,
            }
        }
        Ok(())
    }

    pub fn add_output(&mut self, view: &impl View, output: &Output) -> Result<()> {
        require(output.scale() == view.next_scale(), "wrong output scale")?;
        output.check_window(view.next_height())?;
        for key in output.keys() {
            let encoded = key.compress();
            require(
                !view.used(&encoded) && self.keys.insert(encoded),
                "duplicate destination",
            )?;
        }
        Ok(())
    }

    /// Only accepted, disjoint payments can be removed from a pool.
    pub(crate) fn forget(&mut self, tx: &Transaction) {
        for id in tx.ferry_changes().keys() {
            self.seats.remove(id);
        }
        for image in tx.images() {
            self.images.remove(&image);
        }
        for serial in tx.serials() {
            self.images.remove(&serial.marker());
        }
        for lock in tx.actions().filter_map(Action::lock) {
            self.locks.remove(&lock);
        }
        for key in tx.outputs().iter().flat_map(Output::keys) {
            self.keys.remove(&key.compress());
        }
    }

    pub fn merge(&mut self, next: Self) -> Result<()> {
        self.merge_if(next, || Ok(()))
    }

    /// Reject repeated serials, images and locks before proofs or trail work.
    /// No pending index changes until every check has succeeded.
    pub(crate) fn include(
        &mut self,
        tx: &Transaction,
        view: &impl View,
        check_trail: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.merge_if(tx.effects(view)?, || {
            tx.verify_proofs(view)?;
            check_trail()
        })
    }

    fn merge_if(&mut self, next: Self, check: impl FnOnce() -> Result<()>) -> Result<()> {
        require(self.images.is_disjoint(&next.images), "duplicate key image")?;
        require(
            self.locks.is_disjoint(&next.locks),
            "duplicate swap settlement",
        )?;
        require(self.keys.is_disjoint(&next.keys), "duplicate destination")?;
        require(
            next.seats.keys().all(|id| !self.seats.contains_key(id)),
            "conflicting ferry seat",
        )?;
        check()?;
        self.seats.extend(next.seats);
        self.images.extend(next.images);
        self.locks.extend(next.locks);
        self.keys.extend(next.keys);
        Ok(())
    }
}

impl Transaction {
    pub fn strand(&self) -> Strand {
        self.core.strand
    }
    pub fn scale(&self) -> DecimalScale {
        self.core.scale
    }
    pub fn fee(&self) -> u64 {
        self.core.fee
    }
    /// Bytes of mandatory conservation evidence included in the slave body.
    pub fn conservation_bytes(&self) -> usize {
        self.core
            .proofs
            .iter()
            .map(|p| p.funding.as_bytes().len())
            .sum()
    }
    pub fn id(&self) -> Hash {
        hash(b"transaction", &[&self.bytes()])
    }
    pub fn outputs(&self) -> &[Output] {
        &self.core.outputs
    }
    pub fn images(&self) -> impl Iterator<Item = Compressed> + '_ {
        self.core.inputs.iter().map(|item| item.image.compress())
    }

    pub(crate) fn serials(&self) -> impl Iterator<Item = Serial> + '_ {
        self.core.inputs.iter().filter_map(|input| input.serial)
    }

    pub(crate) fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        self.core.inputs.iter().map(|item| item.action)
    }

    pub(crate) fn references(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.core.inputs.iter().flat_map(|item| item.ids).chain(
            self.ferry_registrations()
                .iter()
                .map(FerryReservation::output),
        )
    }

    pub(crate) fn rings(&self) -> impl Iterator<Item = &References> {
        self.core.inputs.iter().map(|input| &input.ids)
    }

    // The action on a swap already names its exact source. Ordinary
    // inputs retain every member, regardless of earlier appearances.
    pub(crate) fn possible_sources(&self, index: usize) -> &[OutputId] {
        let input = &self.core.inputs[index];
        match &input.action {
            Action::Ordinary => &input.ids,
            Action::Claim(id, _) | Action::Refund(id) => std::slice::from_ref(id),
        }
    }

    fn encode_statement(&self, out: &mut Vec<u8>) {
        self.core
            .write_statement(out, &self.projection, self.core.stamp);
    }

    fn message(&self) -> Hash {
        let mut bytes = Vec::new();
        self.encode_statement(&mut bytes);
        hash(b"transaction/statement", &[&bytes])
    }

    pub(crate) fn effects(&self, view: &impl View) -> Result<Effects> {
        require(
            self.core.strand == view.strand(),
            "wrong transaction strand",
        )?;
        require(
            self.core.scale == view.next_scale(),
            "wrong transaction scale",
        )?;
        self.projection
            .check_counts(self.core.inputs.len(), self.outputs().len())?;
        require(
            self.auth.len() == self.core.inputs.len(),
            "wrong signature count",
        )?;
        self.projection.check_rings(view, self.rings())?;
        require(
            self.expiry_boundary() == previous_period(view.next_height())
                && self.core.anchor == view.period_anchor(),
            "stale expiry period",
        )?;
        self.check_period()?;
        if let Projection::Batch(seal) = &self.projection {
            require(seal.parent == view.tip(), "stale renewal parent")?;
        }
        let mut changes = Effects::default();
        self.check_ferry(view, &mut changes)?;
        for input in &self.core.inputs {
            let image = input.image.compress();
            require(
                !view.spent(&image) && changes.images.insert(image),
                "spent key image",
            )?;
            require(
                input.serial.is_some() == input.action.lock().is_none(),
                "wrong serial mode",
            )?;
            if let Some(serial) = input.serial {
                let marker = serial.marker();
                require(
                    !view.spent(&marker) && changes.images.insert(marker),
                    "spent debit serial",
                )?;
            }
            if let Some(lock) = input.action.lock() {
                require(
                    !view.consumed(lock) && changes.locks.insert(lock),
                    "spent swap lock",
                )?;
            }
        }
        for output in &self.core.outputs {
            require(output.binding.is_some(), "missing checked amount binding")?;
            changes.add_output(view, output)?;
        }
        Ok(changes)
    }

    pub(crate) fn verify(&self, view: &impl View) -> Result<Effects> {
        let effects = self.effects(view)?;
        self.verify_proofs(view)?;
        Ok(effects)
    }

    fn verify_proofs(&self, view: &impl View) -> Result<()> {
        match &self.projection {
            Projection::Batch(seal) => seal.verify(self, view)?,
            Projection::Member(_) => return Err(Error("incomplete renewal")),
            Projection::Current | Projection::Registration(_) | Projection::Solo(_) => {
                self.check_sender_work()?;
                if let Projection::Solo(solo) = &self.projection {
                    solo.verify(&self.core)?;
                }
                self.verify_payment(view)?;
            }
        }
        Ok(())
    }

    fn verify_payment(&self, view: &impl View) -> Result<()> {
        require(self.core.proofs.len() == 1, "wrong proof count")?;
        let proof = &self.core.proofs[0];
        let paid = self
            .core
            .inputs
            .iter()
            .fold(Point::IDENTITY, |p, i| p + i.pseudo);
        let mut commitments: Vec<_> = self.core.outputs.iter().map(Output::commitment).collect();
        let received = commitments
            .iter()
            .fold(*H * scalar(self.core.fee), |p, &c| p + c);
        require(paid == received, "amount or fee mismatch")?;
        let message = self.message();
        for (input, auth) in self.core.inputs.iter().zip(&self.auth) {
            input.verify(view, message, auth)?;
            if let Some(conversion) = input.conversion {
                conversion.append_ranges(self.core.scale.ratio(), &mut commitments);
            }
        }
        proof.range.verify(&commitments)?;
        compact::verify(view, self, &proof.funding)
    }
}

pub(crate) struct Spend {
    pub id: OutputId,
    pub action: Action,
    pub opening: Opening,
}

#[derive(zeroize::ZeroizeOnDrop)]
struct SigningMasks {
    difference: Scalar,
    adjustment: Scalar,
}

impl Spend {
    pub fn units(&self, scale: DecimalScale) -> Result<u64> {
        DecimalScale::at_height(self.id.height).value_at(self.opening.amount, scale)
    }

    fn prepare(
        &self,
        mask: Scalar,
        ids: References,
        scale: DecimalScale,
        witnesses: &mut Vec<(u64, Scalar)>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Input, SigningMasks)> {
        let units = self.units(scale)?;
        let conversion = if Conversion::required(ids[0], scale)? {
            let old = DecimalScale::at_height(self.id.height).precedes(scale);
            Some(Conversion::prepare(
                self.opening.amount,
                old,
                scale.ratio(),
                witnesses,
                rng,
            ))
        } else {
            None
        };
        let (conversion, original_mask, adjustment) = match conversion {
            Some((proof, original, effective)) => (Some(proof), original, effective - mask),
            None => (None, mask, Scalar::ZERO),
        };
        let input = Input {
            ids,
            action: self.action,
            serial: self
                .action
                .lock()
                .is_none()
                .then(|| Serial::new(self.opening.debit))
                .transpose()?,
            image: key_image(self.opening.secret),
            pseudo: commitment(units, mask),
            conversion,
        };
        Ok((
            input,
            SigningMasks {
                difference: self.opening.mask - original_mask,
                adjustment,
            },
        ))
    }

    fn authorize(
        &self,
        input: &Input,
        masks: SigningMasks,
        view: &impl View,
        message: Hash,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Authorization> {
        let mut ring = input.ring(view)?;
        let weight = input.bind(&mut ring, view.next_scale(), message)?;
        let difference = masks.difference + weight * masks.adjustment;
        let i = input
            .ids
            .binary_search(&self.id)
            .map_err(|_| Error("missing real input"))?;
        let secret = self.opening.secret;
        let clsag = input
            .statement(&ring, message)
            .sign(i, secret, difference, rng)?;
        let link = self
            .action
            .lock()
            .map(|_| Proof::bind_image(&message, secret, rng));
        let possession = input
            .serial
            .map(|serial| Possession::prove(&message, serial, self.opening.debit, rng))
            .transpose()?;
        Ok(Authorization {
            clsag,
            link,
            possession,
        })
    }
}

#[cfg(test)]
fn build(
    view: &impl View,
    index: &[OutputId],
    spends: &[Spend],
    payments: &mut [Payment],
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    build_with_work(
        view,
        index,
        spends,
        payments,
        fee,
        WorkLevel::default(),
        rng,
    )
}

pub(crate) fn build_with_work(
    view: &impl View,
    index: &[OutputId],
    spends: &[Spend],
    payments: &mut [Payment],
    fee: u64,
    level: WorkLevel,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    build_payment(view, index, spends, payments, fee, level, None, rng)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_payment(
    view: &impl View,
    index: &[OutputId],
    spends: &[Spend],
    payments: &mut [Payment],
    fee: u64,
    level: WorkLevel,
    registrations: Option<Vec<FerryReservation>>,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    check_payment_fee(fee, 1)?;
    let mut nonce = [0; 32];
    rng.fill_bytes(&mut nonce);
    require(
        (1..=MAX_INPUTS).contains(&spends.len()),
        "invalid input count",
    )?;
    require(
        (1..=PAYMENT_LIMIT).contains(&payments.len()),
        "invalid output count",
    )?;
    let scale = view.next_scale();
    let boundary = previous_period(view.next_height());
    require(
        spends
            .iter()
            .all(|s| previous_period(s.id.height) == boundary),
        "older inputs require a renewal",
    )?;
    let mut total_in = 0u128;
    for spend in spends {
        total_in += u128::from(spend.units(scale)?);
    }
    let total_out = payments.iter().map(|p| u128::from(p.amount)).sum::<u128>() + u128::from(fee);
    require(total_in == total_out, "unbalanced payment")?;
    let real: Vec<_> = spends.iter().map(|s| s.id).collect();
    let mut augmented;
    let available = if spends.len() == 1 && spends[0].action.lock().is_some() {
        augmented = index.to_vec();
        let position = select::index_position(&augmented, real[0], view.next_height());
        augmented.insert(position, real[0]);
        &augmented[..]
    } else {
        index
    };
    let rings = select::rings_with(available, &real, view.next_height(), view.spend_ages(), rng)?;
    payments.shuffle(rng);
    let mut openings = Zeroizing::new(Vec::with_capacity(payments.len() + 3 * spends.len()));
    let mut outputs = Vec::new();
    for payment in payments {
        let (output, mask) = payment.seal(view.strand(), scale, rng)?;
        outputs.push(output);
        openings.push((payment.amount, mask));
    }
    finish(
        view,
        spends,
        &rings,
        outputs,
        openings,
        match registrations {
            Some(seats) => Mode::Registration(nonce, seats),
            None => Mode::Payment(nonce),
        },
        fee,
        level,
        rng,
    )
}

/// Spend one old receipt directly. The remaining ring members are passive
/// decoys, with no registration or cooperation required from their owners.
pub(crate) fn renew_public(
    view: &impl View,
    spend: Spend,
    ring: References,
    recipient: crate::output::Address,
    fee: u64,
    level: WorkLevel,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    check_fee_bounds(fee, RENEWAL_FEE)?;
    let moved = spend.units(view.next_scale())?;
    require(moved > fee, "renewal does not cover fee")?;
    require(
        matches!(spend.action, Action::Ordinary),
        "invalid renewal input",
    )?;
    let amount = moved - fee;
    let (output, mask) =
        Payment::ordinary(recipient, amount).seal(view.strand(), view.next_scale(), rng)?;
    let mut nonce = [0; 32];
    rng.fill_bytes(&mut nonce);
    finish(
        view,
        &[spend],
        &[ring],
        vec![output],
        Zeroizing::new(vec![(amount, mask)]),
        Mode::Solo { nonce, moved },
        fee,
        level,
        rng,
    )
}

enum Mode {
    Payment(Hash),
    Registration(Hash, Vec<FerryReservation>),
    Member { directory: Hash, commitment: Hash },
    Solo { nonce: Hash, moved: u64 },
}

#[allow(clippy::too_many_arguments)]
fn finish(
    view: &impl View,
    spends: &[Spend],
    rings: &[References],
    mut outputs: Vec<Output>,
    mut openings: Zeroizing<Vec<(u64, Scalar)>>,
    mode: Mode,
    fee: u64,
    level: WorkLevel,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    let (nonce, policy) = match &mode {
        Mode::Payment(nonce) | Mode::Registration(nonce, _) => (*nonce, RingPolicy::Payment),
        Mode::Member { commitment, .. } => (*commitment, RingPolicy::Renewal),
        Mode::Solo { nonce, .. } => (*nonce, RingPolicy::Renewal),
    };
    require(spends.len() == rings.len(), "wrong ring count")?;
    crate::protocol::validate_rings_with(rings, view.next_height(), view.spend_ages(), policy)?;
    let scale = view.next_scale();
    let funding = if spends.iter().any(|s| s.action.lock().is_some()) {
        require(spends.len() == 1, "single swap settlement required")?;
        compact::settle_swap(&spends[0], &outputs, &openings, rng)?
    } else {
        compact::prove(view, spends, rings, &mut outputs, &openings, fee, rng)?
    };
    let mut remaining = openings
        .iter()
        .fold(Scalar::ZERO, |sum, (_, mask)| sum + *mask);
    let mut inputs = Vec::new();
    let mut differences = Vec::with_capacity(spends.len());
    for (i, spend) in spends.iter().enumerate() {
        let mask = if i + 1 == spends.len() {
            remaining
        } else {
            random(rng)
        };
        remaining -= mask;
        let (input, difference) = spend.prepare(mask, rings[i], scale, &mut openings, rng)?;
        differences.push(difference);
        inputs.push(input);
    }
    require(
        funding.as_bytes().len() <= MAX_EMBEDDED_PROOF,
        "oversized embedded proof",
    )?;
    let range = RangeProof::prove(&openings, rng)?;
    let mut core = Core {
        strand: view.strand(),
        scale,
        fee,
        inputs,
        outputs,
        boundary: previous_period(view.next_height()),
        stamp: Stamp::default(),
        anchor: view.period_anchor(),
        proofs: vec![PaymentProof {
            range,
            nonce,
            funding,
        }],
    };
    let projection = match mode {
        Mode::Payment(_) => Projection::Current,
        Mode::Registration(_, seats) => Projection::Registration(seats),
        Mode::Member { directory, .. } => Projection::Member(directory),
        Mode::Solo { moved, .. } => Projection::solo(&core, moved, openings[0].1, rng),
    };
    projection.check_fee(fee)?;
    core.stamp = Stamp::solve(&core, &projection, level)?;
    let mut tx = Transaction {
        core,
        projection,
        auth: Vec::new(),
    };
    let message = tx.message();
    for ((spend, input), masks) in spends.iter().zip(&tx.core.inputs).zip(differences) {
        tx.auth
            .push(spend.authorize(input, masks, view, message, rng)?);
    }
    tx.effects(view)?;
    Ok(tx)
}

#[cfg(test)]
pub(crate) mod tests;

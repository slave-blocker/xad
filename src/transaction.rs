//! Confidential payments. Verification reads the parent state without
//! mutating it. A block can accumulate conflicts and apply all changes once.
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader, put_list};
use crate::crypto::{
    amounts::Conversion,
    clsag::{Member, Ring, Signature, Statement, key_image},
    curve::{Compressed, H, Point, Scalar, WIDTH, commitment, random, scalar},
    hash,
    range::{MAX_OUTPUTS, RangeProof},
    relation::Proof,
};
use crate::output::{Opening, Output, Payment, RingRecord, Role};
use crate::pool::proof::{Columns, DebitWitness};
use crate::protocol::{OutputId, References, Strand, validate_references};
use crate::{Error, Hash, RING_SIZE, Result, require, select};
use rand::seq::SliceRandom;
use rand_core::CryptoRngCore;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

pub const MAX_INPUTS: usize = 16;
// References, action tag, image, pseudo-output and the mandatory CLSAG.
// Swap inputs carry additional bytes. Used only to bound wire list lengths.
pub(crate) const MIN_SIGNED_INPUT_BYTES: usize =
    RING_SIZE * 2 + 1 + 2 * WIDTH + (RING_SIZE + 2) * WIDTH;
mod expiry;
mod references;
use expiry::Projection;
use fail_stop::funding::serial::{Possession, Serial};

pub mod fail_stop;
pub use fail_stop::funding::{FundingInvoice, FundingProof};

const VERSION: u8 = 6;

pub(crate) trait View {
    fn strand(&self) -> Strand;
    fn next_height(&self) -> u64;
    fn next_scale(&self) -> DecimalScale;
    fn record(&self, id: OutputId) -> Option<RingRecord>;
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

impl Encode for Action {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Ordinary => 0u8.encode(out),
            Self::Claim(id, preimage) => {
                1u8.encode(out);
                id.encode(out);
                preimage.encode(out);
            }
            Self::Refund(id) => {
                2u8.encode(out);
                id.encode(out);
            }
        }
    }
}

impl Decode for Action {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Ordinary),
            1 => Ok(Self::Claim(OutputId::decode(input)?, input.array()?)),
            2 => Ok(Self::Refund(OutputId::decode(input)?)),
            _ => Err(Error("invalid spend action")),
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
    columns: Columns,
}

impl Encode for Input {
    fn encode(&self, out: &mut Vec<u8>) {
        references::encode(&self.ids, out);
        self.action.encode(out);
        if let Some(serial) = self.serial {
            serial.encode(out);
        }
        self.image.encode(out);
        self.pseudo.encode(out);
        if let Some(conversion) = self.conversion {
            conversion.encode(out);
        }
        self.columns.encode(out);
    }
}

impl Input {
    fn read(input: &mut Reader<'_>, scale: DecimalScale) -> Result<Self> {
        let ids = references::decode(input)?;
        let action = Action::decode(input)?;
        let serial = action
            .lock()
            .is_none()
            .then(|| Serial::decode(input))
            .transpose()?;
        Ok(Self {
            ids,
            action,
            serial,
            image: Point::decode(input)?,
            pseudo: Point::decode(input)?,
            conversion: if Conversion::required(ids[0], scale)? {
                Some(Conversion::decode(input)?)
            } else {
                None
            },
            columns: Columns::decode(input)?,
        })
    }

    fn ring(&self, view: &impl View) -> Result<Ring> {
        validate_references(&self.ids, view.next_height())?;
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

    fn bind(&self, ring: &mut Ring, scale: DecimalScale, message: Hash) -> Result<Vec<Scalar>> {
        require(
            self.conversion.is_some() == Conversion::required(self.ids[0], scale)?,
            "wrong conversion proof count",
        )?;
        let (mut weights, digest) = self.columns.bind(ring, self.pseudo, message, self.image)?;
        if let Some(conversion) = self.conversion {
            weights.push(conversion.bind(ring, &self.ids, scale, self.pseudo, digest));
        }
        Ok(weights)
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
    range: RangeProof,
    // A detached funding proof can occupy this transcript nonce.
    nonce: Hash,
}

impl Encode for Transaction {
    fn encode(&self, out: &mut Vec<u8>) {
        self.encode_statement(out);
        for auth in &self.auth {
            auth.clsag.encode(out);
            if let Some(proof) = &auth.possession {
                proof.encode(out);
            }
            if let Some(proof) = &auth.link {
                proof.encode(out);
            }
        }
    }
}

impl Decode for Transaction {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let version = u8::decode(input)?;
        require(version == VERSION, "unknown transaction version")?;
        let strand = Strand::decode(input)?;
        let fee = u64::decode(input)?;
        let scale = DecimalScale::decode(input)?;
        let count = u32::decode(input)? as usize;
        require((1..=MAX_INPUTS).contains(&count), "invalid input count")?;
        let inputs = (0..count)
            .map(|_| Input::read(input, scale))
            .collect::<Result<Vec<_>>>()?;
        let count = usize::from(u8::decode(input)?);
        require((1..=MAX_OUTPUTS).contains(&count), "invalid output count")?;
        let outputs = (0..count)
            .map(|_| Output::read_payment(input, scale))
            .collect::<Result<_>>()?;
        let nonce = input.array()?;
        require(u8::decode(input)? == 0, "unsupported projection tag")?;
        let range = RangeProof::decode(input)?;
        let projection = Projection::decode(input)?;
        let mut auth = Vec::with_capacity(inputs.len());
        for item in &inputs {
            let clsag = Signature::decode(input)?;
            let link = item
                .action
                .lock()
                .map(|_| Proof::decode(input))
                .transpose()?;
            let possession = item.serial.map(|_| Possession::decode(input)).transpose()?;
            auth.push(Authorization {
                clsag,
                link,
                possession,
            });
        }
        Ok(Self {
            core: Core {
                strand,
                scale,
                fee,
                inputs,
                outputs,
                range,
                nonce,
            },
            projection,
            auth,
        })
    }
}

#[derive(Default, Clone)]
pub(crate) struct Effects {
    pub images: BTreeSet<Compressed>,
    pub locks: BTreeSet<OutputId>,
    pub keys: BTreeSet<Compressed>,
}

impl Effects {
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

    pub fn merge(&mut self, next: Self) -> Result<()> {
        require(self.images.is_disjoint(&next.images), "duplicate key image")?;
        require(
            self.locks.is_disjoint(&next.locks),
            "duplicate swap settlement",
        )?;
        require(self.keys.is_disjoint(&next.keys), "duplicate destination")?;
        self.images.extend(next.images);
        self.locks.extend(next.locks);
        self.keys.extend(next.keys);
        Ok(())
    }
}

impl Encode for Core {
    fn encode(&self, out: &mut Vec<u8>) {
        VERSION.encode(out);
        self.strand.encode(out);
        self.fee.encode(out);
        self.scale.encode(out);
        put_list(&self.inputs, out);
        (self.outputs.len() as u8).encode(out);
        for output in &self.outputs {
            output.write_payment(out);
        }
        self.nonce.encode(out);
        0u8.encode(out);
        self.range.encode(out);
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
        self.core.inputs.iter().flat_map(|item| item.ids)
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
        self.core.encode(out);
        self.projection.encode(out);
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
        require(
            (1..=MAX_INPUTS).contains(&self.core.inputs.len()),
            "invalid input count",
        )?;
        require(
            (1..=MAX_OUTPUTS).contains(&self.core.outputs.len()),
            "invalid output count",
        )?;
        require(
            self.auth.len() == self.core.inputs.len(),
            "wrong signature count",
        )?;
        let mut changes = Effects::default();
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
            require(output.binding.is_some(), "missing amount binding")?;
            changes.add_output(view, output)?;
        }
        Ok(changes)
    }

    pub(crate) fn verify(&self, view: &impl View) -> Result<Effects> {
        let effects = self.effects(view)?;
        self.verify_projection(view.next_height())?;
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
        self.core.range.verify(&commitments)?;
        Ok(effects)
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
    columns: Zeroizing<Vec<Scalar>>,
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
        debits: &mut DebitWitness,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Input, SigningMasks)> {
        let units = self.units(scale)?;
        let conversion = if Conversion::required(ids[0], scale)? {
            let old = DecimalScale::at_height(self.id.height).epoch() < scale.epoch();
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
        let (columns, mut masks) = Columns::create(&ids, self.id, (units, mask), debits, rng)?;
        let (conversion, original_mask) = match conversion {
            Some((proof, original, effective)) => {
                masks.push(effective - mask);
                (Some(proof), original)
            }
            None => (None, mask),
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
            columns,
        };
        Ok((
            input,
            SigningMasks {
                difference: self.opening.mask - original_mask,
                columns: masks,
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
        let weights = input.bind(&mut ring, view.next_scale(), message)?;
        let difference = weights
            .into_iter()
            .zip(masks.columns.iter())
            .fold(masks.difference, |sum, (w, m)| sum + w * *m);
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

pub(crate) fn build(
    view: &impl View,
    index: &[OutputId],
    spends: &[Spend],
    payments: &mut [Payment],
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    require(
        (1..=MAX_INPUTS).contains(&spends.len()),
        "invalid input count",
    )?;
    require(
        (1..=MAX_OUTPUTS).contains(&payments.len()),
        "invalid output count",
    )?;
    let scale = view.next_scale();
    // Each side contains at most 16 u64 amounts plus the public fee.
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
        let position = augmented.partition_point(|id| id < &real[0]);
        augmented.insert(position, real[0]);
        &augmented[..]
    } else {
        index
    };
    let rings = select::rings(available, &real, view.next_height(), rng)?;
    payments.shuffle(rng);
    let mut openings = Zeroizing::new(Vec::with_capacity(payments.len() + 3 * spends.len()));
    let mut outputs = Vec::new();
    for payment in payments {
        let (output, mask) = payment.seal(view.strand(), scale, rng)?;
        outputs.push(output);
        openings.push((payment.amount, mask));
    }
    let mut nonce = [0; 32];
    rng.fill_bytes(&mut nonce);
    finish(view, spends, &rings, outputs, openings, nonce, fee, rng)
}

#[allow(clippy::too_many_arguments)]
fn finish(
    view: &impl View,
    spends: &[Spend],
    rings: &[References],
    outputs: Vec<Output>,
    mut openings: Zeroizing<Vec<(u64, Scalar)>>,
    nonce: Hash,
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Transaction> {
    let scale = view.next_scale();
    let mut remaining = openings
        .iter()
        .fold(Scalar::ZERO, |sum, (_, mask)| sum + *mask);
    let mut inputs = Vec::new();
    let mut differences = Vec::with_capacity(spends.len());
    let pseudo_masks = remaining;
    let mut debits = DebitWitness::new(view.next_height());
    for (i, spend) in spends.iter().enumerate() {
        let mask = if i + 1 == spends.len() {
            remaining
        } else {
            random(rng)
        };
        remaining -= mask;
        let (input, difference) =
            spend.prepare(mask, rings[i], scale, &mut openings, &mut debits, rng)?;
        differences.push(difference);
        inputs.push(input);
    }
    let range = RangeProof::prove(&openings, rng)?;
    let core = Core {
        strand: view.strand(),
        scale,
        fee,
        inputs,
        outputs,
        range,
        nonce,
    };
    let projection = core.prove_projection(&debits, pseudo_masks, rng);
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

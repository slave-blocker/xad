//! A single sender submission. Only the transaction goes into a slave.
//! This optional exact prover learns the debit and the output mask.
use super::*;
use crate::output::{Address, Output, Payment};
use crate::protocol::{References, RingPolicy};
use crate::transaction::{
    Action, RENEWAL_FEE, Spend, WorkLevel, check_fee_bounds, fail_stop::funding::Binding, finish,
};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{AeadInPlace, KeyInit},
};

#[derive(ZeroizeOnDrop)]
pub(super) struct ProverKey(Scalar);

impl ProverKey {
    pub fn new(rng: &mut impl CryptoRngCore) -> Self {
        Self(random(rng))
    }

    pub fn public(&self) -> Point {
        G * self.0
    }

    pub fn open(&self, tx: &Transaction, note: &Capsule) -> Result<Secret> {
        require(
            tx.is_renewal() && tx.outputs().len() == 1,
            "expected solo renewal",
        )?;
        require(tx.core.proof.nonce == note.id(), "unsigned capsule")?;
        let output = &tx.outputs()[0];
        let context = associated(
            tx.strand(),
            tx.period_anchor(),
            tx.scale(),
            tx.fee(),
            output,
        );
        let (cipher, nonce) = derive(
            note.ephemeral * self.0,
            note.ephemeral,
            self.public(),
            context,
        );
        let mut bytes = Zeroizing::new(note.body.to_vec());
        cipher
            .decrypt_in_place((&nonce).into(), &context, &mut *bytes)
            .map_err(|_| Error("opening authentication failed"))?;
        let mut input = Reader::new(&bytes);
        let gross = u64::decode(&mut input)?;
        let mask = Zeroizing::new(Scalar::decode(&mut input)?);
        require(
            input.remaining() == 0 && tx.fee() < gross && gross <= CAPACITY,
            "invalid renewal opening",
        )?;
        let net = gross - tx.fee();
        require(
            output.commitment() == commitment(net, *mask)
                && output.binding.as_deref() == Some(&Binding::normalized(net, *mask)),
            "opening disagrees with payment",
        )?;
        Ok(Secret {
            atoms: gross.into(),
            mask: *mask,
        })
    }

    /// The confidential worker receives an ordered note per solo. Ordinary
    /// transactions and reward claims never require a note.
    pub fn total(&self, txs: &[Transaction], notes: &[Capsule]) -> Result<Secret> {
        let mut notes = notes.iter();
        let mut debit = Secret::public(0);
        for tx in txs.iter().filter(|tx| tx.is_renewal()) {
            let note = notes.next().ok_or(Error("missing renewal opening"))?;
            debit = debit + self.open(tx, note)?;
            require(debit.atoms <= i128::from(CAPACITY), "oversized debit")?;
        }
        require(notes.next().is_none(), "extra renewal opening")?;
        Ok(debit)
    }
}

fn associated(
    strand: Strand,
    anchor: Hash,
    scale: DecimalScale,
    fee: u64,
    output: &Output,
) -> Hash {
    hash(
        b"research/master/delivery/context/1",
        &[
            &strand.bytes(),
            &anchor,
            &scale.bytes(),
            &fee.bytes(),
            &output.bytes(),
        ],
    )
}

fn derive(
    shared: Point,
    ephemeral: Point,
    to: Point,
    context: Hash,
) -> (XChaCha20Poly1305, [u8; 24]) {
    let shared = Zeroizing::new(shared.compress());
    let fields: &[&[u8]] = &[&shared[..], &ephemeral.compress(), &to.compress(), &context];
    let key = Zeroizing::new(hash(b"research/master/delivery/key/1", fields));
    let mut nonce = [0; 24];
    nonce.copy_from_slice(&hash(b"research/master/delivery/nonce/1", fields)[..24]);
    (XChaCha20Poly1305::new((&*key).into()), nonce)
}

#[derive(Clone)]
pub(super) struct Capsule {
    ephemeral: Point,
    body: [u8; 76],
}

impl Capsule {
    fn id(&self) -> Hash {
        hash(b"research/master/delivery/1", &[&self.bytes()])
    }

    fn seal(
        to: Point,
        context: Hash,
        gross: u64,
        mask: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(!to.is_identity(), "empty recipient")?;
        let r = Zeroizing::new(random(rng));
        let ephemeral = G * *r;
        let (cipher, nonce) = derive(to * *r, ephemeral, to, context);
        let mut bytes = Zeroizing::new(Vec::with_capacity(76));
        gross.encode(&mut bytes);
        mask.encode(&mut bytes);
        cipher
            .encrypt_in_place((&nonce).into(), &context, &mut *bytes)
            .map_err(|_| Error("opening encryption failed"))?;
        let body = bytes[..]
            .try_into()
            .map_err(|_| Error("wrong capsule size"))?;
        Ok(Self { ephemeral, body })
    }
}

impl Encode for Capsule {
    fn encode(&self, out: &mut Vec<u8>) {
        self.ephemeral.encode(out);
        self.body.encode(out);
    }
}

impl Decode for Capsule {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            ephemeral: Point::decode(input)?,
            body: input.array()?,
        })
    }
}

pub(super) struct Submission {
    pub tx: Transaction,
    pub note: Capsule,
}

impl Encode for Submission {
    fn encode(&self, out: &mut Vec<u8>) {
        self.tx.encode(out);
        self.note.encode(out);
    }
}

impl Decode for Submission {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let tx = Transaction::decode(input)?;
        let note = Capsule::decode(input)?;
        require(
            tx.is_renewal() && tx.core.proof.nonce == note.id(),
            "wrong delivery",
        )?;
        Ok(Self { tx, note })
    }
}

/// Same construction as renew_solo, using its existing signed attachment.
/// The sender knows a pinned public key before pressing Send. The private
/// worker is not contacted here and need not be online at send time.
pub(super) fn send(
    view: &impl View,
    spend: Spend,
    ring: References,
    recipient: Address,
    fee: u64,
    to: Point,
    rng: &mut impl CryptoRngCore,
) -> Result<Submission> {
    let ((gross, mask), note, tx) = renew(view, spend, ring, recipient, fee, Some(to), rng)?;
    drop((gross, mask));
    Ok(Submission {
        tx,
        note: note.ok_or(Error("missing delivery"))?,
    })
}

/// Retain the output opening only inside the wallet until its local proof
/// has been made. The limits path does not create an encrypted delivery.
pub(super) fn renew(
    view: &impl View,
    spend: Spend,
    ring: References,
    recipient: Address,
    fee: u64,
    to: Option<Point>,
    rng: &mut impl CryptoRngCore,
) -> Result<(
    (Zeroizing<u64>, Zeroizing<Scalar>),
    Option<Capsule>,
    Transaction,
)> {
    check_fee_bounds(fee, RENEWAL_FEE)?;
    let gross = spend.units(view.next_scale())?;
    require(gross > fee && gross <= CAPACITY, "invalid renewal value")?;
    require(
        matches!(spend.action, Action::Ordinary),
        "invalid renewal input",
    )?;
    let net = gross - fee;
    let (output, mask) =
        Payment::ordinary(recipient, net).seal(view.strand(), view.next_scale(), rng)?;
    let note = if let Some(to) = to {
        let context = associated(
            view.strand(),
            view.period_anchor(),
            view.next_scale(),
            fee,
            &output,
        );
        Some(Capsule::seal(to, context, gross, mask, rng)?)
    } else {
        None
    };
    let tx = finish(
        view,
        &[spend],
        &[ring],
        vec![output],
        Zeroizing::new(vec![(net, mask)]),
        RingPolicy::Renewal,
        note.as_ref().map(Capsule::id),
        fee,
        WorkLevel::default(),
        rng,
    )?;
    Ok(((Zeroizing::new(gross), Zeroizing::new(mask)), note, tx))
}

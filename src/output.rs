//! One-time destinations and encrypted Pedersen openings.
//! Ordinary outputs have one recipient. A swap has a second delivery of the
//! same opening to the original depositor for the timeout path.
use crate::amount::{CAPACITY, DecimalScale};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{G, H, Point, Scalar, challenge, commitment, random, scalar},
    hash,
};
use crate::protocol::{MINER_SHARE, Strand, check_swap_window};
use crate::transaction::fail_stop::funding::{Binding, compact::Credit, serial};
use crate::{Error, Hash, Result, require};
use bls12_381::{G1Projective as G1, Scalar as Fr};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{AeadInPlace, KeyInit},
};
use rand_core::CryptoRngCore;
use zeroize::{ZeroizeOnDrop, Zeroizing};

pub(crate) mod invoice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Address {
    view: Point,
    spend: Point,
    debit: G1,
}

impl Encode for Address {
    fn encode(&self, out: &mut Vec<u8>) {
        self.view.encode(out);
        self.spend.encode(out);
        self.debit.encode(out);
    }
}

impl Decode for Address {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let view = Point::decode(input)?;
        let spend = Point::decode(input)?;
        require(view != spend, "address keys must differ")?;
        let debit = G1::decode(input)?;
        require(debit != G1::identity(), "empty debit address")?;
        Ok(Self { view, spend, debit })
    }
}

#[derive(ZeroizeOnDrop)]
pub(crate) struct Account {
    pub view: Scalar,
    pub spend: Scalar,
}

impl Account {
    pub fn generate(rng: &mut impl CryptoRngCore) -> Self {
        Self {
            view: random(rng),
            spend: random(rng),
        }
    }

    pub(crate) fn invoice_account(&self, nonce: Hash) -> Self {
        let secret = Zeroizing::new(crate::crypto::curve::pack(self.spend));
        let fields: &[&[u8]] = &[&secret[..], &nonce];
        Self {
            spend: challenge(b"funding/spend", fields),
            view: challenge(b"funding/view", fields),
        }
    }

    pub fn address(&self) -> Address {
        Address {
            view: G * self.view,
            spend: G * self.spend,
            debit: serial::account_key(self.spend),
        }
    }
}

#[derive(ZeroizeOnDrop)]
pub(crate) struct Opening {
    pub secret: Scalar,
    pub debit: Fr,
    pub amount: u64,
    pub mask: Scalar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Ordinary = 0,
    Claim = 1,
    Refund = 2,
}

#[derive(Clone)]
struct Delivery {
    key: Point,
    ephemeral: Point,
    ciphertext: [u8; 76],
}

impl Encode for Delivery {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.encode(out);
        self.ephemeral.encode(out);
        self.ciphertext.encode(out);
    }
}

impl Decode for Delivery {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            key: Point::decode(input)?,
            ephemeral: Point::decode(input)?,
            ciphertext: input.array()?,
        })
    }
}

struct Secrets {
    offset: Zeroizing<Scalar>,
    cipher: XChaCha20Poly1305,
    nonce: [u8; 24],
    mask: Zeroizing<Scalar>,
}

impl Secrets {
    fn derive(shared: Point, ephemeral: Point, strand: Strand, role: Role) -> Self {
        let shared = Zeroizing::new(shared.compress());
        let ephemeral = ephemeral.compress();
        let context = [strand.index() as u8, role as u8];
        let fields: &[&[u8]] = &[&shared[..], &ephemeral, &context];
        let offset = Zeroizing::new(challenge(b"note/offset", fields));
        let key = Zeroizing::new(hash(b"note/key", fields));
        let cipher = XChaCha20Poly1305::new((&*key).into());
        let mut nonce = [0; 24];
        nonce.copy_from_slice(&hash(b"note/nonce", fields)[..24]);
        Self {
            offset,
            mask: Zeroizing::new(challenge(b"note/mask/v1", fields)),
            cipher,
            nonce,
        }
    }
}

impl Delivery {
    fn associated_data(value: Point, scale: DecimalScale) -> Vec<u8> {
        let mut data = value.bytes();
        scale.encode(&mut data);
        data
    }

    fn seal(
        to: Address,
        strand: Strand,
        role: Role,
        scale: DecimalScale,
        opening: (u64, Scalar),
        value: Point,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Self, Scalar)> {
        Self::seal_with(to, strand, role, scale, opening, value, random(rng))
    }

    fn seal_with(
        to: Address,
        strand: Strand,
        role: Role,
        scale: DecimalScale,
        opening: (u64, Scalar),
        value: Point,
        ephemeral_secret: Scalar,
    ) -> Result<(Self, Scalar)> {
        let r = Zeroizing::new(ephemeral_secret);
        let ephemeral = G * *r;
        let keys = Secrets::derive(to.view * *r, ephemeral, strand, role);
        let key = to.spend + G * *keys.offset;
        require(!key.is_identity(), "invalid one-time key")?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(76));
        opening.0.encode(&mut bytes);
        opening.1.encode(&mut bytes);
        keys.cipher
            .encrypt_in_place(
                (&keys.nonce).into(),
                &Self::associated_data(value, scale),
                &mut *bytes,
            )
            .map_err(|_| Error("opening encryption failed"))?;
        let ciphertext = bytes[..]
            .try_into()
            .map_err(|_| Error("wrong delivery length"))?;
        Ok((
            Self {
                key,
                ephemeral,
                ciphertext,
            },
            *keys.offset,
        ))
    }

    fn open(
        &self,
        account: &Account,
        strand: Strand,
        role: Role,
        value: Point,
        scale: DecimalScale,
        compact: bool,
    ) -> Option<Opening> {
        let keys = Secrets::derive(self.ephemeral * account.view, self.ephemeral, strand, role);
        let length = if compact { 24 } else { 76 };
        let mut bytes = Zeroizing::new(self.ciphertext[..length].to_vec());
        keys.cipher
            .decrypt_in_place(
                (&keys.nonce).into(),
                &Self::associated_data(value, scale),
                &mut *bytes,
            )
            .ok()?;
        let mut input = Reader::new(&bytes);
        let amount = u64::decode(&mut input).ok()?;
        let mask = if compact {
            *keys.mask
        } else {
            Scalar::decode(&mut input).ok()?
        };
        let secret = account.spend + *keys.offset;
        if G * secret != self.key || commitment(amount, mask) != value {
            return None;
        }
        Some(Opening {
            debit: serial::opening(account.spend, *keys.offset),
            secret,
            amount,
            mask,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub condition: Hash,
    pub refund_at: u64,
}

impl Encode for Terms {
    fn encode(&self, out: &mut Vec<u8>) {
        self.condition.encode(out);
        self.refund_at.encode(out);
    }
}

impl Decode for Terms {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            condition: input.array()?,
            refund_at: u64::decode(input)?,
        })
    }
}

#[derive(Clone)]
pub struct Output {
    scale: DecimalScale,
    value: Point,
    recipient: Delivery,
    lock: Option<Box<(Terms, Delivery)>>,
    pub(crate) invoice: Option<Hash>,
    pub(crate) binding: Option<Box<Binding>>,
    pub(crate) first_split: bool,
    pub(crate) debit: Option<Box<G1>>,
}

/// Only the public part of a ring statement. It contains neither encrypted
/// openings nor the ephemeral keys required to scan or receive a payment.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RingRecord {
    pub value: Point,
    destination: Point,
    lock: Option<(Terms, Point)>,
    pub(crate) credit: Option<Credit>,
}

impl RingRecord {
    pub fn terms(self) -> Option<Terms> {
        self.lock.map(|(terms, _)| terms)
    }

    pub fn public(self, role: Role) -> Result<Point> {
        match (role, self.lock) {
            (Role::Ordinary, None) | (Role::Claim, Some(_)) => Ok(self.destination),
            (Role::Refund, Some((_, refund))) => Ok(refund),
            _ => Err(Error("wrong output role")),
        }
    }
}

impl Encode for RingRecord {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.destination.encode(out);
        if let Some(credit) = self.credit {
            // Version 11 credits have a split marker and no amount interval.
            3u8.encode(out);
            credit.encode(out);
        } else if let Some((terms, refund)) = self.lock {
            1u8.encode(out);
            terms.encode(out);
            refund.encode(out);
        } else {
            0u8.encode(out);
        }
    }
}

impl Decode for RingRecord {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let value = Point::decode(input)?;
        let destination = Point::decode(input)?;
        let tag = u8::decode(input)?;
        let credit = (tag == 3).then(|| Credit::decode(input)).transpose()?;
        let lock = match tag {
            0 | 3 => None,
            1 => Some((Terms::decode(input)?, Point::decode(input)?)),
            _ => return Err(Error("invalid ring record")),
        };
        Ok(Self {
            value,
            destination,
            lock,
            credit,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Payment {
    pub recipient: Address,
    pub amount: u64,
    pub swap: Option<(Terms, Address)>,
}

impl Payment {
    pub fn ordinary(recipient: Address, amount: u64) -> Self {
        Self {
            recipient,
            amount,
            swap: None,
        }
    }

    pub fn seal(
        &self,
        strand: Strand,
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Output, Scalar)> {
        let Some((terms, refund)) = self.swap else {
            return self.compact(strand, scale, rng);
        };
        let mask = random(rng);
        let value = commitment(self.amount, mask);
        require(!value.is_identity(), "identity commitment")?;
        let opening = (self.amount, mask);
        let (recipient, _) = Delivery::seal(
            self.recipient,
            strand,
            Role::Claim,
            scale,
            opening,
            value,
            rng,
        )?;
        let (back, _) = Delivery::seal(refund, strand, Role::Refund, scale, opening, value, rng)?;
        let lock = Some(Box::new((terms, back)));
        Ok((
            Output {
                scale,
                value,
                recipient,
                lock,
                debit: None,
                invoice: None,
                first_split: false,
                binding: Some(Box::new(Binding::normalized(self.amount, mask))),
            },
            mask,
        ))
    }

    // Ordinary recipients can derive the mask from the shared secret.
    // A swap still delivers the same randomly chosen mask to both parties.
    fn compact(
        &self,
        strand: Strand,
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Output, Scalar)> {
        let r = Zeroizing::new(random(rng));
        let ephemeral = G * *r;
        let keys = Secrets::derive(self.recipient.view * *r, ephemeral, strand, Role::Ordinary);
        let key = self.recipient.spend + G * *keys.offset;
        let mask = *keys.mask;
        let value = commitment(self.amount, mask);
        require(
            !key.is_identity() && !value.is_identity(),
            "invalid payment destination or commitment",
        )?;
        let mut bytes = Zeroizing::new(self.amount.bytes());
        keys.cipher
            .encrypt_in_place(
                (&keys.nonce).into(),
                &Delivery::associated_data(value, scale),
                &mut *bytes,
            )
            .map_err(|_| Error("opening encryption failed"))?;
        let mut ciphertext = [0; 76];
        ciphertext[..24].copy_from_slice(&bytes);
        Ok((
            Output {
                scale,
                value,
                recipient: Delivery {
                    key,
                    ephemeral,
                    ciphertext,
                },
                lock: None,
                debit: Some(Box::new(serial::destination(
                    self.recipient.debit,
                    *keys.offset,
                ))),
                invoice: None,
                first_split: false,
                binding: Some(Box::new(Binding::normalized(self.amount, mask))),
            },
            mask,
        ))
    }
}

// The 16 bootstrap outputs share one public amount. Each destination
// and delivery still uses fresh randomness.
fn reward_value(amount: u64) -> Point {
    static USUAL: std::sync::LazyLock<Point> =
        std::sync::LazyLock::new(|| *H * scalar(MINER_SHARE));
    if amount == MINER_SHARE {
        *USUAL
    } else {
        *H * scalar(amount)
    }
}

impl Output {
    // Ferries keep the two positions of an ordinary split separate.
    // Position is assigned after shuffling and is independent of ownership.
    pub(crate) fn is_split(outputs: &[Self]) -> bool {
        outputs.len() == 2 && outputs.iter().all(|o| o.lock.is_none())
    }

    pub(crate) fn check_split_markers(outputs: &[Self]) -> Result<()> {
        let split = Self::is_split(outputs);
        require(
            outputs
                .iter()
                .enumerate()
                .all(|(i, o)| o.first_split == (i == 0 && split)),
            "wrong credit split marker",
        )
    }

    pub fn scale(&self) -> DecimalScale {
        self.scale
    }

    pub fn terms(&self) -> Option<Terms> {
        self.lock.as_ref().map(|lock| lock.0)
    }

    pub(crate) fn commitment(&self) -> Point {
        self.value
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = Point> + '_ {
        std::iter::once(self.recipient.key).chain(self.lock.iter().map(|lock| lock.1.key))
    }

    fn delivery(&self, role: Role) -> Option<&Delivery> {
        match (role, self.lock.as_deref()) {
            (Role::Ordinary, None) | (Role::Claim, Some(_)) => Some(&self.recipient),
            (Role::Refund, Some((_, refund))) => Some(refund),
            _ => None,
        }
    }

    pub(crate) fn record(&self) -> RingRecord {
        RingRecord {
            value: self.value,
            destination: self.recipient.key,
            credit: Credit::from_output(self),
            lock: self.lock.as_ref().map(|lock| (lock.0, lock.1.key)),
        }
    }

    pub(crate) fn open(&self, account: &Account, strand: Strand, role: Role) -> Option<Opening> {
        let opening = if let Some(nonce) = self.invoice {
            if role != Role::Ordinary {
                return None;
            }
            let child = account.invoice_account(nonce);
            self.invoice_delivery().open(&child, strand, false).ok()?
        } else {
            self.delivery(role)?.open(
                account,
                strand,
                role,
                self.value,
                self.scale,
                self.binding.is_some() && self.lock.is_none(),
            )?
        };
        if role == Role::Ordinary
            && (opening.debit == Fr::zero()
                || self.debit.as_deref() != Some(&(G1::generator() * opening.debit)))
        {
            return None;
        }
        match &self.binding {
            Some(binding) => {
                if opening.amount > CAPACITY
                    || **binding != Binding::normalized(opening.amount, opening.mask)
                {
                    return None;
                }
            }
            None if opening.mask != Scalar::ZERO => return None,
            _ => {}
        }
        Some(opening)
    }

    pub(crate) fn reward(
        to: Address,
        strand: Strand,
        amount: u64,
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        Self::reward_with(to, strand, amount, scale, random(rng))
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn prover_reward(
        to: Address,
        strand: Strand,
        amount: u64,
        scale: DecimalScale,
        ticket: &Hash,
        slot: u8,
    ) -> Result<Self> {
        // Public delivery lets every verifier reproduce the exact destination.
        let r = challenge(b"paid-checkpoint/output/v3", &[ticket, &[slot]]);
        Self::reward_with(to, strand, amount, scale, r)
    }

    fn reward_with(
        to: Address,
        strand: Strand,
        amount: u64,
        scale: DecimalScale,
        r: Scalar,
    ) -> Result<Self> {
        require(amount != 0, "empty miner payment")?;
        let value = reward_value(amount);
        let (recipient, offset) = Delivery::seal_with(
            to,
            strand,
            Role::Ordinary,
            scale,
            (amount, Scalar::ZERO),
            value,
            r,
        )?;
        Ok(Self {
            scale,
            value,
            recipient,
            lock: None,
            invoice: None,
            first_split: false,
            binding: None,
            debit: Some(Box::new(serial::destination(to.debit, offset))),
        })
    }

    pub(crate) fn check_reward(&self, amount: u64) -> Result<()> {
        require(
            self.lock.is_none()
                && self.invoice.is_none()
                && self.binding.is_none()
                && !self.first_split
                && amount > 0
                && self.value == reward_value(amount),
            "incorrect miner reward",
        )
    }

    pub(crate) fn check_window(&self, at: u64) -> Result<()> {
        require(
            match &self.debit {
                Some(key) => self.lock.is_none() && **key != G1::identity(),
                None => self.lock.is_some(),
            },
            "invalid output debit key",
        )?;
        if let Some(lock) = &self.lock {
            check_swap_window(at, lock.0.refund_at)?;
            require(
                self.recipient.key != lock.1.key,
                "duplicate swap destination",
            )?;
        }
        Ok(())
    }
}

// Keep the public coinbase encoding stable. Tags 8 through 13 belong
// to retired payment formats. Only ordinary and invoice outputs can
// carry the first-position bit used for ferry grouping.
const REWARD: u8 = 7;
const PAYMENT: u8 = 14;
const INVOICE: u8 = 15;
const LOCK: u8 = 16;
const FIRST_SPLIT: u8 = 0x80;

impl Encode for Output {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.recipient.encode(out);
        self.scale.encode(out);
        if self.binding.is_none() {
            REWARD.encode(out);
            self.debit.as_ref().expect("reward debit key").encode(out);
            return;
        }
        self.write_details(out);
    }
}

impl Output {
    fn write_details(&self, out: &mut Vec<u8>) {
        let marker = if self.first_split { FIRST_SPLIT } else { 0 };
        if let Some(nonce) = self.invoice {
            (INVOICE | marker).encode(out);
            nonce.encode(out);
        } else if let Some(lock) = &self.lock {
            LOCK.encode(out);
            lock.0.encode(out);
            lock.1.encode(out);
        } else {
            (PAYMENT | marker).encode(out);
        }
        self.binding.as_ref().expect("private payment").encode(out);
        if let Some(key) = &self.debit {
            key.encode(out);
        }
    }

    pub(crate) fn write_payment(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.recipient.key.encode(out);
        self.recipient.ephemeral.encode(out);
        out.extend_from_slice(&self.recipient.ciphertext[..24]);
        self.write_details(out);
        if self.lock.is_some() {
            out.extend_from_slice(&self.recipient.ciphertext[24..]);
        }
    }

    pub(crate) fn read_payment(input: &mut Reader<'_>, scale: DecimalScale) -> Result<Self> {
        let value = Point::decode(input)?;
        let key = Point::decode(input)?;
        let ephemeral = Point::decode(input)?;
        let mut ciphertext = [0; 76];
        ciphertext[..24].copy_from_slice(input.take(24)?);
        let recipient = Delivery {
            key,
            ephemeral,
            ciphertext,
        };
        let mut output = Self::read_details(input, value, recipient, scale)?;
        require(output.binding.is_some(), "missing amount binding")?;
        if output.lock.is_some() {
            output.recipient.ciphertext[24..].copy_from_slice(input.take(52)?);
        }
        Ok(output)
    }

    fn read_details(
        input: &mut Reader<'_>,
        value: Point,
        recipient: Delivery,
        scale: DecimalScale,
    ) -> Result<Self> {
        let wire = u8::decode(input)?;
        let first_split = wire & FIRST_SPLIT != 0;
        let tag = wire & !FIRST_SPLIT;
        require(
            matches!(tag, PAYMENT | INVOICE) || (!first_split && matches!(tag, REWARD | LOCK)),
            "unsupported output format",
        )?;
        require(
            !matches!(tag, PAYMENT | INVOICE) || recipient.ciphertext[24..] == [0; 52],
            "invalid payment padding",
        )?;
        let invoice = (tag == INVOICE).then(|| input.array()).transpose()?;
        let lock = if tag == LOCK {
            Some(Box::new((Terms::decode(input)?, Delivery::decode(input)?)))
        } else {
            None
        };
        let binding = (tag != REWARD)
            .then(|| Binding::decode(input).map(Box::new))
            .transpose()?;
        let debit = (tag != LOCK)
            .then(|| G1::decode(input).map(Box::new))
            .transpose()?;
        Ok(Self {
            debit,
            value,
            recipient,
            scale,
            lock,
            invoice,
            binding,
            first_split,
        })
    }
}

impl Decode for Output {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let value = Point::decode(input)?;
        let recipient = Delivery::decode(input)?;
        let scale = DecimalScale::decode(input)?;
        Self::read_details(input, value, recipient, scale)
    }
}

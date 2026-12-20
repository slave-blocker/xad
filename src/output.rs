//! One-time destinations and encrypted Pedersen openings.
//! Ordinary outputs have one recipient. A swap has a second delivery of the
//! same opening to the original depositor for the timeout path.
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{G, H, Point, Scalar, challenge, commitment, random, scalar},
    hash,
};
use crate::protocol::{MINER_SHARE, SPEND_AGE, Strand, expiry};
use crate::{Error, Hash, Result, require};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{AeadInPlace, KeyInit},
};
use rand_core::CryptoRngCore;
use zeroize::{ZeroizeOnDrop, Zeroizing};

#[cfg(feature = "experimental-fail-stop")]
pub(crate) mod invoice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Address {
    view: Point,
    spend: Point,
}

impl Encode for Address {
    fn encode(&self, out: &mut Vec<u8>) {
        self.view.encode(out);
        self.spend.encode(out);
    }
}

impl Decode for Address {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let view = Point::decode(input)?;
        let spend = Point::decode(input)?;
        require(view != spend, "address keys must differ")?;
        Ok(Self { view, spend })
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

    pub fn address(&self) -> Address {
        Address {
            view: G * self.view,
            spend: G * self.spend,
        }
    }
}

#[derive(ZeroizeOnDrop)]
pub(crate) struct Opening {
    pub secret: Scalar,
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
    ) -> Result<Self> {
        let r = Zeroizing::new(random(rng));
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
        Ok(Self {
            key,
            ephemeral,
            ciphertext,
        })
    }

    fn open(
        &self,
        account: &Account,
        strand: Strand,
        role: Role,
        value: Point,
        scale: DecimalScale,
    ) -> Option<Opening> {
        let keys = Secrets::derive(self.ephemeral * account.view, self.ephemeral, strand, role);
        let mut bytes = Zeroizing::new(self.ciphertext.to_vec());
        keys.cipher
            .decrypt_in_place(
                (&keys.nonce).into(),
                &Self::associated_data(value, scale),
                &mut *bytes,
            )
            .ok()?;
        let mut input = Reader::new(&bytes);
        let amount = u64::decode(&mut input).ok()?;
        let mask = Scalar::decode(&mut input).ok()?;
        let secret = account.spend + *keys.offset;
        if G * secret != self.key || commitment(amount, mask) != value {
            return None;
        }
        Some(Opening {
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
}

/// Only the public part of a ring statement. It contains neither encrypted
/// openings nor the ephemeral keys required to scan or receive a payment.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RingRecord {
    pub value: Point,
    destination: Point,
    lock: Option<(Terms, Point)>,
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
        if let Some((terms, refund)) = self.lock {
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
        let lock = match u8::decode(input)? {
            0 => None,
            1 => Some((Terms::decode(input)?, Point::decode(input)?)),
            _ => return Err(Error("invalid ring record")),
        };
        Ok(Self {
            value,
            destination,
            lock,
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
        mask: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Output> {
        let value = commitment(self.amount, mask);
        require(!value.is_identity(), "identity commitment")?;
        let role = if self.swap.is_some() {
            Role::Claim
        } else {
            Role::Ordinary
        };
        let opening = (self.amount, mask);
        let recipient = Delivery::seal(self.recipient, strand, role, scale, opening, value, rng)?;
        let lock = if let Some((terms, refund)) = self.swap {
            let back = Delivery::seal(refund, strand, Role::Refund, scale, opening, value, rng)?;
            Some(Box::new((terms, back)))
        } else {
            None
        };
        Ok(Output {
            scale,
            value,
            recipient,
            lock,
        })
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
            lock: self.lock.as_ref().map(|lock| (lock.0, lock.1.key)),
        }
    }

    pub(crate) fn open(&self, account: &Account, strand: Strand, role: Role) -> Option<Opening> {
        self.delivery(role)?
            .open(account, strand, role, self.value, self.scale)
    }

    pub(crate) fn reward(
        to: Address,
        strand: Strand,
        amount: u64,
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(amount != 0, "empty miner payment")?;
        let value = reward_value(amount);
        let recipient = Delivery::seal(
            to,
            strand,
            Role::Ordinary,
            scale,
            (amount, Scalar::ZERO),
            value,
            rng,
        )?;
        Ok(Self {
            scale,
            value,
            recipient,
            lock: None,
        })
    }

    pub(crate) fn check_reward(&self, amount: u64) -> Result<()> {
        require(
            self.lock.is_none() && amount > 0 && self.value == reward_value(amount),
            "incorrect miner reward",
        )
    }

    pub(crate) fn check_window(&self, at: u64) -> Result<()> {
        if let Some(lock) = &self.lock {
            let end = expiry(at)?;
            require(
                lock.0.refund_at.saturating_sub(at) > SPEND_AGE && lock.0.refund_at < end,
                "swap window unavailable",
            )?;
            require(
                self.recipient.key != lock.1.key,
                "duplicate swap destination",
            )?;
        }
        Ok(())
    }
}

impl Encode for Output {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.recipient.encode(out);
        self.scale.encode(out);
        u8::from(self.lock.is_some()).encode(out);
        if let Some(lock) = &self.lock {
            lock.0.encode(out);
            lock.1.encode(out);
        }
    }
}

impl Decode for Output {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let value = Point::decode(input)?;
        let recipient = Delivery::decode(input)?;
        let scale = DecimalScale::decode(input)?;
        let tag = u8::decode(input)?;
        require(tag <= 1, "invalid output tag")?;
        let lock = if tag & 1 == 1 {
            Some(Box::new((Terms::decode(input)?, Delivery::decode(input)?)))
        } else {
            None
        };
        Ok(Self {
            scale,
            value,
            recipient,
            lock,
        })
    }
}

//! CLSAG with two rows: ownership and the input's commitment difference.
use super::curve::{G, Point, Scalar, WIDTH, challenge, pack, random};
use super::{Hash, hash};
use crate::codec::{Decode, Encode, Reader};
use crate::{Result, require};
use rand_core::CryptoRngCore;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

pub const RING_SIZE: usize = 16;

#[derive(Clone, Copy)]
pub struct Member {
    pub destination: Point,
    pub commitment: Point,
}

pub type Ring = [Member; RING_SIZE];

pub(crate) fn image_base(destination: Point) -> Point {
    Point::derive(b"clsag/hp", &[&destination.compress()])
}

pub fn key_image(secret: Scalar) -> Point {
    image_base(G * secret) * secret
}

/// The key image, pseudo-output, and ring indices are in the signed prefix.
#[derive(Clone)]
pub struct Signature {
    auxiliary: Point,
    initial: Scalar,
    responses: [Scalar; RING_SIZE],
}

impl Encode for Signature {
    fn encode(&self, out: &mut Vec<u8>) {
        self.auxiliary.encode(out);
        self.initial.encode(out);
        for response in &self.responses {
            response.encode(out);
        }
    }
}

impl Decode for Signature {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let auxiliary = Point::decode(input)?;
        let initial = Scalar::decode(input)?;
        let mut responses = [Scalar::ZERO; RING_SIZE];
        for response in &mut responses {
            *response = Scalar::decode(input)?;
        }
        Ok(Self {
            auxiliary,
            initial,
            responses,
        })
    }
}

// A Curve41417 scalar uses 411 bits. In a payment the 17 high
// three-bit fragments fit in seven bytes. Keep the standalone signature
// encoding above for the separate experimental envelope.
const SCALARS: usize = RING_SIZE + 1;
const HIGH_BITS: usize = 3 * SCALARS;
const HIGH_BYTES: usize = HIGH_BITS.div_ceil(8);
const _: () = assert!(HIGH_BITS < 64);

impl Signature {
    pub(crate) const PAYMENT_BYTES: usize = WIDTH + SCALARS * (WIDTH - 1) + HIGH_BYTES;

    pub(crate) fn write_payment(&self, out: &mut Vec<u8>) {
        self.auxiliary.encode(out);
        let mut high = 0u64;
        for (i, s) in std::iter::once(&self.initial)
            .chain(&self.responses)
            .enumerate()
        {
            let bytes = pack(*s);
            out.extend_from_slice(&bytes[..WIDTH - 1]);
            high |= u64::from(bytes[WIDTH - 1]) << (3 * i);
        }
        out.extend_from_slice(&high.to_le_bytes()[..HIGH_BYTES]);
    }

    pub(crate) fn read_payment(input: &mut Reader<'_>) -> Result<Self> {
        let auxiliary = Point::decode(input)?;
        let low = input.take(SCALARS * (WIDTH - 1))?;
        let mut high = [0; 8];
        high[..HIGH_BYTES].copy_from_slice(input.take(HIGH_BYTES)?);
        let mut high = u64::from_le_bytes(high);
        require(high >> HIGH_BITS == 0, "non-canonical CLSAG fragments")?;
        let mut initial = Scalar::ZERO;
        let mut responses = [Scalar::ZERO; RING_SIZE];
        let scalars = std::iter::once(&mut initial).chain(&mut responses);
        for (s, part) in scalars.zip(low.chunks_exact(WIDTH - 1)) {
            let mut bytes = [0; WIDTH];
            bytes[..WIDTH - 1].copy_from_slice(part);
            bytes[WIDTH - 1] = (high & 7) as u8;
            high >>= 3;
            *s = Scalar::from_bytes(&bytes)?;
        }
        Ok(Self {
            auxiliary,
            initial,
            responses,
        })
    }
}

pub struct Statement<'a> {
    pub message: Hash,
    pub ring: &'a Ring,
    pub pseudo: Point,
    pub image: Point,
}

/// The coefficients bind both rows to the same hidden signing index.
struct Aggregation {
    prefix: Hash,
    ownership: Scalar,
    balance: Scalar,
    combined_image: Point,
}

impl Aggregation {
    fn new(statement: &Statement<'_>, auxiliary: Point) -> Result<Self> {
        require(
            !statement.image.is_identity() && !auxiliary.is_identity(),
            "identity key image",
        )?;
        require(!statement.pseudo.is_identity(), "identity pseudo-output")?;
        let mut keys = BTreeSet::new();
        let mut bytes = Vec::new();
        for member in statement.ring {
            require(
                !member.destination.is_identity() && !member.commitment.is_identity(),
                "identity ring member",
            )?;
            let key = member.destination.compress();
            require(keys.insert(key), "duplicate ring member")?;
            key.encode(&mut bytes);
            member.commitment.encode(&mut bytes);
        }
        statement.pseudo.encode(&mut bytes);
        statement.image.encode(&mut bytes);
        auxiliary.encode(&mut bytes);
        let ownership = challenge(b"clsag/ownership", &[&bytes]);
        let balance = challenge(b"clsag/balance", &[&bytes]);
        let prefix = hash(b"clsag/prefix", &[&bytes, &statement.message]);
        let combined_image = statement.image * ownership + auxiliary * balance;
        require(!combined_image.is_identity(), "identity aggregate image")?;
        Ok(Self {
            prefix,
            ownership,
            balance,
            combined_image,
        })
    }

    fn round(&self, l: Point, r: Point) -> Scalar {
        challenge(
            b"clsag/round",
            &[&self.prefix, &l.compress(), &r.compress()],
        )
    }

    fn step(&self, member: Member, pseudo: Point, c: Scalar, response: Scalar) -> Scalar {
        let difference = member.commitment - pseudo;
        let l = G * response
            + member.destination * (c * self.ownership)
            + difference * (c * self.balance);
        let r = image_base(member.destination) * response + self.combined_image * c;
        self.round(l, r)
    }
}

impl Statement<'_> {
    pub fn sign(
        &self,
        index: usize,
        secret: Scalar,
        difference: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Signature> {
        require(index < RING_SIZE, "signer outside ring")?;
        let real = self.ring[index];
        require(G * secret == real.destination, "wrong spending key")?;
        require(
            G * difference == real.commitment - self.pseudo,
            "wrong commitment difference",
        )?;
        let base = image_base(real.destination);
        require(base * secret == self.image, "wrong key image")?;
        let auxiliary = base * difference;
        let agg = Aggregation::new(self, auxiliary)?;
        let nonce = Zeroizing::new(random(rng));
        let mut responses = [Scalar::ZERO; RING_SIZE];
        let mut challenges = [Scalar::ZERO; RING_SIZE];
        let mut i = (index + 1) % RING_SIZE;
        challenges[i] = agg.round(G * *nonce, base * *nonce);
        while i != index {
            responses[i] = random(rng);
            let next = (i + 1) % RING_SIZE;
            challenges[next] = agg.step(self.ring[i], self.pseudo, challenges[i], responses[i]);
            i = next;
        }
        let combined = agg.ownership * secret + agg.balance * difference;
        responses[index] = *nonce - challenges[index] * combined;
        Ok(Signature {
            auxiliary,
            initial: challenges[0],
            responses,
        })
    }

    pub fn verify(&self, signature: &Signature) -> Result<()> {
        let agg = Aggregation::new(self, signature.auxiliary)?;
        let mut c = signature.initial;
        for (&member, response) in self.ring.iter().zip(signature.responses) {
            c = agg.step(member, self.pseudo, c, response);
        }
        require(c == signature.initial, "invalid CLSAG signature")
    }
}

#[test]
fn payment_encoding_preserves_all_signature_scalars() -> Result<()> {
    let mut rng = rand_core::OsRng;
    for initial in [Scalar::ZERO, -Scalar::ONE, random(&mut rng)] {
        let signature = Signature {
            auxiliary: G,
            initial,
            responses: std::array::from_fn(|i| match i % 3 {
                0 => Scalar::ZERO,
                1 => -Scalar::ONE,
                _ => random(&mut rng),
            }),
        };
        let mut bytes = Vec::new();
        signature.write_payment(&mut bytes);
        assert_eq!(bytes.len(), 926);
        assert_eq!(bytes.len(), Signature::PAYMENT_BYTES);
        let mut reader = Reader::new(&bytes);
        let decoded = Signature::read_payment(&mut reader)?;
        assert_eq!(reader.remaining(), 0);
        assert_eq!(signature.bytes(), decoded.bytes());
        assert!(Signature::read_payment(&mut Reader::new(&bytes[..925])).is_err());
        // All 411 bits set is outside the canonical scalar range.
        bytes[WIDTH..2 * WIDTH - 1].fill(0xff);
        bytes[Signature::PAYMENT_BYTES - HIGH_BYTES] |= 7;
        assert!(Signature::read_payment(&mut Reader::new(&bytes)).is_err());
    }
    Ok(())
}

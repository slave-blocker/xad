//! Curve41417 in extended Edwards coordinates, a = 1, d = 3617.
//! X/Z and Y/Z are affine coordinates, with XY = ZT.
use crate::codec::{Decode, Encode, Reader};
use crate::{Error, Result, require};
use crypto_bigint::{
    Encoding, Invert, U448, impl_modulus,
    modular::{ConstMontyForm, ConstMontyParams},
};
use rand_core::CryptoRngCore;
use sha3::digest::XofReader;
use std::ops::{Add, AddAssign, Mul, Neg, Sub};
use std::sync::LazyLock;
use subtle::{Choice, ConditionallySelectable, ConstantTimeEq};
use zeroize::Zeroizing;

impl_modulus!(
    Prime,
    U448,
    "000000003fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffef"
);
impl_modulus!(
    Order,
    U448,
    "0000000007ffffffffffffffffffffffffffffffffffffffffffffffffffeb3cc92414cf706022b36f1c0338ad63cf181b0e71a5e106af79"
);

type Field = ConstMontyForm<Prime, 7>;
pub type Scalar = ConstMontyForm<Order, 7>;

const D: Field = Field::new(&U448::from_u64(3617));
const SQRT_POWER: U448 = U448::from_be_hex(
    "000000000ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffc",
);
pub const WIDTH: usize = 52;
pub type Compressed = [u8; WIDTH];

pub fn scalar(n: u64) -> Scalar {
    Scalar::new(&U448::from_u64(n))
}

fn integer(bytes: &Compressed) -> U448 {
    let mut padded = [0; 56];
    padded[..WIDTH].copy_from_slice(bytes);
    U448::from_le_bytes(padded)
}

pub fn pack(value: Scalar) -> Compressed {
    let mut bytes = [0; WIDTH];
    bytes.copy_from_slice(&value.retrieve().to_le_bytes()[..WIDTH]);
    bytes
}

impl Encode for Scalar {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&pack(*self));
    }
}

impl Decode for Scalar {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let n = integer(&input.array()?);
        require(n < *Order::MODULUS.as_ref(), "non-canonical scalar")?;
        Ok(Scalar::new(&n))
    }
}

fn sample(mut fill: impl FnMut(&mut [u8])) -> Scalar {
    let mut bytes = Zeroizing::new([0; WIDTH]);
    loop {
        fill(bytes.as_mut());
        bytes[51] &= 7;
        let n = integer(&bytes);
        if n != U448::ZERO && n < *Order::MODULUS.as_ref() {
            return Scalar::new(&n);
        }
    }
}

pub fn random(rng: &mut impl CryptoRngCore) -> Scalar {
    sample(|bytes| rng.fill_bytes(bytes))
}

pub fn challenge(domain: &[u8], fields: &[&[u8]]) -> Scalar {
    let mut xof = super::stream(domain, fields);
    sample(|bytes| xof.read(bytes))
}

#[derive(Clone, Copy)]
pub struct Point {
    x: Field,
    y: Field,
    z: Field,
    t: Field,
}

pub const G: Point = Point::affine(
    Field::new(&U448::from_be_hex(
        "000000001a334905141443300218c0631c326e5fcd46369f44c03ec7f57ff35498a4ab4d6d6ba111301a73faa8537c64c4fd3812f3cbc595",
    )),
    Field::new(&U448::from_u64(34)),
);

/// Amount generator. Multiplying G by a public scalar would break binding.
pub static H: LazyLock<Point> = LazyLock::new(|| Point::derive(b"amount", &[]));

impl Point {
    /// Variable time. Use only with public verification equations.
    pub fn public_sum(terms: &[(Point, Scalar)]) -> Self {
        let digits: Vec<_> = terms.iter().map(|(_, factor)| pack(*factor)).collect();
        let mut sum = Self::IDENTITY;
        for i in (0..WIDTH).rev() {
            for shift in [4, 0] {
                for _ in 0..4 {
                    sum = sum.double();
                }
                let mut buckets = [Self::IDENTITY; 16];
                for ((point, _), bytes) in terms.iter().zip(&digits) {
                    let digit = (bytes[i] >> shift) & 15;
                    if digit != 0 {
                        buckets[digit as usize] += *point;
                    }
                }
                // Bucket k contributes k times as we walk toward bucket 1.
                let mut partial = Self::IDENTITY;
                for bucket in buckets[1..].iter().rev() {
                    partial += *bucket;
                    sum += partial;
                }
            }
        }
        sum
    }

    const fn affine(x: Field, y: Field) -> Self {
        Self {
            x,
            y,
            z: Field::ONE,
            t: Field::mul(&x, &y),
        }
    }

    pub const IDENTITY: Self = Self::affine(Field::ZERO, Field::ONE);

    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    fn double(self) -> Self {
        let a = self.x.square();
        let b = self.y.square();
        let c = self.z.square();
        let e = (self.x + self.y).square() - a - b;
        let g = a + b;
        let f = g - c - c;
        let h = a - b;
        Self {
            x: e * f,
            y: g * h,
            z: f * g,
            t: e * h,
        }
    }

    fn times(self, n: U448) -> Self {
        // Four-bit windows. Scan every table entry for every digit.
        let mut table = [Self::IDENTITY; 16];
        for i in 1..16 {
            table[i] = table[i - 1] + self;
        }
        let mut out = Self::IDENTITY;
        let bytes = Zeroizing::new(n.to_le_bytes());
        for byte in bytes[..WIDTH].iter().rev() {
            for digit in [byte >> 4, byte & 15] {
                for _ in 0..4 {
                    out = out.double();
                }
                let mut selected = Self::IDENTITY;
                for (i, entry) in table.iter().enumerate() {
                    selected.conditional_assign(entry, digit.ct_eq(&(i as u8)));
                }
                out += selected;
            }
        }
        out
    }

    pub fn compress(self) -> Compressed {
        let inv = self.z.invert().expect("nonzero projective denominator");
        let x = (self.x * inv).retrieve().to_le_bytes();
        let y = (self.y * inv).retrieve().to_le_bytes();
        let mut bytes = [0; WIDTH];
        bytes.copy_from_slice(&y[..WIDTH]);
        bytes[51] |= (x[0] & 1) << 7;
        bytes
    }

    // Public encodings only. The subgroup check is separate so hash-to-point
    // can clear the cofactor instead of discarding seven out of eight points.
    fn recover(mut bytes: Compressed) -> Option<Self> {
        let sign = bytes[51] >> 7;
        bytes[51] &= 127;
        let n = integer(&bytes);
        if n >= *Prime::MODULUS.as_ref() {
            return None;
        }
        let y = Field::new(&n);
        let square = (Field::ONE - y.square())
            * (Field::ONE - D * y.square()).invert().expect("nonsquare d");
        let mut x = square.pow(&SQRT_POWER);
        if x.square() != square || (x == Field::ZERO && sign != 0) {
            return None;
        }
        if x.retrieve().to_le_bytes()[0] & 1 != sign {
            x = -x;
        }
        Some(Self::affine(x, y))
    }

    pub fn decompress(bytes: Compressed) -> Result<Self> {
        let point = Self::recover(bytes).ok_or(Error("invalid point encoding"))?;
        require(
            !point.is_identity() && point.times(*Order::MODULUS.as_ref()).is_identity(),
            "point outside nonzero prime subgroup",
        )?;
        Ok(point)
    }

    /// Rejection sampling for public, domain-separated generators.
    pub fn derive(domain: &[u8], fields: &[&[u8]]) -> Point {
        let mut source = super::stream(domain, fields);
        loop {
            let mut bytes = [0; WIDTH];
            source.read(&mut bytes);
            bytes[51] &= 0xbf;
            if let Some(raw) = Self::recover(bytes) {
                let p = raw.double().double().double();
                if !p.is_identity() {
                    return p;
                }
            }
        }
    }
}

impl Encode for Point {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.compress());
    }
}

impl Decode for Point {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Self::decompress(input.array()?)
    }
}

impl ConditionallySelectable for Point {
    fn conditional_select(a: &Self, b: &Self, choice: Choice) -> Self {
        Self {
            x: Field::conditional_select(&a.x, &b.x, choice),
            y: Field::conditional_select(&a.y, &b.y, choice),
            z: Field::conditional_select(&a.z, &b.z, choice),
            t: Field::conditional_select(&a.t, &b.t, choice),
        }
    }
}

impl PartialEq for Point {
    fn eq(&self, rhs: &Self) -> bool {
        let same_x = (self.x * rhs.z).ct_eq(&(rhs.x * self.z));
        let same_y = (self.y * rhs.z).ct_eq(&(rhs.y * self.z));
        (same_x & same_y).into()
    }
}

impl Eq for Point {}

impl Add for Point {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        let a = self.x * rhs.x;
        let b = self.y * rhs.y;
        let c = D * self.t * rhs.t;
        let d = self.z * rhs.z;
        let e = (self.x + self.y) * (rhs.x + rhs.y) - a - b;
        let f = d - c;
        let g = d + c;
        let h = b - a;
        Self {
            x: e * f,
            y: g * h,
            z: f * g,
            t: e * h,
        }
    }
}

impl AddAssign for Point {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Neg for Point {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            x: -self.x,
            t: -self.t,
            ..self
        }
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        self + (-rhs)
    }
}

impl Mul<Scalar> for Point {
    type Output = Self;

    fn mul(self, rhs: Scalar) -> Self {
        self.times(rhs.retrieve())
    }
}

pub fn commitment(amount: u64, mask: Scalar) -> Point {
    G * mask + *H * scalar(amount)
}

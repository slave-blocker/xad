//! Aggregated Bulletproofs+ for 64-bit amounts. All points here are already
//! in the prime-order subgroup. No cofactor scaling is used on the wire.
use super::curve::{G, H, Point, Scalar, challenge, commitment, pack, random, scalar};
use crate::codec::{Decode, Encode, Reader};
use crate::{Result, require};
use crypto_bigint::Invert;
use rand_core::CryptoRngCore;
use std::sync::OnceLock;
use subtle::{Choice, ConditionallySelectable};
use zeroize::Zeroizing;

const BITS: usize = 64;
pub const MAX_OUTPUTS: usize = 16;
// Each ring spanning a reduction adds its quotient and two remainder bounds.
const MAX_VALUES: usize = MAX_OUTPUTS + 3 * crate::transaction::MAX_INPUTS;
const MAX_BASES: usize = BITS * MAX_VALUES.next_power_of_two();
const MAX_ROUNDS: usize = MAX_BASES.ilog2() as usize;
const ONE: Scalar = Scalar::ONE;
const ZERO: Scalar = Scalar::ZERO;

#[derive(Clone, Copy)]
struct Pair {
    g: Point,
    h: Point,
}

fn generators(n: usize) -> impl Iterator<Item = Pair> {
    static TABLE: [OnceLock<Pair>; MAX_BASES] = [const { OnceLock::new() }; MAX_BASES];
    (0..n).map(|i| {
        *TABLE[i].get_or_init(|| {
            let index = (i as u32).to_le_bytes();
            Pair {
                g: Point::derive(b"bp+/G", &[&index]),
                h: Point::derive(b"bp+/H", &[&index]),
            }
        })
    })
}

#[derive(Clone)]
pub struct RangeProof {
    a: Point,
    rounds: Vec<(Point, Point)>,
    a1: Point,
    b: Point,
    r: Scalar,
    s: Scalar,
    d: Scalar,
}

impl Encode for RangeProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.a.encode(out);
        (self.rounds.len() as u8).encode(out);
        for (l, r) in &self.rounds {
            l.encode(out);
            r.encode(out);
        }
        self.a1.encode(out);
        self.b.encode(out);
        self.r.encode(out);
        self.s.encode(out);
        self.d.encode(out);
    }
}

impl Decode for RangeProof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let a = Point::decode(input)?;
        let count = u8::decode(input)? as usize;
        require((6..=MAX_ROUNDS).contains(&count), "invalid proof depth")?;
        let mut rounds = Vec::with_capacity(count);
        for _ in 0..count {
            rounds.push((Point::decode(input)?, Point::decode(input)?));
        }
        Ok(Self {
            a,
            rounds,
            a1: Point::decode(input)?,
            b: Point::decode(input)?,
            r: Scalar::decode(input)?,
            s: Scalar::decode(input)?,
            d: Scalar::decode(input)?,
        })
    }
}

/// Public weights shared by prover and verifier.
struct Weights {
    y: Vec<Scalar>,
    z: Scalar,
    amounts: Vec<Scalar>,
    bits: Vec<Scalar>,
}

impl Weights {
    fn new(outputs: &[Point], a: Point) -> Self {
        let n = outputs.len().next_power_of_two() * BITS;
        let mut encoded = Vec::new();
        for output in outputs {
            output.encode(&mut encoded);
        }
        let base = challenge(b"bp+/y", &[&encoded, &a.compress()]);
        let z = challenge(b"bp+/z", &[&pack(base)]);
        let mut y = vec![ONE; n + 2];
        for i in 1..=n + 1 {
            y[i] = y[i - 1] * base;
        }

        // d[j*64 + i] = z^(2j + 2) * 2^i. Pad additional amounts with zero.
        let mut amounts = Vec::new();
        let mut bits = Vec::with_capacity(n);
        let mut power = ONE;
        for _ in 0..n / BITS {
            power *= z.square();
            amounts.push(power * y[n + 1]);
            let mut weight = power;
            for _ in 0..BITS {
                bits.push(weight);
                weight += weight;
            }
        }
        Self {
            y,
            z,
            amounts,
            bits,
        }
    }

    fn offset(&self, i: usize) -> Scalar {
        self.z + self.bits[i] * self.y[self.bits.len() - i]
    }

    fn delta(&self) -> Scalar {
        let n = self.bits.len();
        let sum_y = self.y[1..=n].iter().fold(ZERO, |a, b| a + b);
        let sum_bits = self.bits.iter().fold(ZERO, |a, b| a + b);
        (self.z - self.z.square()) * sum_y - self.z * self.y[n + 1] * sum_bits
    }
}

fn next_challenge(previous: Scalar, l: Point, r: Point) -> Scalar {
    challenge(
        b"bp+/fold",
        &[&pack(previous), &l.compress(), &r.compress()],
    )
}

fn final_challenge(previous: Scalar, a1: Point, b: Point) -> Scalar {
    challenge(
        b"bp+/final",
        &[&pack(previous), &a1.compress(), &b.compress()],
    )
}

fn inverse(nonzero: Scalar) -> Scalar {
    nonzero.invert().expect("nonzero transcript challenge")
}

fn bit_commitment(bases: &[Pair], bits: &[Scalar], alpha: Scalar) -> Point {
    let mut a = G * alpha;
    for (gen_pair, bit) in bases.iter().zip(bits) {
        let one = Choice::from(pack(*bit)[0]);
        a += Point::conditional_select(&-gen_pair.h, &gen_pair.g, one);
    }
    a
}

struct Witness {
    bases: Vec<Pair>,
    left: Zeroizing<Vec<Scalar>>,
    right: Zeroizing<Vec<Scalar>>,
    mask: Zeroizing<Scalar>,
}

impl Witness {
    fn cross_term(
        &self,
        a_half: usize,
        b_half: usize,
        scale: Scalar,
        blind: Scalar,
        y: &[Scalar],
    ) -> Point {
        let mut result = G * blind;
        let mut product = ZERO;
        for i in 0..self.bases.len() / 2 {
            let a = self.left[a_half + i];
            let b = self.right[b_half + i];
            result += self.bases[b_half + i].g * (a * scale);
            result += self.bases[a_half + i].h * b;
            product += a * b * y[i + 1];
        }
        let weight = if a_half == 0 { ONE } else { scale };
        result + *H * (product * weight)
    }

    fn fold(&mut self, x: Scalar, y_half: Scalar, blind_l: Scalar, blind_r: Scalar) {
        let half = self.bases.len() / 2;
        let inv = inverse(x);
        let g_weight = x * inverse(y_half);
        let a_weight = inv * y_half;
        for i in 0..half {
            let j = i + half;
            self.bases[i] = Pair {
                g: self.bases[i].g * inv + self.bases[j].g * g_weight,
                h: self.bases[i].h * x + self.bases[j].h * inv,
            };
            self.left[i] = self.left[i] * x + self.left[j] * a_weight;
            self.right[i] = self.right[i] * inv + self.right[j] * x;
        }
        self.bases.truncate(half);
        *self.mask += blind_l * x.square() + blind_r * inv.square();
    }

    fn finish(
        &self,
        a: Point,
        rounds: Vec<(Point, Point)>,
        y: Scalar,
        state: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> RangeProof {
        let (r, s, d, eta) = (random(rng), random(rng), random(rng), random(rng));
        let product = y * (r * self.right[0] + s * self.left[0]);
        let a1 = self.bases[0].g * r + self.bases[0].h * s + G * d + *H * product;
        let b = G * eta + *H * (y * r * s);
        let e = final_challenge(state, a1, b);
        RangeProof {
            a,
            rounds,
            a1,
            b,
            r: r + e * self.left[0],
            s: s + e * self.right[0],
            d: eta + e * d + e.square() * *self.mask,
        }
    }
}

impl RangeProof {
    pub fn prove(openings: &[(u64, Scalar)], rng: &mut impl CryptoRngCore) -> Result<Self> {
        require(
            (1..=MAX_VALUES).contains(&openings.len()),
            "invalid range value count",
        )?;
        let outputs: Vec<_> = openings.iter().map(|&(v, m)| commitment(v, m)).collect();
        require(
            !outputs.iter().any(|p| p.is_identity()),
            "identity commitment",
        )?;
        let n = openings.len().next_power_of_two() * BITS;
        let bases: Vec<_> = generators(n).collect();
        let mut bits = Zeroizing::new(vec![ZERO; n]);
        for (group, &(value, _)) in openings.iter().enumerate() {
            for i in 0..BITS {
                bits[BITS * group + i] = scalar((value >> i) & 1);
            }
        }

        let alpha = random(rng);
        let a = bit_commitment(&bases, &bits, alpha);
        let weights = Weights::new(&outputs, a);
        let mut mask = Zeroizing::new(alpha);
        for ((_, blind), factor) in openings.iter().zip(&weights.amounts) {
            *mask += *blind * factor;
        }
        let mut right = Zeroizing::new(vec![ZERO; n]);
        for i in 0..n {
            right[i] = bits[i] - ONE + weights.offset(i);
            bits[i] -= weights.z;
        }
        let mut witness = Witness {
            bases,
            left: bits,
            right,
            mask,
        };
        let mut rounds = Vec::new();
        let mut state = weights.z;
        while witness.bases.len() > 1 {
            let half = witness.bases.len() / 2;
            let y = weights.y[half];
            let (dl, dr) = (random(rng), random(rng));
            let l = witness.cross_term(0, half, inverse(y), dl, &weights.y);
            let r = witness.cross_term(half, 0, y, dr, &weights.y);
            state = next_challenge(state, l, r);
            witness.fold(state, y, dl, dr);
            rounds.push((l, r));
        }
        Ok(witness.finish(a, rounds, weights.y[1], state, rng))
    }

    pub fn verify(&self, outputs: &[Point]) -> Result<()> {
        require(
            (1..=MAX_VALUES).contains(&outputs.len()),
            "invalid range value count",
        )?;
        require(
            !outputs.iter().any(|p| p.is_identity()),
            "identity commitment",
        )?;
        let n = outputs.len().next_power_of_two() * BITS;
        require(
            self.rounds.len() == n.ilog2() as usize,
            "proof depth mismatch",
        )?;
        let weights = Weights::new(outputs, self.a);

        // Expand the two folded generators into coefficients of the original
        // basis. All these coefficients are public, including the responses.
        let mut state = weights.z;
        let mut factors = vec![(ONE, ONE)];
        let mut folded = Vec::new();
        for &(l, r) in &self.rounds {
            state = next_challenge(state, l, r);
            let inv = inverse(state);
            let half = n / (2 * factors.len());
            let g_weight = state * inverse(weights.y[half]);
            factors = factors
                .into_iter()
                .flat_map(|(g, h)| [(g * inv, h * state), (g * g_weight, h * inv)])
                .collect();
            folded.push((l, state.square()));
            folded.push((r, inv.square()));
        }

        let e = final_challenge(state, self.a1, self.b);
        let e2 = e.square();
        // e² P' + e A1 + B = e r G' + e s H' + d G + y r s H.
        let mut terms = vec![
            (self.a, e2),
            (self.a1, e),
            (self.b, ONE),
            (G, -self.d),
            (*H, e2 * weights.delta() - weights.y[1] * self.r * self.s),
        ];
        for (&point, amount) in outputs.iter().zip(&weights.amounts) {
            terms.push((point, e2 * amount));
        }
        for (point, factor) in folded {
            terms.push((point, e2 * factor));
        }
        for (i, (basis, (g, h))) in generators(n).zip(factors).enumerate() {
            terms.push((basis.g, -e2 * weights.z - e * self.r * g));
            terms.push((basis.h, e2 * weights.offset(i) - e * self.s * h));
        }
        require(
            Point::public_sum(&terms).is_identity(),
            "invalid Bulletproofs+ proof",
        )
    }
}

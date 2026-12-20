//! A fail-stop response uses two private openings. Only one response may
//! ever leave the wallet. A second valid opening for the same fixed map,
//! or a collision in the intent compression, is public evidence of failure.
use super::*;
use crate::crypto::stream;
use sha3::digest::XofReader;
use std::sync::LazyLock;
use zeroize::ZeroizeOnDrop;

static RESPONSE_BASE: LazyLock<G2> = LazyLock::new(|| fixed(b"fail-stop/response"));

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Response([Fr; 2]);

impl Response {
    pub fn point(&self) -> G2 {
        G2::generator() * self.0[0] + *RESPONSE_BASE * self.0[1]
    }
}

impl Encode for Response {
    fn encode(&self, out: &mut Vec<u8>) {
        write(&self.0, out);
    }
}

impl Decode for Response {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(read_array(input)?))
    }
}

#[derive(ZeroizeOnDrop)]
pub(super) struct Secrets([Fr; 4]);

impl Secrets {
    pub fn generate(rng: &mut impl CryptoRngCore) -> Self {
        Self(std::array::from_fn(|_| scalar(rng)))
    }

    pub fn public(&self) -> [G2; 2] {
        let [a, b, c, d] = self.0;
        [Response([a, b]).point(), Response([c, d]).point()]
    }

    pub fn respond(&self, challenge: Fr) -> Response {
        let [a, b, c, d] = self.0;
        Response([a + c * challenge, b + d * challenge])
    }

    pub fn compare(&self, intent: &[u8], observed: Response) -> Option<Certificate> {
        let expected = self.respond(challenge(intent));
        let certificate = Certificate(Evidence::Responses(expected, observed));
        certificate.verify().ok()?;
        Some(certificate)
    }
}

fn compress(block: &[u8; 64]) -> Fr {
    let mut bytes = [0; 64];
    stream(b"fail-stop/compress/v1", &[block]).read(&mut bytes);
    Fr::from_bytes_wide(&bytes)
}

// A final block commits to the byte length. An equal final state on two
// distinct byte strings then implies a distinct pair of compression inputs.
fn steps(intent: &[u8]) -> impl Iterator<Item = ([u8; 64], Fr)> + '_ {
    let mut length = [0; 32];
    length[..8].copy_from_slice(&(intent.len() as u64).to_le_bytes());
    intent
        .chunks(32)
        .map(|part| {
            let mut block = [0; 32];
            block[..part.len()].copy_from_slice(part);
            block
        })
        .chain(std::iter::once(length))
        .scan([0; 32], |state, block| {
            let mut input = [0; 64];
            input[..32].copy_from_slice(state);
            input[32..].copy_from_slice(&block);
            let value = compress(&input);
            *state = value.to_bytes();
            Some((input, value))
        })
}

pub(super) fn challenge(intent: &[u8]) -> Fr {
    steps(intent).last().expect("final length block").1
}

/// A self-contained, 129-byte certificate. It establishes a failure of a
/// fixed public relation. It does not identify a thief or prove intent.
#[derive(Clone, Copy)]
pub struct Certificate(Evidence);

#[derive(Clone, Copy)]
enum Evidence {
    Responses(Response, Response),
    Compression([u8; 64], [u8; 64]),
}

impl Certificate {
    pub fn verify(&self) -> Result<()> {
        let valid = match &self.0 {
            Evidence::Responses(a, b) => a != b && a.point() == b.point(),
            Evidence::Compression(a, b) => a != b && compress(a) == compress(b),
        };
        require(valid, "no fail-stop evidence")
    }

    pub(super) fn collision(first: &[u8], second: &[u8]) -> Option<Self> {
        if first == second {
            return None;
        }
        let left = steps(first).collect::<Vec<_>>();
        let right = steps(second).collect::<Vec<_>>();
        for ((a, x), (b, y)) in left.iter().rev().zip(right.iter().rev()) {
            if x != y {
                return None;
            }
            if a != b {
                return Some(Self(Evidence::Compression(*a, *b)));
            }
        }
        None
    }
}

impl Encode for Certificate {
    fn encode(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Evidence::Responses(a, b) => {
                0u8.encode(out);
                a.encode(out);
                b.encode(out);
            }
            Evidence::Compression(a, b) => {
                1u8.encode(out);
                a.encode(out);
                b.encode(out);
            }
        }
    }
}

impl Decode for Certificate {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(match u8::decode(input)? {
            0 => Evidence::Responses(Response::decode(input)?, Response::decode(input)?),
            1 => Evidence::Compression(input.array()?, input.array()?),
            _ => return Err(Error("unknown fail-stop certificate")),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn intent_vectors_include_length_and_final_partial_chunk() {
        // Independent SHAKE256 calculation, reducing little-endian 64-byte
        // digests modulo the BLS12-381 scalar order at every step.
        assert_eq!(
            challenge(&[]).to_bytes(),
            [
                175, 233, 47, 244, 198, 83, 159, 1, 227, 149, 213, 56, 45, 138, 42, 228, 124, 83,
                151, 139, 246, 82, 177, 228, 213, 221, 71, 234, 140, 230, 121, 56
            ]
        );
        let data = (0..65u8).collect::<Vec<_>>();
        assert_eq!(
            challenge(&data).to_bytes(),
            [
                153, 217, 51, 91, 135, 74, 90, 175, 28, 106, 4, 17, 191, 251, 25, 89, 208, 226,
                171, 109, 156, 172, 251, 215, 158, 249, 248, 37, 103, 213, 64, 83
            ]
        );
        assert_ne!(challenge(b"x"), challenge(b"x\0"));
        assert!(Certificate::collision(&data, &data).is_none());
        assert!(Certificate::collision(&data, &data[..64]).is_none());
    }

    #[test]
    fn two_point_response_is_affine_in_the_intent() {
        let keys = Secrets::generate(&mut rand_core::OsRng);
        let [a, b] = keys.public();
        for c in [Fr::zero(), Fr::one(), -Fr::one(), challenge(b"payment")] {
            let response = keys.respond(c);
            assert_eq!(response.point(), a + b * c);
            assert_eq!(
                Response::from_bytes(&response.bytes()).unwrap().point(),
                response.point()
            );
        }
    }

    #[test]
    fn toy_field_has_seven_equally_possible_second_responses() {
        // Enumerate a seven-element additive group. The public map is
        // deliberately defined here as (a,b) -> a+3b modulo 7.
        let pair = |u: u16, v: u16, c: u16, a: u16, b: u16| ((u + c * a) % 7, (v + c * b) % 7);
        let point = |(a, b): (u16, u16)| (a + 3 * b) % 7;
        for old in 0..7 {
            for new in 0..7 {
                if old == new {
                    continue;
                }
                let mut possible = BTreeMap::<_, BTreeSet<_>>::new();
                for n in 0u16..7u16.pow(4) {
                    let (u, v, a, b) = (n % 7, n / 7 % 7, n / 49 % 7, n / 343);
                    let known = (point((u, v)), point((a, b)), pair(u, v, old, a, b));
                    let next = pair(u, v, new, a, b);
                    assert_eq!(point(next), (known.0 + new * known.1) % 7);
                    assert!(possible.entry(known).or_default().insert(next));
                }
                assert_eq!(possible.len(), 343);
                assert!(possible.values().all(|pairs| pairs.len() == 7));
            }
        }
    }
}

//! Public checks for the range-proof parameters. Each second column
//! must be a scalar multiple of the corresponding, fixed first column.
//! The proof runs once when a validator imports the shared parameters.
use super::*;
use factors::{LARGE, SMALL};
use std::ops::{Add, Mul, Neg, Sub};

const VERSION: [u8; 4] = *b"XFP\x01";

pub(super) trait Element:
    Copy
    + Eq
    + std::iter::Sum
    + Sub<Output = Self>
    + Add<Output = Self>
    + Mul<Fr, Output = Self>
    + Neg<Output = Self>
    + Encode
    + Decode
{
    type Other: Element;
    fn base() -> Self;
    fn zero() -> Self;
    fn fixed(label: &[u8]) -> Self;
    fn pair(a: Self, b: Self::Other) -> (G1, G2);
}

impl Element for G1 {
    type Other = G2;
    fn base() -> Self {
        G1::generator()
    }
    fn zero() -> Self {
        G1::identity()
    }
    fn fixed(label: &[u8]) -> Self {
        algebra::fixed_left(label)
    }
    fn pair(a: G1, b: G2) -> (G1, G2) {
        (a, b)
    }
}

impl Element for G2 {
    type Other = G1;
    fn base() -> Self {
        G2::generator()
    }
    fn zero() -> Self {
        G2::identity()
    }
    fn fixed(label: &[u8]) -> Self {
        fixed(label)
    }
    fn pair(a: G2, b: G1) -> (G1, G2) {
        (b, a)
    }
}

pub(super) struct Columns<P>(pub [Vec<P>; 2]);

impl<P: Element> Columns<P> {
    pub fn row(&self, n: usize) -> [P; 2] {
        [self.0[0][n], self.0[1][n]]
    }
    pub fn lead(&self) -> [P; 2] {
        self.row(self.0[0].len() - 1)
    }

    // Suffixes preserve monicity and the two amount rows for every degree.
    pub fn suffix(&self, degree: usize) -> Self {
        Self(
            self.0
                .each_ref()
                .map(|column| column[column.len() - degree - 1..].to_vec()),
        )
    }
}

fn first<P: Element>(degree: usize) -> Vec<P> {
    let mut points = Vec::with_capacity(degree + 1);
    for i in 0..degree {
        let mut label = b"range/coefficient/".to_vec();
        (i as u32).encode(&mut label);
        points.push(P::fixed(&label));
    }
    points.push(P::base());
    points
}

// Write A for the fixed column, B for the supplied column, Q for the
// opposite generator and K for its fixed masking point. With secret d,
// send B=dA and the certificate (rQ, dQ+rK, rA). The verifier can cancel
// r exactly, without knowing d, r, or a logarithm of K.
struct CertificateFor<P: Element> {
    blind: P::Other,
    hidden_scale: P::Other,
    correction: Vec<P>,
}

impl<P: Element> CertificateFor<P> {
    fn generate(degree: usize, rng: &mut impl CryptoRngCore) -> (Columns<P>, Self) {
        let d = Zeroizing::new(nonzero(rng));
        let r = Zeroizing::new(nonzero(rng));
        let a = first::<P>(degree);
        let b = a.iter().map(|&p| p * *d).collect();
        let base = P::Other::base();
        let mask = P::Other::fixed(b"range/setup-proof");
        let proof = Self {
            blind: base * *r,
            hidden_scale: base * *d + mask * *r,
            correction: a.iter().map(|&p| p * *r).collect(),
        };
        (Columns([a, b]), proof)
    }

    fn verify(&self, columns: &Columns<P>) -> Result<()> {
        let base = P::Other::base();
        let mask = P::Other::fixed(b"range/setup-proof");
        require(
            columns.lead()[1] != P::zero() && self.blind != P::Other::zero(),
            "empty setup column",
        )?;
        for (i, &correction) in self.correction.iter().enumerate() {
            let [a, b] = columns.row(i);
            check(&[P::pair(a, self.blind), P::pair(correction, -base)])?;
            check(&[
                P::pair(a, self.hidden_scale),
                P::pair(b, -base),
                P::pair(correction, -mask),
            ])?;
        }
        Ok(())
    }

    fn encode(&self, columns: &Columns<P>, out: &mut Vec<u8>) {
        write(&columns.0[1], out);
        self.blind.encode(out);
        self.hidden_scale.encode(out);
        write(&self.correction, out);
    }

    fn read(input: &mut Reader<'_>, degree: usize) -> Result<(Columns<P>, Self)> {
        let column = |input: &mut Reader<'_>| {
            (0..=degree)
                .map(|_| P::decode(input))
                .collect::<Result<Vec<_>>>()
        };
        let columns = Columns([first::<P>(degree), column(input)?]);
        let proof = Self {
            blind: P::Other::decode(input)?,
            hidden_scale: P::Other::decode(input)?,
            correction: column(input)?,
        };
        proof.verify(&columns)?;
        Ok((columns, proof))
    }
}

pub(super) struct RangeSetup {
    pub left: Columns<G1>,
    pub right: Columns<G2>,
}

impl RangeSetup {
    pub fn value_matrix(&self) -> [[G2; 2]; 2] {
        [self.right.row(SMALL), self.right.row(SMALL - 1)]
    }

    pub fn amount(&self, value: u64, masks: &[Fr; 2]) -> Amount {
        let [top, next] = self.value_matrix();
        [
            linear::dot(&top, masks),
            linear::dot(&next, masks) + G2::generator() * Fr::from(value),
        ]
    }
}

/// Generate once, agree on the same bytes and pin them for the life of
/// the book. Decoding validates both columns before they can be used.
pub struct Parameters {
    pub(super) selection: Bases,
    pub(super) range: RangeSetup,
    left_proof: CertificateFor<G1>,
    right_proof: CertificateFor<G2>,
}

impl Parameters {
    pub fn generate(rng: &mut impl CryptoRngCore) -> Self {
        let (left, left_proof) = CertificateFor::generate(LARGE, rng);
        let (right, right_proof) = CertificateFor::generate(SMALL, rng);
        Self {
            selection: Bases::protocol(),
            range: RangeSetup { left, right },
            left_proof,
            right_proof,
        }
    }
}

impl Encode for Parameters {
    fn encode(&self, out: &mut Vec<u8>) {
        VERSION.encode(out);
        self.left_proof.encode(&self.range.left, out);
        self.right_proof.encode(&self.range.right, out);
    }
}

impl Decode for Parameters {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        require(input.array()? == VERSION, "unknown invoice parameters")?;
        let (left, left_proof) = CertificateFor::read(input, LARGE)?;
        let (right, right_proof) = CertificateFor::read(input, SMALL)?;
        Ok(Self {
            selection: Bases::protocol(),
            range: RangeSetup { left, right },
            left_proof,
            right_proof,
        })
    }
}

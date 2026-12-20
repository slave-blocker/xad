//! Experimental packed range proof. All equations below are polynomial
//! identities checked at degree + 1 distinct points, without batching.
//! See the protocol note for the projection argument and setup assumptions.
use super::*;
use factors::Domain;
use setup::{Columns, Element};

type Pair = [Fr; 2];
type Blinding = [[Pair; 2]; 2];

#[derive(Clone)]
struct Side<P> {
    masked: Vec<P>,
    proof: [Vec<P>; 2],
    constant: [P; 2],
}

fn mix<P: Element>(x: [P; 2], r: Pair) -> P {
    x[0] * r[0] + x[1] * r[1]
}

impl<P: Element> Side<P> {
    fn prove(
        columns: &Columns<P>,
        poly: &[Fr],
        masks: Pair,
        opposite: Pair,
        matrix: &Blinding,
    ) -> Self {
        let n = poly.len();
        let masked = poly
            .iter()
            .enumerate()
            .map(|(i, &v)| P::base() * v + mix(columns.row(i), masks))
            .collect();
        let mut proof = [vec![P::zero(); n + 1], vec![P::zero(); n + 1]];
        let mut constant = [P::zero(); 2];
        for j in 0..2 {
            let low = matrix[j].map(|f| f[0]);
            let high = matrix[j].map(|f| f[1]);
            for (i, &v) in poly.iter().enumerate() {
                let row = columns.row(i);
                proof[j][i] = proof[j][i] + P::base() * (opposite[j] * v) + mix(row, low);
                proof[j][i + 1] = proof[j][i + 1] + mix(row, high);
            }
            constant[j] = mix(columns.row(n - 1), low);
        }
        Self {
            masked,
            proof,
            constant,
        }
    }

    fn read(input: &mut Reader<'_>, degree: usize) -> Result<Self> {
        let mut poly = |count: usize| {
            (0..count)
                .map(|_| P::decode(input))
                .collect::<Result<Vec<_>>>()
        };
        Ok(Self {
            masked: poly(degree + 1)?,
            proof: [poly(degree + 2)?, poly(degree + 2)?],
            constant: read_array(input)?,
        })
    }

    fn encode(&self, out: &mut Vec<u8>) {
        write(&self.masked, out);
        write(&self.proof[0], out);
        write(&self.proof[1], out);
        write(&self.constant, out);
    }
}

#[derive(Clone)]
pub(super) struct PackedRange {
    domain: Domain,
    left: Side<G1>,
    right: Side<G2>,
}

impl PackedRange {
    pub fn prove(
        setup: &RangeSetup,
        domain: Domain,
        value: u64,
        masks: Pair,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        let r = Zeroizing::new([scalar(rng), scalar(rng)]);
        Self::with_masks(setup, domain, value, *r, masks, rng)
    }

    // The complement polynomial carries the same value in the smaller
    // source group. Its mask has the opposite sign after subtraction.
    pub(super) fn prove_left(
        setup: &RangeSetup,
        domain: Domain,
        value: u64,
        masks: Pair,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        let other = Zeroizing::new([scalar(rng), scalar(rng)]);
        Self::with_masks(setup, domain, value, masks.map(|m| -m), *other, rng)
    }

    pub(super) fn left_amount(&self, limit: u64) -> [G1; 2] {
        let (degree, _) = self.domain.degrees();
        [
            G1::generator() - self.left.masked[degree],
            G1::generator() * Fr::from(limit - self.domain.offset()) - self.left.masked[degree - 1],
        ]
    }

    fn with_masks(
        setup: &RangeSetup,
        domain: Domain,
        value: u64,
        r: Pair,
        masks: Pair,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        let (large, small) = domain.degrees();
        let (f, g) = domain.split(value);
        let t: Zeroizing<Blinding> = Zeroizing::new(std::array::from_fn(|_| {
            std::array::from_fn(|_| [scalar(rng), scalar(rng)])
        }));
        // Transpose of r s^T - T(X). Its degree-one term negates T's.
        let w = Zeroizing::new(std::array::from_fn(|j| {
            std::array::from_fn(|i| [r[i] * masks[j] - t[i][j][0], -t[i][j][1]])
        }));
        Self {
            domain,
            left: Side::prove(&setup.left.suffix(large), &f, r, masks, &w),
            right: Side::prove(&setup.right.suffix(small), &g, masks, r, &t),
        }
    }

    // The top two coefficients double as the authoritative amount.
    pub fn amount(&self) -> [G2; 2] {
        let (_, small) = self.domain.degrees();
        [
            self.right.masked[small] - G2::generator(),
            self.right.masked[small - 1] + G2::generator() * Fr::from(self.domain.offset()),
        ]
    }
}

impl Encode for PackedRange {
    fn encode(&self, out: &mut Vec<u8>) {
        self.left.encode(out);
        self.right.encode(out);
    }
}

impl PackedRange {
    pub fn read(input: &mut Reader<'_>, domain: Domain) -> Result<Self> {
        let (large, small) = domain.degrees();
        Ok(Self {
            domain,
            left: Side::read(input, large)?,
            right: Side::read(input, small)?,
        })
    }
}

// Evaluate in the group at consecutive public integers. For a polynomial
// f, the kth forward difference of X*f at zero equals k*(d[k]+d[k-1]).
// Once the table is built, advancing one step uses additions only.
fn small_multiple<P: Element>(mut p: P, mut n: usize) -> P {
    let mut total = P::zero();
    while n > 0 {
        if n & 1 == 1 {
            total = total + p;
        }
        p = p + p;
        n >>= 1;
    }
    total
}

struct Grid<P>(Vec<P>);

impl<P: Element> Grid<P> {
    fn new(coefficients: &[P]) -> Self {
        let mut d = vec![P::zero(); coefficients.len()];
        for (i, &v) in coefficients.iter().rev().enumerate() {
            for j in (1..=i).rev() {
                d[j] = small_multiple(d[j] + d[j - 1], j);
            }
            d[0] = v;
        }
        Self(d)
    }

    fn step(&mut self) -> P {
        let value = self.0[0];
        for i in 1..self.0.len() {
            self.0[i - 1] = self.0[i - 1] + self.0[i];
        }
        value
    }
}

struct Evaluation<P> {
    masked: P,
    columns: [P; 2],
    proof: [P; 2],
    affine: [P; 2],
}

fn evaluations<P: Element>(setup: &Columns<P>, side: &Side<P>) -> impl FnMut() -> Evaluation<P> {
    let mut masked = Grid::new(&side.masked);
    let mut columns = setup.0.each_ref().map(|x| Grid::new(x));
    let mut proof = side.proof.each_ref().map(|x| Grid::new(x));
    // The top proof coefficient also encodes the linear coefficient.
    let mut affine: [Grid<P>; 2] =
        std::array::from_fn(|j| Grid::new(&[side.constant[j], side.proof[j][side.masked.len()]]));
    move || Evaluation {
        masked: masked.step(),
        columns: columns.each_mut().map(Grid::step),
        proof: proof.each_mut().map(Grid::step),
        affine: affine.each_mut().map(Grid::step),
    }
}

// Check x*y = expected + a^T*h + k^T*b in the pairing target.
fn identity(
    x: G1,
    y: G2,
    expected: Fr,
    a: [G1; 2],
    h: [G2; 2],
    k: [G1; 2],
    b: [G2; 2],
) -> Result<()> {
    check(&[
        (x, y),
        (-(G1::generator() * expected), G2::generator()),
        (-a[0], h[0]),
        (-a[1], h[1]),
        (-k[0], b[0]),
        (-k[1], b[1]),
    ])
}

impl PackedRange {
    pub fn verify(&self, setup: &RangeSetup, domain: Domain) -> Result<()> {
        require(self.domain == domain, "wrong interval for invoice")?;
        let (large, small) = domain.degrees();
        let alpha = setup.left.lead();
        let beta = setup.right.lead();
        let r = self.left.masked[large] - G1::generator();
        let s = self.right.masked[small] - G2::generator();
        let a = setup.left.suffix(large);
        let b = setup.right.suffix(small);
        let mut left = evaluations(&a, &self.left);
        let mut right = evaluations(&b, &self.right);
        for t in 0..large + small + 2 {
            let x = left();
            let y = right();
            identity(
                x.masked,
                y.masked,
                domain.target(t as u64),
                x.columns,
                y.proof,
                x.proof,
                y.columns,
            )?;
            if t < small + 2 {
                identity(r, y.masked, Fr::zero(), alpha, y.proof, x.affine, y.columns)?;
            }
            if t < large + 2 {
                identity(x.masked, s, Fr::zero(), x.columns, y.affine, x.proof, beta)?;
            }
            if t < 2 {
                identity(r, s, Fr::zero(), alpha, y.affine, x.affine, beta)?;
            }
        }
        Ok(())
    }
}

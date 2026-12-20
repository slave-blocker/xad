//! A proof of M w = x in either pairing group. The target x can also be the member
//! selected by the ring proof. Projecting away the first basis column
//! recovers the claimed equality, even for an unbounded prover.
use super::*;
use setup::Element;

pub(super) type Matrix<const ROWS: usize, const COLS: usize, T = G2> = [[T; COLS]; ROWS];

#[derive(Clone)]
pub(super) struct Linear<const ROWS: usize, const COLS: usize, P: Element> {
    witness: [[P; 2]; COLS],
    correction: [P::Other; ROWS],
}

pub(super) fn dot<const N: usize, T: Element>(row: &[T; N], factors: &[Fr; N]) -> T {
    row.iter().zip(factors).map(|(p, s)| *p * *s).sum()
}

impl<const R: usize, const C: usize, P: Element> Linear<R, C, P> {
    pub fn prove(
        bases: &Bases<P>,
        matrix: &Matrix<R, C, P::Other>,
        witness: &[Fr; C],
        target_masks: &[P::Other; R],
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        let masks = Zeroizing::new(std::array::from_fn(|_| scalar(rng)));
        Self {
            witness: std::array::from_fn(|i| bases.hide(witness[i], masks[i])),
            correction: std::array::from_fn(|i| dot(&matrix[i], &masks) - target_masks[i]),
        }
    }

    pub fn verify(
        &self,
        bases: &Bases<P>,
        matrix: &Matrix<R, C, P::Other>,
        targets: &[([P; 2], [P::Other; R])],
    ) -> Result<()> {
        for (i, row) in matrix.iter().enumerate() {
            for j in 0..2 {
                let mut terms = Vec::with_capacity(C + 1 + targets.len());
                for (column, factor) in self.witness.iter().zip(row) {
                    terms.push(P::pair(column[j], *factor));
                }
                terms.push(P::pair(-bases.blind[j], self.correction[i]));
                for (weight, target) in targets {
                    terms.push(P::pair(-weight[j], target[i]));
                }
                check(&terms)?;
            }
        }
        Ok(())
    }
}

impl<const R: usize, const C: usize, P: Element> Encode for Linear<R, C, P> {
    fn encode(&self, out: &mut Vec<u8>) {
        for x in &self.witness {
            write(x, out);
        }
        write(&self.correction, out);
    }
}

impl<const R: usize, const C: usize, P: Element> Decode for Linear<R, C, P> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let mut witness = [[P::zero(); 2]; C];
        for item in &mut witness {
            *item = read_array(input)?;
        }
        Ok(Self {
            witness,
            correction: read_array(input)?,
        })
    }
}

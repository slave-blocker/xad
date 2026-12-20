//! A proof of M w = x in G2. The target x can also be the member
//! selected by the ring proof. Projecting away the first G1 basis column
//! recovers the claimed equality, even for an unbounded prover.
use super::*;

pub(super) type Matrix<const ROWS: usize, const COLS: usize> = [[G2; COLS]; ROWS];

#[derive(Clone)]
pub(super) struct Linear<const ROWS: usize, const COLS: usize> {
    witness: [[G1; 2]; COLS],
    correction: [G2; ROWS],
}

pub(super) fn dot<const N: usize>(row: &[G2; N], factors: &[Fr; N]) -> G2 {
    row.iter().zip(factors).map(|(p, s)| p * s).sum()
}

impl<const R: usize, const C: usize> Linear<R, C> {
    pub fn prove(
        bases: &Bases,
        matrix: &Matrix<R, C>,
        witness: &[Fr; C],
        target_masks: &[G2; R],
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
        bases: &Bases,
        matrix: &Matrix<R, C>,
        targets: &[([G1; 2], [G2; R])],
    ) -> Result<()> {
        for (i, row) in matrix.iter().enumerate() {
            for j in 0..2 {
                let mut terms = Vec::with_capacity(C + 1 + targets.len());
                for (column, factor) in self.witness.iter().zip(row) {
                    terms.push((column[j], *factor));
                }
                terms.push((-bases.blind[j], self.correction[i]));
                for (weight, target) in targets {
                    terms.push((-weight[j], target[i]));
                }
                check(&terms)?;
            }
        }
        Ok(())
    }
}

impl<const R: usize, const C: usize> Encode for Linear<R, C> {
    fn encode(&self, out: &mut Vec<u8>) {
        for x in &self.witness {
            write(x, out);
        }
        write(&self.correction, out);
    }
}

impl<const R: usize, const C: usize> Decode for Linear<R, C> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let mut witness = [[G1::identity(); 2]; C];
        for item in &mut witness {
            *item = read_array(input)?;
        }
        Ok(Self {
            witness,
            correction: read_array(input)?,
        })
    }
}

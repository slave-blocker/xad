//! Commit to sixteen weights with sum one and one index t. For every i
//! check weight[i] * (t - i) = 0. Over a field exactly one weight must
//! equal one. The same weights select all the funding and response rows.
use super::*;
use linear::{Linear, Matrix};
use setup::Element;

#[derive(Clone, Copy)]
struct Product<P: Element> {
    left: [P; 2],
    right: [P::Other; 2],
}

#[derive(Clone)]
pub(super) struct Selection<const ROWS: usize, const COLS: usize, P: Element = G1> {
    index: [P::Other; 2],
    weights: [[P; 2]; RING_SIZE - 1],
    products: [Product<P>; RING_SIZE],
    link: Linear<ROWS, COLS, P>,
}

fn difference<P: Element>(bases: &Bases<P>, index: &[P::Other; 2], slot: usize) -> [P::Other; 2] {
    std::array::from_fn(|i| index[i] - bases.other_value[i] * Fr::from(slot as u64))
}

impl<P: Element> Product<P> {
    fn prove(
        bases: &Bases<P>,
        delta: [P::Other; 2],
        weight: Fr,
        mask: Fr,
        index_mask: Fr,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        let share = scalar(rng);
        Self {
            left: bases.hide(weight * index_mask, share),
            right: std::array::from_fn(|j| delta[j] * mask - bases.other_blind[j] * share),
        }
    }

    fn verify(&self, bases: &Bases<P>, weight: [P; 2], delta: [P::Other; 2]) -> Result<()> {
        for (i, &x) in weight.iter().enumerate() {
            for (j, &y) in delta.iter().enumerate() {
                check(&[
                    P::pair(x, y),
                    P::pair(-bases.blind[i], self.right[j]),
                    P::pair(-self.left[i], bases.other_blind[j]),
                ])?;
            }
        }
        Ok(())
    }
}

impl<const R: usize, const C: usize, P: Element> Selection<R, C, P> {
    pub fn prove(
        bases: &Bases<P>,
        matrix: &Matrix<R, C, P::Other>,
        rows: &[[P::Other; R]; RING_SIZE],
        slot: usize,
        witness: &[Fr; C],
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(slot < RING_SIZE, "missing source in invoice ring")?;
        for (equation, target) in matrix.iter().zip(&rows[slot]) {
            require(
                linear::dot(equation, witness) == *target,
                "incorrect invoice witness",
            )?;
        }
        let index_mask = scalar(rng);
        let index = std::array::from_fn(|i| {
            bases.other_blind[i] * index_mask + bases.other_value[i] * Fr::from(slot as u64)
        });
        let mut masks = Zeroizing::new([Fr::zero(); RING_SIZE]);
        for mask in &mut masks[..RING_SIZE - 1] {
            *mask = scalar(rng);
        }
        masks[RING_SIZE - 1] = -masks.iter().copied().sum::<Fr>();
        let weight = |i| Fr::from(u64::from(slot == i));
        let weights = std::array::from_fn(|i| bases.hide(weight(i), masks[i]));
        let products = std::array::from_fn(|i| {
            Product::prove(
                bases,
                difference(bases, &index, i),
                weight(i),
                masks[i],
                index_mask,
                rng,
            )
        });
        let target_masks = std::array::from_fn(|i| {
            rows.iter()
                .zip(masks.iter())
                .map(|(row, mask)| row[i] * *mask)
                .sum()
        });
        let link = Linear::prove(bases, matrix, witness, &target_masks, rng);
        Ok(Self {
            index,
            weights,
            products,
            link,
        })
    }

    pub fn verify(
        &self,
        bases: &Bases<P>,
        matrix: &Matrix<R, C, P::Other>,
        rows: &[[P::Other; R]; RING_SIZE],
    ) -> Result<()> {
        // Deriving the final weight enforces the sum without an extra proof.
        let last =
            std::array::from_fn(|j| bases.value[j] - self.weights.iter().map(|w| w[j]).sum::<P>());
        let mut targets = Vec::with_capacity(RING_SIZE);
        for (i, row) in rows.iter().enumerate() {
            let weight = self.weights.get(i).copied().unwrap_or(last);
            self.products[i].verify(bases, weight, difference(bases, &self.index, i))?;
            targets.push((weight, *row));
        }
        self.link.verify(bases, matrix, &targets)
    }
}

impl<P: Element> Encode for Product<P> {
    fn encode(&self, out: &mut Vec<u8>) {
        write(&self.left, out);
        write(&self.right, out);
    }
}

impl<P: Element> Decode for Product<P> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            left: read_array(input)?,
            right: read_array(input)?,
        })
    }
}

impl<const R: usize, const C: usize, P: Element> Encode for Selection<R, C, P> {
    fn encode(&self, out: &mut Vec<u8>) {
        write(&self.index, out);
        for weight in &self.weights {
            write(weight, out);
        }
        write(&self.products, out);
        self.link.encode(out);
    }
}

impl<const R: usize, const C: usize, P: Element> Decode for Selection<R, C, P> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let index = read_array(input)?;
        let mut weights = [[P::zero(); 2]; RING_SIZE - 1];
        for weight in &mut weights {
            *weight = read_array(input)?;
        }
        Ok(Self {
            index,
            weights,
            products: read_array(input)?,
            link: Linear::decode(input)?,
        })
    }
}

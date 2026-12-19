//! Commit to the debit at every candidate height. Only the real member's
//! column carries value. Fold the differences into the CLSAG balance row
//! after all commitments and the parent ring are fixed.
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::clsag::Ring;
use crate::crypto::curve::{Point, Scalar, challenge, commitment, random};
use crate::crypto::hash;
use crate::protocol::{OutputId, References};
use crate::{Error, Hash, RING_SIZE, Result};
use rand_core::CryptoRngCore;
use zeroize::Zeroizing;

type Witness = (u64, Scalar);

/// Only the two mask sums and the previous-period value are needed to
/// prove the transaction. No per-height secrets leave the wallet.
#[derive(zeroize::ZeroizeOnDrop)]
pub(crate) struct DebitWitness {
    pub boundary: u64,
    pub moved: u64,
    pub previous_mask: Scalar,
    pub total_mask: Scalar,
}

impl DebitWitness {
    pub fn new(height: u64) -> Self {
        Self {
            boundary: crate::protocol::previous_period(height),
            moved: 0,
            previous_mask: Scalar::ZERO,
            total_mask: Scalar::ZERO,
        }
    }

    fn record(&mut self, height: u64, units: u64, mask: Scalar) -> Result<()> {
        self.total_mask += mask;
        if height <= self.boundary {
            self.previous_mask += mask;
            self.moved = self
                .moved
                .checked_add(units)
                .ok_or(Error("migration overflow"))?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Columns {
    cells: Vec<Point>,
}

impl Encode for Columns {
    fn encode(&self, out: &mut Vec<u8>) {
        for point in &self.cells {
            point.encode(out);
        }
    }
}

impl Decode for Columns {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let cells = (0..RING_SIZE)
            .map(|_| Point::decode(input))
            .collect::<Result<_>>()?;
        Ok(Self { cells })
    }
}

impl Columns {
    pub fn create(
        ids: &References,
        real: OutputId,
        pseudo: Witness,
        debits: &mut DebitWitness,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Self, Zeroizing<Vec<Scalar>>)> {
        let mut cells = Vec::with_capacity(RING_SIZE);
        let mut differences = Zeroizing::new(Vec::with_capacity(RING_SIZE));
        for &id in ids {
            let (units, original) = if id == real {
                pseudo
            } else {
                (0, Scalar::ZERO)
            };
            let mask = random(rng);
            cells.push(commitment(units, mask));
            differences.push(mask - original);
            debits.record(id.height, units, mask)?;
        }
        Ok((Self { cells }, differences))
    }

    pub fn cells(&self) -> impl Iterator<Item = Point> + '_ {
        self.cells.iter().copied()
    }

    // For candidate i add sum(w[j] D[j]) - w[i] P to the balance row.
    // A real signer knows its discrete log in base G. Neither an allocation to
    // a decoy nor a change to the input amount has a known mask difference.
    pub fn bind(
        &self,
        ring: &mut Ring,
        pseudo: Point,
        message: Hash,
        image: Point,
    ) -> Result<(Vec<Scalar>, Hash)> {
        let mut statement = Vec::new();
        for member in ring.iter() {
            member.destination.encode(&mut statement);
            member.commitment.encode(&mut statement);
        }
        let digest = hash(b"pool/rows", &[&message, &image.compress(), &statement]);
        let weights: Vec<_> = (0..self.cells.len())
            .map(|i| challenge(b"pool/column", &[&digest, &(i as u32).to_le_bytes()]))
            .collect();
        let terms: Vec<_> = self
            .cells
            .iter()
            .copied()
            .zip(weights.iter().copied())
            .collect();
        let aggregate = Point::public_sum(&terms);
        for (member, &weight) in ring.iter_mut().zip(&weights) {
            member.commitment += aggregate - pseudo * weight;
        }
        Ok((weights, digest))
    }
}

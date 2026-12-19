//! Bind the original and rounded amounts to one hidden CLSAG member.
//! A current output keeps its full value even when the ring has old decoys.
use super::clsag::Ring;
use super::curve::{H, Point, Scalar, challenge, commitment, random, scalar};
use crate::amount::{DecimalScale, Ratio};
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{OutputId, References};
use crate::{Hash, Result, require};
use rand_core::CryptoRngCore;

type Witness = (u64, Scalar);

#[derive(Clone, Copy)]
pub(crate) struct Conversion {
    pub original: Point,
    pub rounded: Point,
}

impl Encode for Conversion {
    fn encode(&self, out: &mut Vec<u8>) {
        self.original.encode(out);
        self.rounded.encode(out);
    }
}

impl Decode for Conversion {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            original: Point::decode(input)?,
            rounded: Point::decode(input)?,
        })
    }
}

impl Conversion {
    pub fn required(oldest: OutputId, active: DecimalScale) -> Result<bool> {
        let base = DecimalScale::at_height(oldest.height);
        require(
            base.epoch() <= active.epoch() && active.epoch() - base.epoch() <= 1,
            "ring outside cutoff window",
        )?;
        Ok(active.shortfall() != 0 && base.epoch() < active.epoch())
    }

    pub fn prepare(
        amount: u64,
        old: bool,
        ratio: Ratio,
        witnesses: &mut Vec<Witness>,
        rng: &mut impl CryptoRngCore,
    ) -> (Self, Scalar, Scalar) {
        let mask = random(rng);
        let (rounded, remainder) = ratio.divide(amount);
        let rounded_mask = random(rng);
        let blind = mask * scalar(ratio.kept) - rounded_mask * scalar(ratio.before);
        witnesses.extend([
            (rounded, rounded_mask),
            (remainder, blind),
            (ratio.before - 1 - remainder, -blind),
        ]);
        let conversion = Self {
            original: commitment(amount, mask),
            rounded: commitment(rounded, rounded_mask),
        };
        (conversion, mask, if old { rounded_mask } else { mask })
    }

    /// For input V and adjusted amount Q, prove 0 <= K V - B Q < B.
    /// K is the retained limit and B is supply immediately after expiry.
    /// Bounding Q too keeps the quotient an integer even across many inputs.
    pub fn append_ranges(self, ratio: Ratio, ranges: &mut Vec<Point>) {
        let remainder = self.original * scalar(ratio.kept) - self.rounded * scalar(ratio.before);
        ranges.extend([
            self.rounded,
            remainder,
            *H * scalar(ratio.before - 1) - remainder,
        ]);
    }

    /// The CLSAG difference already binds the selected output to original.
    /// Independently weight the equality between the spend and the amount
    /// appropriate for that same position. Both choices have fresh masks.
    pub fn bind(
        self,
        ring: &mut Ring,
        ids: &References,
        active: DecimalScale,
        pseudo: Point,
        digest: Hash,
    ) -> Scalar {
        let weight = challenge(b"pool/rounding", &[&digest]);
        let old = (self.rounded - pseudo) * weight;
        let current = (self.original - pseudo) * weight;
        for (member, id) in ring.iter_mut().zip(ids) {
            member.commitment += if DecimalScale::at_height(id.height).epoch() < active.epoch() {
                old
            } else {
                current
            };
        }
        weight
    }
}

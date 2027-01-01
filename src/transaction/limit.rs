//! Decide the limit before signing. The serial proof uses it directly.
//! The master also carries a Curve41417 proof bound to the finished ID.
use super::*;
use crate::{
    amount::CAPACITY,
    crypto::curve::{G, challenge},
};

/// The same candidate bounds the validator computes from the parent.
pub(super) fn ring_ceiling(view: &impl View, ring: &[OutputId], fee: u64) -> Result<u64> {
    crate::pool::Ceilings::default().include(ring, fee, None, view.next_scale(), |id| {
        view.renewal_source(id)
    })
}

// Renewals have no invoice attachment. Use eight bytes of their existing
// nonce for the signed gross ceiling. Zero means no tighter limit.
pub(super) fn signed_limit(policy: RingPolicy, nonce: &Hash) -> Option<u64> {
    if policy == RingPolicy::Payment {
        return None;
    }
    let upper = u64::from_le_bytes(nonce[..8].try_into().unwrap());
    (upper != 0).then_some(upper)
}

/// The master contains the proof, never the gross value or its mask.
#[derive(Clone)]
pub(crate) struct LimitProof {
    pub upper: u64,
    proof: RangeProof,
}

fn shift(tx_id: Hash, upper: u64, index: u8) -> Scalar {
    challenge(
        b"master/v17/renewal-limit",
        &[&tx_id, &upper.bytes(), &[index]],
    )
}

impl LimitProof {
    // Two 64-bit ranges need seven folding rounds.
    const BYTES: usize = 8 + 1 + (6 + 2 * 7) * WIDTH;

    pub(super) fn prove(
        tx: &Transaction,
        upper: u64,
        gross: u64,
        mask: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(
            tx.is_renewal() && tx.fee() < gross && gross <= upper && upper <= CAPACITY,
            "solo outside offered limit",
        )?;
        let id = tx.id();
        let openings = Zeroizing::new([
            (gross - tx.fee() - 1, mask + shift(id, upper, 0)),
            (upper - gross, shift(id, upper, 1) - mask),
        ]);
        Ok(Self {
            upper,
            proof: RangeProof::prove(&openings[..], rng)?,
        })
    }

    pub(crate) fn verify(&self, tx_id: Hash, fee: u64, gross: Point) -> Result<()> {
        require(
            fee < self.upper && self.upper <= CAPACITY,
            "invalid solo limit",
        )?;
        let offset = |i| G * shift(tx_id, self.upper, i);
        self.proof.verify(&[
            gross - crate::pool::public(fee + 1) + offset(0),
            crate::pool::public(self.upper) - gross + offset(1),
        ])
    }
}

impl Encode for LimitProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.upper.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for LimitProof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let start = input.remaining();
        let upper = u64::decode(input)?;
        require(
            (RENEWAL_FEE + 1..=CAPACITY).contains(&upper),
            "invalid renewal limit",
        )?;
        let proof = RangeProof::decode(input)?;
        require(
            start - input.remaining() == Self::BYTES,
            "wrong renewal proof size",
        )?;
        Ok(Self { upper, proof })
    }
}

impl Transaction {
    // A standalone slave carries the signed statement. A submission or
    // joined block must also supply exactly the corresponding master slot.
    pub(crate) fn checked_limit(&self) -> Result<Option<u64>> {
        let signed = signed_limit(self.policy, &self.core.proof.nonce);
        require(
            signed == self.limit.as_ref().map(|proof| proof.upper),
            "renewal limit differs from signed payment",
        )?;
        Ok(signed)
    }

    pub(crate) fn verify_limit(&self) -> Result<()> {
        if let Some(proof) = &self.limit {
            require(self.is_renewal(), "limit on ordinary payment")?;
            proof.verify(self.id(), self.fee(), self.core.inputs[0].pseudo)?;
        }
        Ok(())
    }

    pub(crate) fn limit_bytes(&self) -> usize {
        usize::from(self.limit.is_some()) * LimitProof::BYTES
    }

    /// The optional proof is part of relay and master weight only.
    pub fn submission_bytes(&self) -> Vec<u8> {
        let mut bytes = self.bytes();
        if let Some(proof) = &self.limit {
            proof.encode(&mut bytes);
        }
        bytes
    }

    pub fn from_submission(bytes: &[u8]) -> Result<Self> {
        let mut input = Reader::new(bytes);
        let mut tx = Self::decode(&mut input)?;
        if input.remaining() > 0 {
            tx.read_limit(&mut input)?;
        }
        tx.checked_limit()?;
        require(input.remaining() == 0, "trailing submission bytes")?;
        Ok(tx)
    }

    pub(crate) fn read_limit(&mut self, input: &mut Reader<'_>) -> Result<()> {
        require(self.is_renewal(), "limit on ordinary payment")?;
        self.limit = Some(LimitProof::decode(input)?.into());
        Ok(())
    }
}

//! Wallet-only witnesses. The miner learns the net transfer between
//! expiry periods and never obtains an opening for each source height.
use super::*;
use crate::protocol::previous_period;

#[derive(Clone)]
pub(super) struct Projection {
    boundary: u64,
    moved: u64,
    balance: Proof,
    prior: Option<Proof>,
}

impl Encode for Projection {
    fn encode(&self, out: &mut Vec<u8>) {
        self.boundary.encode(out);
        self.moved.encode(out);
        self.balance.encode(out);
        u8::from(self.prior.is_some()).encode(out);
        if let Some(proof) = self.prior {
            proof.encode(out);
        }
    }
}

impl Decode for Projection {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            boundary: u64::decode(input)?,
            moved: u64::decode(input)?,
            balance: Proof::decode(input)?,
            prior: match u8::decode(input)? {
                0 => None,
                1 => Some(Proof::decode(input)?),
                _ => return Err(Error("invalid expiry proof tag")),
            },
        })
    }
}

impl Core {
    fn projection_message(&self, boundary: u64, moved: u64, role: u8) -> Hash {
        let mut bytes = Vec::new();
        self.encode(&mut bytes);
        boundary.encode(&mut bytes);
        moved.encode(&mut bytes);
        role.encode(&mut bytes);
        hash(b"expiry/statement/v1", &[&bytes])
    }

    pub(super) fn prove_projection(
        &self,
        debits: &DebitWitness,
        pseudo_masks: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Projection {
        let boundary = debits.boundary;
        let moved = debits.moved;
        let message = |role| self.projection_message(boundary, moved, role);
        let balance = Proof::prove_debit(&message(0), debits.total_mask - pseudo_masks, rng);
        let prior = self
            .inputs
            .iter()
            .flat_map(|i| i.ids)
            .any(|id| id.height <= boundary)
            .then(|| Proof::prove_debit(&message(1), debits.previous_mask, rng));
        Projection {
            boundary,
            moved,
            balance,
            prior,
        }
    }
}

impl Transaction {
    /// Public input subtotal from the preceding expiry period, in atoms.
    pub fn migration(&self) -> u64 {
        self.projection.moved
    }

    pub(crate) fn expiry_boundary(&self) -> u64 {
        self.projection.boundary
    }

    pub(super) fn verify_projection(&self, height: u64) -> Result<()> {
        let p = &self.projection;
        require(p.boundary == previous_period(height), "stale expiry period")?;
        let message = |role| self.core.projection_message(p.boundary, p.moved, role);
        let mut difference = Point::IDENTITY;
        let mut old = Point::IDENTITY;
        let mut has_old = false;
        for input in &self.core.inputs {
            for (id, point) in input.ids.iter().zip(input.columns.cells()) {
                difference += point;
                if id.height <= p.boundary {
                    has_old = true;
                    old += point;
                }
            }
            difference = difference - input.pseudo;
        }
        p.balance.verify_debit(&message(0), difference)?;
        if !has_old {
            return require(p.prior.is_none() && p.moved == 0, "unexpected migration");
        }
        let proof = p.prior.ok_or(Error("missing migration proof"))?;
        proof.verify_debit(&message(1), old - *H * scalar(p.moved))
    }
}

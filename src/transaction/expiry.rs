//! A certified batch discloses a total. A solo renewal discloses the
//! converted value of one receipt. Earlier batch tags stay retired.
use super::*;
use bls12_381::Scalar as Fr;

#[derive(Clone)]
pub(super) struct Solo {
    moved: u64,
    proof: Proof,
    audit: Fr,
}

impl Solo {
    pub(super) fn verify(&self, core: &Core) -> Result<()> {
        core.verify_debit(self.moved, self.proof)?;
        compact::check_aggregate(&core.outputs, core.fee, self.moved, self.audit)
    }
}

#[derive(Clone)]
pub(super) enum Projection {
    Current,
    Registration(Vec<FerryReservation>),
    Member(Hash),
    Batch(Box<renewal::Seal>),
    Solo(Box<Solo>),
}

impl Projection {
    pub(super) fn solo(
        core: &Core,
        moved: u64,
        mask: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Self {
        Self::Solo(Box::new(Solo {
            moved,
            proof: Proof::prove_debit(&core.projection_message(moved), mask, rng),
            audit: compact::audit_mask(mask),
        }))
    }

    pub(super) fn check_fee(&self, fee: u64) -> Result<()> {
        match self {
            Self::Current => check_payment_fee(fee, 1),
            Self::Registration(seats) => check_payment_fee(fee, seats.len()),
            Self::Member(_) => check_fee_bounds(fee, RENEWAL_FEE),
            Self::Batch(seal) => seal.check_fees(fee),
            Self::Solo(solo) => {
                check_fee_bounds(fee, RENEWAL_FEE)?;
                require(
                    fee < solo.moved && solo.moved <= crate::amount::CAPACITY,
                    "invalid public renewal amount",
                )
            }
        }
    }

    pub(super) fn check_counts(&self, inputs: usize, outputs: usize) -> Result<()> {
        let valid = match self {
            Self::Current => {
                (1..=PAYMENT_LIMIT).contains(&inputs) && (1..=PAYMENT_LIMIT).contains(&outputs)
            }
            Self::Registration(seats) => {
                (1..=BATCH_SIZE).contains(&seats.len())
                    && (1..=PAYMENT_LIMIT).contains(&inputs)
                    && (1..=PAYMENT_LIMIT).contains(&outputs)
            }
            Self::Member(_) | Self::Solo(_) => inputs == 1 && outputs == 1,
            Self::Batch(_) => inputs == BATCH_SIZE && outputs == BATCH_SIZE,
        };
        require(valid, "invalid transaction dimensions")
    }
}

impl Encode for Projection {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Current => out.push(0),
            Self::Member(directory) => {
                out.push(4);
                directory.encode(out);
            }
            Self::Registration(seats) => {
                out.push(6);
                crate::codec::put_list(seats, out);
            }
            Self::Batch(seal) => {
                out.push(8);
                seal.encode(out);
            }
            Self::Solo(solo) => {
                out.push(9);
                solo.moved.encode(out);
                solo.proof.encode(out);
                solo.audit.encode(out);
            }
        }
    }
}

impl Decode for Projection {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Current),
            4 => Ok(Self::Member(input.array()?)),
            6 => Ok(Self::Registration(input.list(BATCH_SIZE)?)),
            8 => Ok(Self::Batch(Box::new(renewal::Seal::decode(input)?))),
            9 => Ok(Self::Solo(Box::new(Solo {
                moved: u64::decode(input)?,
                proof: Proof::decode(input)?,
                audit: Fr::decode(input)?,
            }))),
            _ => Err(Error("invalid expiry proof tag")),
        }
    }
}

impl Core {
    pub(super) fn old(&self) -> bool {
        previous_period(self.inputs[0].ids[0].height) != self.boundary
    }

    pub(super) fn projection_message(&self, moved: u64) -> Hash {
        if self.inputs.len() == 1 {
            // The solo proof precedes the sender stamp. The stamp covers
            // that proof, then the owner signs the entire statement.
            let mut statement = Vec::new();
            self.write_with_stamp(&mut statement, Stamp::default());
            return hash(b"renewal/solo/v1", &[&statement, &moved.to_le_bytes()]);
        }
        // The batch wire reconstructs these from each passenger's fee and
        // output. Keep the individual pseudo-outputs bound by this proof
        // even though the fee list is carried separately in the seal.
        let mut statement = self.bytes();
        for input in &self.inputs {
            input.pseudo.encode(&mut statement);
        }
        hash(b"expiry/statement/v7", &[&statement, &moved.to_le_bytes()])
    }

    pub(super) fn verify_debit(&self, moved: u64, proof: Proof) -> Result<()> {
        let paid = self
            .inputs
            .iter()
            .fold(Point::IDENTITY, |p, i| p + i.pseudo);
        proof.verify_debit(&self.projection_message(moved), paid - *H * scalar(moved))
    }
}

impl Transaction {
    /// Converted value before the fee, publicly disclosed by a solo renewal.
    pub fn public_renewal_amount(&self) -> Option<u64> {
        match &self.projection {
            Projection::Solo(solo) => Some(solo.moved),
            _ => None,
        }
    }

    pub fn migration(&self) -> u64 {
        match self.projection {
            Projection::Current | Projection::Registration(_) | Projection::Member(_) => 0,
            Projection::Batch(ref seal) => seal.moved,
            Projection::Solo(ref solo) => solo.moved,
        }
    }

    pub(crate) fn period_anchor(&self) -> Hash {
        self.core.anchor
    }

    pub(crate) fn expiry_boundary(&self) -> u64 {
        self.core.boundary
    }

    /// A batch is one indivisible group in storage. Each member is a
    /// separate authorized payment for the block minimum.
    pub(crate) fn signed_payments(&self) -> usize {
        match self.projection {
            Projection::Batch(_) => BATCH_SIZE,
            _ => 1,
        }
    }

    pub(super) fn check_period(&self) -> Result<()> {
        require(
            self.core.old()
                == matches!(
                    self.projection,
                    Projection::Batch(_) | Projection::Member(_) | Projection::Solo(_)
                ),
            "older inputs require a renewal",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::Account;
    use crate::protocol::HISTORY_LIMIT;
    use crate::transaction::tests::Chain;
    use rand_core::OsRng;

    fn disclosure(tx: &mut Transaction) -> &mut Solo {
        let Projection::Solo(solo) = &mut tx.projection else {
            panic!("expected solo renewal")
        };
        solo
    }

    #[test]
    fn public_renewal_binds_the_converted_amount_fee_and_destination() -> Result<()> {
        let owner = Account::generate(&mut OsRng);
        let mut chain = Chain::new(HISTORY_LIMIT + 1, 100, &owner);
        let ring: References = chain
            .outputs
            .keys()
            .copied()
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let spend = chain.spend(&owner, ring[0], Action::Ordinary, Role::Ordinary);
        assert_eq!(spend.opening.amount, 1000);
        assert_eq!(spend.units(chain.scale)?, 999);
        let tx = renew_public(
            &chain,
            spend,
            ring,
            owner.address(),
            998,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        assert_eq!(tx.public_renewal_amount(), Some(999));
        assert_eq!(
            tx.outputs()[0]
                .open(&owner, chain.strand(), Role::Ordinary)
                .unwrap()
                .amount,
            1
        );
        let tx = Transaction::from_bytes(&tx.bytes())?;
        assert!(tx.verify(&chain)?.seats.is_empty());
        assert!(tx.projection.check_counts(2, 1).is_err());
        assert!(tx.projection.check_counts(1, 2).is_err());
        assert!(tx.projection.check_counts(BATCH_SIZE, BATCH_SIZE).is_err());
        assert!(RenewalSubmission::from_bytes(&tx.bytes()).is_err());

        for moved in [0, tx.fee(), crate::amount::CAPACITY + 1] {
            let mut bad = tx.clone();
            disclosure(&mut bad).moved = moved;
            assert!(bad.verify(&chain).is_err());
            assert!(Transaction::from_bytes(&bad.bytes()).is_err());
        }
        let mut wrong = tx.clone();
        disclosure(&mut wrong).moved += 1;
        assert_eq!(
            wrong.verify(&chain).err(),
            Some(Error("invalid expiry debit proof"))
        );
        let mut wrong = tx.clone();
        disclosure(&mut wrong).audit += Fr::from(1u64);
        assert_eq!(
            wrong.verify(&chain).err(),
            Some(Error("wrong aggregate funding amount"))
        );
        let mut wrong = tx.clone();
        wrong.core.fee = PAYMENT_FEE;
        assert!(Transaction::from_bytes(&wrong.bytes()).is_err());
        assert!(wrong.verify(&chain).is_err());
        let mut stripped = tx.clone();
        stripped.projection = Projection::Current;
        assert!(stripped.verify(&chain).is_err());
        assert!(Transaction::from_bytes(&stripped.bytes()).is_err());
        let mut wrong = tx.clone();
        wrong.core.strand = Strand::new(1)?;
        assert!(wrong.verify(&chain).is_err());
        let mut altered = tx.clone();
        altered.core.outputs[0] = chain.outputs[&ring[1]].clone();
        assert!(altered.verify(&chain).is_err());
        chain.parent = [42; 32];
        chain.height += 1;
        tx.verify(&chain)?;
        chain.anchor = [1; 32];
        assert_eq!(tx.verify(&chain).err(), Some(Error("stale expiry period")));
        Ok(())
    }
}

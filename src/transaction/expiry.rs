//! Only a complete batch may debit the older pool. Tags 1–3 and the old lid batch tag 5 are retired.
use super::*;

#[derive(Clone)]
pub(super) enum Projection {
    Current,
    Registration(Vec<FerryReservation>),
    Member(Hash),
    Batch(Box<renewal::Seal>),
}

impl Projection {
    pub(super) fn check_fee(&self, fee: u64) -> Result<()> {
        match self {
            Self::Current => check_payment_fee(fee, 1),
            Self::Registration(seats) => check_payment_fee(fee, seats.len()),
            Self::Member(_) => check_fee_bounds(fee, RENEWAL_FEE),
            Self::Batch(seal) => seal.check_fees(fee),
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
            Self::Member(_) => inputs == 1 && outputs == 1,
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
                out.push(7);
                seal.encode(out);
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
            7 => Ok(Self::Batch(Box::new(renewal::Seal::decode(input)?))),
            _ => Err(Error("invalid expiry proof tag")),
        }
    }
}

impl Core {
    pub(super) fn old(&self) -> bool {
        previous_period(self.inputs[0].ids[0].height) != self.boundary
    }

    pub(super) fn projection_message(&self, moved: u64) -> Hash {
        hash(
            b"expiry/statement/v7",
            &[&self.bytes(), &moved.to_le_bytes()],
        )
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
    pub fn migration(&self) -> u64 {
        match self.projection {
            Projection::Current | Projection::Registration(_) | Projection::Member(_) => 0,
            Projection::Batch(ref seal) => seal.moved,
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
                    Projection::Batch(_) | Projection::Member(_)
                ),
            "older inputs require a renewal batch",
        )
    }
}

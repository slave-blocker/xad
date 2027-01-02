//! Current payments and renewals use the same signed fields. One byte
//! selects the ring rules. A renewal has no public amount field.
use super::*;

impl RingPolicy {
    pub(super) fn check_rings<'a>(
        self,
        view: &impl View,
        rings: impl IntoIterator<Item = &'a References>,
    ) -> Result<()> {
        crate::protocol::validate_rings_with(rings, view.next_height(), view.spend_ages(), self)
    }

    pub(crate) fn check_fee(self, fee: u64) -> Result<()> {
        let minimum = match self {
            Self::Payment => PAYMENT_FEE,
            Self::Renewal => RENEWAL_FEE,
        };
        check_fee_bounds(fee, minimum)
    }

    /// The signed fee leaves at least one atom for the new receipt.
    pub(crate) fn minimum_renewal_debit(self, fee: u64) -> u64 {
        match self {
            Self::Payment => 0,
            Self::Renewal => fee + 1,
        }
    }

    pub(crate) fn check_counts(self, inputs: usize, outputs: usize) -> Result<()> {
        let valid = match self {
            Self::Payment => {
                (1..=MAX_INPUTS).contains(&inputs) && (1..=PAYMENT_LIMIT).contains(&outputs)
            }
            Self::Renewal => (inputs, outputs) == (1, 1),
        };
        require(valid, "invalid transaction dimensions")
    }
}

// A distinct signed tag keeps earlier renewal statements out of v19.
const RENEWAL_TAG: u8 = 11;

impl Encode for RingPolicy {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Self::Payment => 0,
            Self::Renewal => RENEWAL_TAG,
        });
    }
}

impl Decode for RingPolicy {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Payment),
            RENEWAL_TAG => Ok(Self::Renewal),
            _ => Err(Error("invalid expiry proof tag")),
        }
    }
}

impl Transaction {
    pub fn is_renewal(&self) -> bool {
        matches!(self.policy, RingPolicy::Renewal)
    }

    pub(crate) fn ring_policy(&self) -> RingPolicy {
        self.policy
    }

    pub(crate) fn period_anchor(&self) -> Hash {
        self.core.anchor
    }

    pub(crate) fn expiry_boundary(&self) -> u64 {
        self.core.boundary
    }

    pub(super) fn check_period(&self) -> Result<()> {
        let source = previous_period(self.core.inputs[0].ids[0].height);
        require(
            (source != self.core.boundary) == self.is_renewal(),
            "older inputs require a renewal",
        )
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/transaction/expiry.rs");

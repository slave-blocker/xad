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

impl Encode for RingPolicy {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self {
            Self::Payment => 0,
            Self::Renewal => 10,
        });
    }
}

impl Decode for RingPolicy {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match u8::decode(input)? {
            0 => Ok(Self::Payment),
            10 => Ok(Self::Renewal),
            _ => Err(Error("invalid expiry proof tag")),
        }
    }
}

/// Bound an old receipt using every ring position and the publicly
/// checked conversion. This calculation never selects a real position.
pub(crate) fn ring_reserve(
    ring: &[crate::protocol::OutputId],
    fee: u64,
    scale: crate::amount::DecimalScale,
    mut nominal: impl FnMut(crate::protocol::OutputId) -> Option<u64>,
) -> Result<u64> {
    require(ring.len() == crate::RING_SIZE, "missing renewal references")?;
    let mut largest = 0;
    for &id in ring {
        let limit = nominal(id).ok_or(Error("missing renewal limit"))?;
        require(limit <= crate::amount::CAPACITY, "invalid renewal limit")?;
        largest = largest.max(limit);
    }
    let gross = scale.ratio().divide(largest).0;
    require(gross > fee, "renewal cannot fund a positive output")?;
    Ok(gross)
}

impl Transaction {
    pub(crate) fn private_reserve(&self, view: &impl View) -> Result<u64> {
        if !self.is_renewal() {
            return Ok(0);
        }
        ring_reserve(self.possible_sources(0), self.fee(), self.scale(), |id| {
            view.renewal_limit(id)
        })
    }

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

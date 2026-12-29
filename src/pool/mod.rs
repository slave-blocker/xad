//! Public integer backing for outputs with the same expiry date.
mod expiry;

use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{INITIAL_SUBSIDY, TAIL_SUBSIDY, subsidy};
use crate::transaction::{FerryReservation, REGISTRATION_BURN};
use crate::{Error, Result, require};
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct MasterPool {
    created: u64,
    entries: BTreeMap<u64, u64>,
    fees: u64,
    burned: u64,
    prover: u64,
}

const NUMERIC: u32 = 1 << 31;
// The low two bits count deductions. The other 29 payload bits commit
// the burn without growing headers or changing masters with no registrations.
pub(crate) const MAX_BURN: u64 =
    (crate::difficulty::MAX_BLOCK_BYTES / FerryReservation::WIRE_BYTES) as u64 * REGISTRATION_BURN;
const _: () = assert!(MAX_BURN < 1 << 29);
pub(crate) const HEADER_BYTES: usize = 8 + 4 + 8 + 8 * cfg!(feature = "paid-checkpoints") as usize;
pub(crate) const SLOT_BYTES: usize = 8 + 8;

impl Encode for MasterPool {
    fn encode(&self, out: &mut Vec<u8>) {
        self.created.encode(out);
        (NUMERIC | (self.burned as u32) << 2 | self.entries.len() as u32).encode(out);
        self.fees.encode(out);
        #[cfg(feature = "paid-checkpoints")]
        self.prover.encode(out);
        for (height, amount) in &self.entries {
            height.encode(out);
            amount.encode(out);
        }
    }
}

impl Decode for MasterPool {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let created = u64::decode(input)?;
        let tag = u32::decode(input)?;
        let count = tag & 3;
        let burned = u64::from((tag & !NUMERIC) >> 2);
        require(
            tag & NUMERIC != 0 && count <= 2 && burned <= MAX_BURN,
            "invalid expiry pool layout",
        )?;
        let fees = u64::decode(input)?;
        let prover = if cfg!(feature = "paid-checkpoints") {
            u64::decode(input)?
        } else {
            0
        };
        require(
            crate::protocol::valid_checkpoint_amount(prover),
            "invalid checkpoint subsidy",
        )?;
        let mut entries = BTreeMap::new();
        let mut previous = 0;
        for _ in 0..count {
            let height = u64::decode(input)?;
            require(height > previous, "unordered pool slots")?;
            previous = height;
            let amount = u64::decode(input)?;
            require(amount > 0, "empty expiry deduction")?;
            entries.insert(height, amount);
        }
        let pool = Self {
            created,
            entries,
            fees,
            burned,
            prover,
        };
        // The enclosing master checks which of the two rates applies.
        require(
            matches!(pool.implied_subsidy()?, INITIAL_SUBSIDY | TAIL_SUBSIDY),
            "incorrect master pool balance",
        )?;
        Ok(pool)
    }
}

impl MasterPool {
    /// Includes unspent carry, migrated funds and this master's subsidy.
    pub fn created(&self) -> u64 {
        self.created
    }

    pub fn prover_reward(&self) -> u64 {
        self.prover
    }

    /// Total signed debits for fees, including the registration burn.
    pub fn fees(&self) -> u64 {
        self.fees
    }

    pub fn burned(&self) -> u64 {
        self.burned
    }

    pub fn miner_fees(&self) -> u64 {
        self.fees - self.burned
    }

    /// Withdrawals in atoms, ordered by source height.
    pub fn deductions(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.entries
            .iter()
            .map(|(&height, &amount)| (height, amount))
    }

    fn withdrawn(&self) -> Result<u64> {
        self.deductions().try_fold(0u64, |sum, (_, amount)| {
            sum.checked_add(amount)
                .ok_or(Error("pool balance overflow"))
        })
    }

    fn implied_subsidy(&self) -> Result<u64> {
        let withdrawn = self.withdrawn()?;
        require(
            self.burned <= self.fees && self.fees <= withdrawn,
            "unfunded fees",
        )?;
        self.created
            .checked_sub(withdrawn - self.burned)
            .and_then(|v| v.checked_sub(self.prover))
            .ok_or(Error("incorrect master pool balance"))
    }

    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn issue_checkpoint(&mut self, amount: u64) -> Result<()> {
        require(
            self.prover == 0 && crate::protocol::valid_checkpoint_amount(amount),
            "invalid checkpoint subsidy",
        )?;
        self.created = self
            .created
            .checked_add(amount)
            .ok_or(Error("pool overflow"))?;
        self.prover = amount;
        Ok(())
    }

    pub(crate) fn check_balance(&self, height: u64, fees: u64) -> Result<()> {
        if self.burned > 0 {
            let carry = self
                .entries
                .get(&height.saturating_sub(1))
                .copied()
                .unwrap_or(0);
            require(
                self.burned <= MAX_BURN
                    && height > crate::protocol::RETAIN
                    && height > crate::protocol::previous_period(height) + 1
                    && self.burned <= carry,
                "unfunded registration burn",
            )?;
        }
        require(
            self.implied_subsidy()? == subsidy(height),
            "incorrect master pool balance",
        )?;
        require(self.fees == fees, "incorrect master fees")
    }
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_pool_rejects_small_claims_even_when_the_balance_matches() -> Result<()> {
    let mut pool = MasterPool::rollover(1, 0, 0, std::iter::empty())?;
    for amount in 1..crate::zerosync::MIN_CHECKPOINT_MASTERS {
        assert!(pool.issue_checkpoint(amount).is_err());
        assert_eq!(pool.created(), INITIAL_SUBSIDY);
        let mut encoded = pool.clone();
        encoded.created += amount;
        encoded.prover = amount;
        assert!(MasterPool::from_bytes(&encoded.bytes()).is_err());
    }
    pool.issue_checkpoint(20)?;
    assert_eq!(MasterPool::from_bytes(&pool.bytes())?.prover_reward(), 20);
    Ok(())
}

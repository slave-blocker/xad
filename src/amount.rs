//! A strand checks its reserve after expiry at each consensus cutoff.
//! Every XAD always has 10,000 atoms, including across a reduction.
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{
    ATOMS_PER_XAD, DECIMAL_PLACES, HISTORY_LIMIT, INITIAL_SUBSIDY, RETAIN, TAIL_SUBSIDY,
    last_cutoff,
};
use crate::{Error, Result, require};

// Protect the entire mining schedule plus enough space to resume with
// one maximum-span receipt after a cut. Further proofs use free capacity.
pub const RESERVE: u64 = RETAIN * TAIL_SUBSIDY + crate::protocol::MAX_PROVER_REWARD;
pub const CAPACITY: u64 = 184_467_440_737;
pub const RETAINED_LIMIT: u64 = CAPACITY - RESERVE;

// The wire decoder and maximum block weight bound every miner, prover
// and payment position. No height in a period can exceed this count.
pub(crate) const SLOTS_PER_MASTER: u64 = 8_448;
pub(crate) const PROTECTED: u64 = if cfg!(feature = "renewal-v19") {
    crate::transaction::RENEWAL_FEE + 1
} else {
    0
};
pub(crate) const CONVERTIBLE: u64 = RETAINED_LIMIT - RETAIN * SLOTS_PER_MASTER * PROTECTED;
const _: () = assert!(PROTECTED * RESERVE < CONVERTIBLE);

pub(crate) const INITIAL_PROVER_ROOM: u64 = CAPACITY - HISTORY_LIMIT * INITIAL_SUBSIDY;
const _: () = assert!(INITIAL_PROVER_ROOM >= crate::protocol::MAX_PROVER_REWARD);

/// Subsidies still due between the current tip and the next cut, inclusive.
pub(crate) fn mining_reserve(tip: u64) -> u64 {
    if tip < HISTORY_LIMIT {
        (HISTORY_LIMIT - tip) * INITIAL_SUBSIDY
    } else {
        (RETAIN - tip % RETAIN) * TAIL_SUBSIDY
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Ratio {
    pub kept: u64,
    pub before: u64,
}

impl Ratio {
    pub fn at_cut(excess: u64) -> Self {
        Self {
            kept: CONVERTIBLE,
            before: CONVERTIBLE + excess,
        }
    }

    /// The public offset leaves amounts through the minimum funded
    /// renewal unchanged. A zero input must still give a zero output.
    pub fn offset(self) -> u64 {
        PROTECTED * (self.before - self.kept)
    }

    /// Bound a group whose individual credits round separately.
    pub fn upper(self, atoms: u64, slots: usize) -> u64 {
        let value =
            u128::from(atoms) * u128::from(self.kept) + u128::from(self.offset()) * slots as u128;
        (value / u128::from(self.before)).min(u128::from(atoms)) as u64
    }

    // At a cut each output rounds down independently. A balanced split
    // has at most two denominations, regardless of the number of slots.
    pub(crate) fn split_value(self, total: u64, count: usize) -> u64 {
        let n = count as u64;
        let (small, extra) = (total / n, total % n);
        let base = self.divide(small).0 * (n - extra);
        if extra == 0 {
            base
        } else {
            base + self.divide(small + 1).0 * extra
        }
    }

    /// Only the product needs a double-width intermediate. Both operands,
    /// the quotient, the remainder and the live total fit in u64.
    pub fn divide(self, atoms: u64) -> (u64, u64) {
        let product = u128::from(atoms) * u128::from(self.kept) + u128::from(self.offset());
        let divisor = u128::from(self.before);
        ((product / divisor) as u64, (product % divisor) as u64)
    }
}

/// Finite scale slots. The tail rotates through slots 2..=5 after slot 1.
/// Actual period identity is committed by the sealed parent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct DecimalScale {
    epoch: u64,
    shortfall: u64,
}

const HAS_REDUCTION: u64 = 1 << 63;

impl Encode for DecimalScale {
    fn encode(&self, out: &mut Vec<u8>) {
        if self.shortfall == 0 {
            self.epoch.encode(out);
        } else {
            (self.epoch | HAS_REDUCTION).encode(out);
            self.shortfall.encode(out);
        }
    }
}

impl Decode for DecimalScale {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let tag = u64::decode(input)?;
        let epoch = tag & !HAS_REDUCTION;
        require(
            epoch <= Self::at_height(crate::protocol::MAX_HEIGHT).epoch,
            "invalid cutoff epoch",
        )?;
        let shortfall = if tag & HAS_REDUCTION != 0 {
            let atoms = u64::decode(input)?;
            require(
                epoch > 0 && (1..=RESERVE).contains(&atoms),
                "invalid cutoff reduction",
            )?;
            atoms
        } else {
            0
        };
        Ok(Self { epoch, shortfall })
    }
}

impl DecimalScale {
    pub fn epoch(self) -> u64 {
        self.epoch
    }

    pub fn shortfall(self) -> u64 {
        self.shortfall
    }

    /// Height determines the calendar only. Use Ledger::next_scale for
    /// the actual strand-specific reduction committed at the last cut.
    pub fn at_height(height: u64) -> Self {
        let cutoff = last_cutoff(height.min(crate::protocol::MAX_HEIGHT).saturating_sub(1));
        Self {
            epoch: (cutoff / RETAIN).saturating_sub(1),
            shortfall: 0,
        }
    }

    pub(crate) fn with_shortfall(self, shortfall: u64) -> Self {
        debug_assert!(shortfall <= RESERVE && (self.epoch > 0 || shortfall == 0));
        Self { shortfall, ..self }
    }

    pub(crate) fn ratio(self) -> Ratio {
        Ratio::at_cut(self.shortfall)
    }

    pub fn next_cut_height(self) -> Option<u64> {
        (self.epoch + 2).checked_mul(RETAIN)
    }

    pub fn places(self) -> i8 {
        DECIMAL_PLACES as i8
    }
    pub fn atoms_per_unit(self) -> u64 {
        1
    }
    pub fn atoms(self, units: u64) -> u128 {
        units.into()
    }

    pub fn exact_units(self, atoms: u128) -> Result<u64> {
        u64::try_from(atoms).map_err(|_| Error("amount exceeds scale"))
    }

    pub fn subsidy(self) -> Result<u64> {
        Ok(if self.epoch == 0 {
            INITIAL_SUBSIDY
        } else {
            TAIL_SUBSIDY
        })
    }

    pub(crate) fn precedes(self, target: Self) -> bool {
        self.epoch + 1 == target.epoch || (self.epoch == 5 && target.epoch == 2)
    }

    pub fn value_at(self, units: u64, target: Self) -> Result<u64> {
        require(
            self.epoch == target.epoch || self.precedes(target),
            "amount predates retained history",
        )?;
        if self.epoch == target.epoch || target.shortfall == 0 {
            return Ok(units);
        }
        Ok(target.ratio().divide(units).0)
    }

    pub(crate) fn reward_at(self, total: u64, count: usize, target: Self) -> Result<u64> {
        require(
            (1..=crate::protocol::MIN_BLOCK_OUTPUTS).contains(&count),
            "invalid reward count",
        )?;
        if self.precedes(target) && target.shortfall != 0 {
            Ok(target.ratio().split_value(total, count))
        } else {
            self.value_at(total, target)
        }
    }

    pub fn format_xad(self, units: u128) -> String {
        let base = u128::from(ATOMS_PER_XAD);
        format!("{}.{:04} XAD", units / base, units % base)
    }
}

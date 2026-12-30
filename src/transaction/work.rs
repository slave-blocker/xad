//! The signed payment stamp pays for expansion. Ferry registration and
//! closing work are independent of the payment's expansion level.
use super::{Core, Projection, Transaction};
use crate::crypto::hash;
#[cfg(test)]
use crate::transaction::by_version;
use crate::{Error, Hash, Result, require};

const WORK: &[u8] = if cfg!(feature = "experimental-v15") {
    b"sender/work/v15"
} else {
    b"sender/work/v14"
};
const STATEMENT: &[u8] = if cfg!(feature = "experimental-v15") {
    b"sender/statement/v15"
} else {
    b"sender/statement/v14"
};

pub(crate) const MAX_LEVEL: u8 = 10;
const BASE_BITS: u32 = 12;
const COUNTER_BITS: u32 = 28;
const COOPERATION_BITS: u32 = 12;
const RESERVATION_BITS: u32 = 12;
const CLOSING_BITS: u32 = 23;
const _: () = assert!(BASE_BITS + (MAX_LEVEL as u32) < COUNTER_BITS);
const _: () = assert!(RESERVATION_BITS < CLOSING_BITS && CLOSING_BITS < 32);
const _: () = assert!(BASE_BITS + (MAX_LEVEL as u32) < CLOSING_BITS);

fn meets_target(digest: Hash, bits: u32) -> bool {
    let prefix = u32::from_be_bytes(digest[..4].try_into().expect("four hash bytes"));
    prefix.leading_zeros() >= bits
}

/// All puzzles take a fixed-size digest so a trial never rehashes a payment.
#[derive(Clone, Copy)]
pub(crate) enum FerryWork {
    // Off-chain only. Neither puzzle is accepted for a reservation or closure.
    Proposal,
    Receipt,
    Reservation,
    Close,
}

impl FerryWork {
    pub(crate) fn check(self, seed: &Hash, nonce: u32) -> Result<Hash> {
        let (domain, bits, error): (&[u8], _, _) = match self {
            Self::Proposal => (
                b"ferry/proposal-work/v1",
                COOPERATION_BITS,
                "invalid ferry proposal work",
            ),
            Self::Receipt => (
                b"ferry/receipt-work/v1",
                COOPERATION_BITS,
                "invalid ferry receipt work",
            ),
            Self::Reservation => (
                b"renewal/reserve-work/v1",
                RESERVATION_BITS,
                "invalid reservation work",
            ),
            Self::Close => (
                b"renewal/close-work/v1",
                CLOSING_BITS,
                "invalid renewal closing work",
            ),
        };
        let digest = hash(domain, &[seed, &nonce.to_le_bytes()]);
        require(meets_target(digest, bits), error)?;
        Ok(digest)
    }

    pub(crate) fn solve(self, seed: &Hash) -> Result<(u32, Hash)> {
        for nonce in 0..=u32::MAX {
            if let Ok(digest) = self.check(seed, nonce) {
                return Ok((nonce, digest));
            }
        }
        Err(Error("ferry work nonce space exhausted"))
    }
}

/// Level zero requires no payment work. Expansion starts at 13 bits and each
/// further tenth doubles the expected number of trials.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct WorkLevel(u8);

impl WorkLevel {
    pub fn new(level: u8) -> Result<Self> {
        require(level <= MAX_LEVEL, "work level must be between 0 and 10")?;
        Ok(Self(level))
    }

    pub fn level(self) -> u8 {
        self.0
    }

    fn accepts(self, digest: Hash) -> bool {
        meets_target(digest, BASE_BITS + u32::from(self.0))
    }
}

/// A dedicated 32-bit field in the signed payment header.
#[derive(Clone, Copy, Default)]
pub(super) struct Stamp(u32);

impl Stamp {
    pub(super) fn from_bits(bits: u32) -> Result<Self> {
        let level = WorkLevel::new((bits >> COUNTER_BITS) as u8)?;
        require(level.0 != 0 || bits == 0, "nonzero nonce without work")?;
        Ok(Self(bits))
    }

    pub(super) fn bits(self) -> u32 {
        self.0
    }

    pub(super) fn level(self) -> WorkLevel {
        WorkLevel((self.0 >> COUNTER_BITS) as u8)
    }

    fn valid(self, seed: &Hash) -> bool {
        let digest = hash(WORK, &[seed, &self.0.to_le_bytes()]);
        self.level().accepts(digest)
    }

    pub(super) fn solve(core: &Core, projection: &Projection, level: WorkLevel) -> Result<Self> {
        if level.0 == 0 {
            return Ok(Self::default());
        }
        let seed = challenge(core, projection);
        let tag = u32::from(level.0) << COUNTER_BITS;
        for nonce in 0..(1 << COUNTER_BITS) {
            let stamp = Self(tag | nonce);
            if stamp.valid(&seed) {
                return Ok(stamp);
            }
        }
        Err(Error("sender work nonce space exhausted"))
    }
}

// Hash the entire unsigned statement once, excluding only the work field.
// This preserves the full attachment digest or masked-share commitment.
fn challenge(core: &Core, projection: &Projection) -> Hash {
    let mut statement = Vec::new();
    core.write_statement(&mut statement, projection, Stamp::default());
    hash(STATEMENT, &[&statement])
}

impl Transaction {
    /// An indivisible batch can only use space all its senders authorized.
    pub fn work_level(&self) -> WorkLevel {
        match &self.projection {
            Projection::Batch(seal) => seal.level(),
            _ => self.core.stamp.level(),
        }
    }

    pub(crate) fn check_sender_work(&self) -> Result<()> {
        require(
            !matches!(self.projection, Projection::Batch(_)),
            "expected individual payment",
        )?;
        self.projection.check_fee(self.fee())?;
        if self.core.stamp.bits() == 0 {
            return Ok(());
        }
        let seed = challenge(&self.core, &self.projection);
        require(self.core.stamp.valid(&seed), "invalid sender work")
    }
}

#[test]
fn sender_work_hashes_the_exact_statement_with_a_zero_stamp() {
    use crate::codec::Encode;

    let mut tx = super::tests::closing_payment();
    assert_eq!(tx.core.stamp.bits(), 0);
    let wire = tx.bytes();
    assert_eq!(wire.len(), by_version(11_224, 10_414));
    let domain = if cfg!(feature = "experimental-v15") {
        b"sender/statement/v15"
    } else {
        b"sender/statement/v14"
    };
    let expected = hash(domain, &[&wire[..by_version(10_234, 9_424)]]);
    tx.core.stamp = Stamp(1 << COUNTER_BITS);
    assert_eq!(challenge(&tx.core, &tx.projection), expected);
}

#[test]
fn ferry_work_targets() {
    for (bits, expected) in [
        (COOPERATION_BITS, 12),
        (RESERVATION_BITS, 12),
        (CLOSING_BITS, 23),
    ] {
        let mut digest = [0xff; 32];
        let limit = u32::MAX >> expected;
        digest[..4].copy_from_slice(&limit.to_be_bytes());
        assert!(meets_target(digest, bits));
        digest[..4].copy_from_slice(&(limit + 1).to_be_bytes());
        assert!(!meets_target(digest, bits));
    }
}

#[test]
fn sender_work_level_and_digest_boundaries() -> Result<()> {
    assert_eq!(Stamp::from_bits(0)?.level(), WorkLevel::default());
    assert!(Stamp::from_bits(1).is_err());
    assert!(Stamp::from_bits((1 << COUNTER_BITS) - 1).is_err());
    for level in 1..=MAX_LEVEL {
        let expected = WorkLevel::new(level)?;
        let stamp =
            Stamp::from_bits((u32::from(level) << COUNTER_BITS) | ((1 << COUNTER_BITS) - 1))?;
        assert_eq!(stamp.level(), expected);
        let mut digest = [0xff; 32];
        let limit = u32::MAX >> (BASE_BITS + u32::from(level));
        digest[..4].copy_from_slice(&limit.to_be_bytes());
        assert!(expected.accepts(digest));
        digest[..4].copy_from_slice(&(limit + 1).to_be_bytes());
        assert!(!expected.accepts(digest));
    }
    for level in MAX_LEVEL + 1..16 {
        assert!(Stamp::from_bits(u32::from(level) << COUNTER_BITS).is_err());
    }
    Ok(())
}

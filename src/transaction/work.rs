//! The signed payment stamp pays for expansion.
use super::{Core, RingPolicy, Transaction};
use crate::crypto::hash;
use crate::{Error, Hash, Result, require};

const WORK: &[u8] = b"sender/work/v16";
const STATEMENT: &[u8] = b"sender/statement/v16";

pub(crate) const MAX_LEVEL: u8 = 10;
const BASE_BITS: u32 = 12;
const COUNTER_BITS: u32 = 28;
const _: () = assert!(BASE_BITS + (MAX_LEVEL as u32) < COUNTER_BITS);
fn meets_target(digest: Hash, bits: u32) -> bool {
    let prefix = u32::from_be_bytes(digest[..4].try_into().expect("four hash bytes"));
    prefix.leading_zeros() >= bits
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

    pub(super) fn solve(core: &Core, policy: &RingPolicy, level: WorkLevel) -> Result<Self> {
        if level.0 == 0 {
            return Ok(Self::default());
        }
        let seed = challenge(core, policy);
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
fn challenge(core: &Core, policy: &RingPolicy) -> Hash {
    let mut statement = Vec::new();
    core.write_statement(&mut statement, policy, Stamp::default());
    hash(STATEMENT, &[&statement])
}

impl Transaction {
    pub fn work_level(&self) -> WorkLevel {
        self.core.stamp.level()
    }

    pub(crate) fn check_sender_work(&self) -> Result<()> {
        self.policy.check_fee(self.fee())?;
        if self.core.stamp.bits() == 0 {
            return Ok(());
        }
        let seed = challenge(&self.core, &self.policy);
        require(self.core.stamp.valid(&seed), "invalid sender work")
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/transaction/work.rs");

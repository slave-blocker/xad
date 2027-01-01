//! The master signs one commitment to all renewals in payment order.
//! Fees already occur in the miner reward. No pool balance goes on the wire.
mod splits;
pub(crate) use splits::{Ceilings, Source};

use crate::amount::CAPACITY;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::curve::{Compressed, H, Point, WIDTH, scalar};
use crate::protocol::{ProofRewards, previous_period, subsidy};
use crate::transaction::{LimitProof, MIN_SIGNED_INPUT_BYTES, RENEWAL_FEE, Transaction};
use crate::{Error, Result, require};
use std::sync::Arc;

pub(crate) const HEADER_BYTES: usize = 2 + 8;
pub(crate) const RENEWAL_BYTES: usize = 8 + 8 + WIDTH;
const MAX_RENEWALS: usize = crate::difficulty::MAX_BLOCK_BYTES / MIN_SIGNED_INPUT_BYTES;
const _: () = assert!(MAX_RENEWALS <= u16::MAX as usize);

pub(crate) fn public(value: u64) -> Point {
    if value == 0 {
        Point::IDENTITY
    } else {
        *H * scalar(value)
    }
}

// A sum may be zero. Individual transaction points keep their strict decoder.
pub(crate) fn read_sum(input: &mut Reader<'_>) -> Result<Point> {
    let bytes = input.array()?;
    if bytes == Point::IDENTITY.compress() {
        Ok(Point::IDENTITY)
    } else {
        Point::decompress(bytes)
    }
}

#[derive(Clone)]
pub struct MasterPool {
    fees: u64,
    prover: ProofRewards,
    renewals: Option<Box<Renewals>>,
}

#[derive(Clone)]
struct Renewals {
    fees: u64,
    upper: u64,
    debit: Point,
    limits: Vec<Option<Arc<LimitProof>>>,
}

impl MasterPool {
    pub fn fees(&self) -> u64 {
        self.fees
    }
    /// Total issuance outside the miner split.
    pub fn prover_reward(&self) -> u64 {
        self.prover.total()
    }
    pub fn proof_rewards(&self) -> ProofRewards {
        self.prover
    }
    pub fn renewal_fees(&self) -> u64 {
        self.renewals.as_ref().map_or(0, |r| r.fees)
    }
    pub fn renewal_count(&self) -> usize {
        self.limits().len()
    }
    pub fn renewal_minimum(&self) -> u64 {
        self.renewal_fees() + self.renewal_count() as u64
    }
    pub fn renewal_ceiling(&self) -> u64 {
        self.renewals.as_ref().map_or(0, |r| r.upper)
    }
    pub fn renewal_commitment(&self) -> Option<Compressed> {
        self.renewals.as_ref().map(|r| r.debit.compress())
    }
    pub(crate) fn debit(&self) -> Point {
        self.renewals.as_ref().map_or(Point::IDENTITY, |r| r.debit)
    }
    pub(crate) fn limits(&self) -> &[Option<Arc<LimitProof>>] {
        self.renewals.as_ref().map_or(&[], |r| &r.limits)
    }

    pub(crate) fn build<'a>(
        height: u64,
        fees: u64,
        upper: u64,
        txs: impl Iterator<Item = &'a Transaction>,
    ) -> Result<Self> {
        let mut debit = Point::IDENTITY;
        let mut renewal_fees = 0u64;
        let mut limits = Vec::new();
        for tx in txs.filter(|tx| tx.is_renewal()) {
            debit += tx.outputs()[0].commitment();
            renewal_fees = renewal_fees
                .checked_add(tx.fee())
                .ok_or(Error("renewal fee overflow"))?;
            limits.push(tx.limit.clone());
        }
        let renewals = if limits.is_empty() {
            require(upper == 0, "renewal limit without renewals")?;
            None
        } else {
            Some(Box::new(Renewals {
                fees: renewal_fees,
                upper,
                debit: debit + public(renewal_fees),
                limits,
            }))
        };
        let pool = Self {
            fees,
            prover: ProofRewards::default(),
            renewals,
        };
        pool.check_balance(height, fees)?;
        Ok(pool)
    }

    pub(crate) fn issue_checkpoint(&mut self, amount: ProofRewards) -> Result<()> {
        require(
            self.prover.total() == 0 && amount.valid(),
            "invalid checkpoint subsidy",
        )?;
        self.prover = amount;
        Ok(())
    }

    pub(crate) fn check_balance(&self, height: u64, fees: u64) -> Result<()> {
        require(
            self.fees == fees && fees < CAPACITY,
            "incorrect master fees",
        )?;
        require(self.prover.valid(), "invalid checkpoint subsidy")?;
        if let Some(rows) = &self.renewals {
            let count = rows.limits.len();
            require(
                previous_period(height) > 0
                    && (1..=MAX_RENEWALS).contains(&count)
                    && (count as u64 * RENEWAL_FEE..=fees).contains(&rows.fees)
                    && (self.renewal_minimum()..=CAPACITY).contains(&rows.upper),
                "invalid renewal bounds",
            )?;
        }
        Ok(())
    }

    pub(crate) fn check_debit(&self, fees: u64, outputs: Point) -> Result<()> {
        require(
            fees == self.renewal_fees() && outputs + public(fees) == self.debit(),
            "renewal commitment differs from payments",
        )
    }

    pub(crate) fn read(input: &mut Reader<'_>, height: u64, reward: u64) -> Result<Self> {
        let fees = reward
            .checked_sub(subsidy(height))
            .ok_or(Error("insufficient miner reward"))?;
        let prover = ProofRewards::decode(input)?;
        let n = usize::from(u16::decode(input)?);
        require(
            n <= MAX_RENEWALS && n <= input.remaining(),
            "oversized renewal list",
        )?;
        let renewals = if n == 0 {
            None
        } else {
            let fees = u64::decode(input)?;
            let upper = u64::decode(input)?;
            let debit = read_sum(input)?;
            let mut limits = Vec::with_capacity(n);
            for _ in 0..n {
                limits.push(match u8::decode(input)? {
                    0 => None,
                    1 => Some(Arc::new(LimitProof::decode(input)?)),
                    _ => return Err(Error("invalid renewal proof tag")),
                });
            }
            Some(Box::new(Renewals {
                fees,
                upper,
                debit,
                limits,
            }))
        };
        let pool = Self {
            fees,
            prover,
            renewals,
        };
        pool.check_balance(height, fees)?;
        Ok(pool)
    }
}

impl Encode for MasterPool {
    fn encode(&self, out: &mut Vec<u8>) {
        self.prover.encode(out);
        (self.renewal_count() as u16).encode(out);
        if let Some(rows) = &self.renewals {
            rows.fees.encode(out);
            rows.upper.encode(out);
            rows.debit.encode(out);
            for proof in &rows.limits {
                u8::from(proof.is_some()).encode(out);
                if let Some(limit) = proof {
                    limit.encode(out);
                }
            }
        }
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/pool/mod.rs");

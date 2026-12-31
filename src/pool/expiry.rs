//! All outputs expiring together share one backing balance. Roll it
//! forward in full, even in a master containing no ordinary transactions.
use super::MasterPool;
use crate::protocol::{previous_period, subsidy};
use crate::transaction::Transaction;
use crate::{Error, Result, require};
use std::collections::BTreeMap;

fn check_reserve<'a>(
    reserve: u64,
    mut transactions: impl Iterator<Item = &'a Transaction>,
) -> Result<()> {
    let minimum = transactions.try_fold(0u64, |sum, tx| {
        sum.checked_add(tx.ring_policy().minimum_renewal_debit(tx.fee()))
            .ok_or(Error("reservation overflow"))
    })?;
    require(
        (minimum == 0) == (reserve == 0) && reserve >= minimum,
        "invalid private reservation",
    )
}

impl MasterPool {
    pub(crate) fn rollover<'a>(
        height: u64,
        carry: u64,
        fees: u64,
        reserve: u64,
        transactions: impl Iterator<Item = &'a Transaction>,
    ) -> Result<Self> {
        let boundary = previous_period(height);
        check_reserve(reserve, transactions)?;
        let mut entries = BTreeMap::new();
        if carry > 0 {
            require(height > boundary + 1, "unexpected period carry")?;
            entries.insert(height - 1, carry);
        }
        if reserve > 0 {
            require(boundary != 0, "no preceding period")?;
            entries.insert(boundary, reserve);
        }
        let mut pool = Self {
            created: 0,
            reserved: reserve > 0,
            prover: 0,
            entries,
            fees,
        };
        pool.created = pool
            .withdrawn()?
            .checked_add(subsidy(height))
            .ok_or(Error("pool balance overflow"))?;
        pool.check_balance(height, fees)?;
        Ok(pool)
    }

    /// The transaction proofs bind each private debit. Independently, the integer
    /// ledger checks the carry and available balance before accepting a master.
    pub(crate) fn check_migrations<'a>(
        &self,
        height: u64,
        reserve: u64,
        transactions: impl Iterator<Item = &'a Transaction>,
    ) -> Result<()> {
        let prior = self
            .entries
            .get(&previous_period(height))
            .copied()
            .unwrap_or_default();
        check_reserve(reserve, transactions)?;
        require(self.reserved == (reserve > 0), "incorrect reservation flag")?;
        require(prior == reserve, "incorrect period migration")
    }
}

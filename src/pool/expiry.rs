//! All outputs expiring together share one backing balance. Roll it
//! forward in full, even in a master containing no ordinary transactions.
use super::MasterPool;
use crate::protocol::{previous_period, subsidy};
use crate::transaction::Transaction;
use crate::{Error, Result, require};
use std::collections::BTreeMap;

fn transfers<'a>(mut transactions: impl Iterator<Item = &'a Transaction>) -> Result<(u64, u64)> {
    transactions.try_fold((0u64, 0u64), |(moved, burned), tx| {
        Ok((
            moved
                .checked_add(tx.migration())
                .ok_or(Error("migration overflow"))?,
            burned
                .checked_add(tx.registration_burn())
                .ok_or(Error("registration burn overflow"))?,
        ))
    })
}

impl MasterPool {
    pub(crate) fn rollover<'a>(
        height: u64,
        carry: u64,
        fees: u64,
        transactions: impl Iterator<Item = &'a Transaction>,
    ) -> Result<Self> {
        let boundary = previous_period(height);
        let (moved, burned) = transfers(transactions)?;
        let mut entries = BTreeMap::new();
        if carry > 0 {
            require(height > boundary + 1, "unexpected period carry")?;
            entries.insert(height - 1, carry);
        }
        if moved > 0 {
            require(boundary != 0, "no preceding period")?;
            entries.insert(boundary, moved);
        }
        let mut pool = Self {
            created: 0,
            prover: 0,
            entries,
            fees,
            burned,
        };
        pool.created = pool
            .withdrawn()?
            .checked_add(subsidy(height))
            .and_then(|n| n.checked_sub(burned))
            .ok_or(Error("pool balance overflow"))?;
        pool.check_balance(height, fees)?;
        Ok(pool)
    }

    /// The transaction proofs bind the migration. Independently, the integer
    /// ledger checks the carry and available balance before accepting a master.
    pub(crate) fn check_migrations<'a>(
        &self,
        height: u64,
        transactions: impl Iterator<Item = &'a Transaction>,
    ) -> Result<()> {
        let prior = self
            .entries
            .get(&previous_period(height))
            .copied()
            .unwrap_or_default();
        let (moved, burned) = transfers(transactions)?;
        require(prior == moved, "incorrect period migration")?;
        require(burned == self.burned, "incorrect registration burn")
    }
}

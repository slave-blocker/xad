//! Index the public replay independently of any proof. One link per retained
//! master permits a constant-time check at either end of a proposed batch.
//! Only the link at the cutoff is serialized in the sealed parent.
use super::{Ledger, PoolLedger};
use crate::block::SignedMaster;
use crate::zerosync::{
    label,
    money::{self, Row},
};
use crate::{Error, Hash, Result};

const _: () = {
    use crate::{amount, protocol};
    assert!(money::CAP == amount::CAPACITY && money::CARRY == amount::RETAINED_LIMIT);
    assert!(money::BASIS == amount::CONVERTIBLE && money::PROTECTED == amount::PROTECTED);
    assert!(money::MAX_BONUS == protocol::MAX_PROVER_REWARD);
    assert!(money::INITIAL == protocol::INITIAL_SUBSIDY && money::TAIL == protocol::TAIL_SUBSIDY);
    assert!(money::MINER_SLOTS == protocol::MIN_BLOCK_OUTPUTS as u64);
    assert!(money::MIN_FEE == crate::transaction::RENEWAL_FEE);
    assert!(money::INITIAL % money::MINER_SLOTS == 0 && money::TAIL % money::MINER_SLOTS == 0);
};

impl SignedMaster {
    pub(crate) fn money_row(&self) -> Row {
        let pool = self.pool();
        Row {
            id: self.raw_id(),
            reward: self.reward(),
            fees: pool.fees(),
            checkpoint: self.proof_rewards().checkpoint(),
            conservation: self.proof_rewards().conservation(),
            renewals: self.renewal_count() as u64,
            renewal_fees: pool.renewal_fees(),
            upper: pool.renewal_ceiling(),
            payment_age: self.spend_ages().payment,
            reward_age: self.spend_ages().reward,
        }
    }
}

impl PoolLedger {
    pub(super) fn book_hash(&self) -> Hash {
        money::digest(&self.public_book().bytes())
    }

    pub(super) fn link_master(&self, previous: Hash, before: Hash, master: &SignedMaster) -> Hash {
        money::link(
            previous,
            before,
            self.book_hash(),
            master.strand().index(),
            master.height(),
            &master.money_row(),
        )
    }
}

impl Ledger {
    pub(super) fn opening_link(&self) -> Hash {
        self.boundary()
            .map_or_else(|| Self::genesis(self.strand), |b| b.money)
    }

    pub(super) fn latest_link(&self) -> Hash {
        self.entries
            .back()
            .map_or_else(|| self.opening_link(), |e| e.money)
    }

    pub(crate) fn money_link(&self, logical: u64) -> Result<Hash> {
        let h = label(logical);
        if h == self.floor() {
            return Ok(self.opening_link());
        }
        self.entry(h)
            .map(|e| e.money)
            .ok_or(Error("conservation cursor outside retained history"))
    }

    /// Reconstruct an opening only when a local operator starts a prover.
    /// No transaction bodies, spent keys or hidden balances are needed.
    #[cfg(feature = "zerosync-prover")]
    pub(crate) fn book_at(&self, logical: u64) -> Result<money::Book> {
        let mut book = self.boundary().map_or_else(
            || PoolLedger::default().public_book(),
            |b| b.pools.public_book(),
        );
        let rank = self
            .rank(label(logical))
            .ok_or(Error("missing conservation opening"))?;
        for master in self.masters().take(rank as usize) {
            book.advance(master.height(), &master.money_row())
                .map_err(|_| Error("cannot replay conservation opening"))?;
        }
        Ok(book)
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/ledger/conservation.rs");

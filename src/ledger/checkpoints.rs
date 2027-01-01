//! Retention is local. References point to the first use on this strand.
//! Repeating a ticket ID never keeps another copy of a proof alive.
use super::{Ledger, Stored};
use crate::block::{SignedMaster, Slave};
use crate::codec::Encode;
use crate::protocol::{HISTORY_LIMIT, ProofRewards, TARGET_SECONDS, distance, previous_period};
use crate::zerosync::{Checkpoint, ReceiptRef, Statement};
use crate::{Error, Result, require};

/// Six target days of masters on each strand independently.
pub const DEFAULT_ZEROSYNC_WINDOW: u64 = 6 * 86_400 / TARGET_SECONDS;

// Zero means inherit the matching value from the sealed parent, if any.
// Rebase at each cutoff before a public height can be reused.
#[derive(Clone, Copy, Default)]
pub(super) struct Origins {
    active: u64,
    settled: u64,
}

impl Origins {
    pub(super) fn rebase(&mut self, cut: u64) {
        for origin in [&mut self.active, &mut self.settled] {
            if previous_period(*origin) != cut {
                *origin = 0;
            }
        }
    }

    fn contains(self, height: u64) -> bool {
        self.active == height || self.settled == height
    }
}

impl Stored {
    pub(super) fn check_recovered_proof(&self, slave: &Slave) -> Result<()> {
        let master = self.master();
        let index = master
            .checkpoint_slave_index()
            .ok_or(Error("missing checkpoint slot"))?;
        master.check_slave(index, slave)?;
        let mut projected = slave.clone();
        projected.prune_checkpoint();
        require(
            self.proof_slave()
                .is_some_and(|s| s.bytes() == projected.bytes()),
            "recovered checkpoint disagrees with local records",
        )
    }

    pub(super) fn recover_proof(&mut self, slave: Slave) -> Result<()> {
        self.check_recovered_proof(&slave)?;
        *self.proof_slave_mut().expect("checked proof slot") = slave;
        Ok(())
    }
}

impl Ledger {
    fn origins(&self) -> Origins {
        self.entries
            .back()
            .map_or_else(Origins::default, |e| e.origins)
    }

    pub(super) fn next_origins(&self, block: &Stored) -> Origins {
        let mut origins = self.origins();
        if let Some(proof) = block.statement() {
            origins.active = block.master().height();
            if proof.paying_strand() == self.strand {
                origins.settled = origins.active;
            }
        }
        origins
    }

    fn active_at(&self, origin: u64) -> Option<&Statement> {
        if origin == 0 {
            return self
                .boundary()?
                .checkpoint
                .as_deref()
                .map(Checkpoint::statement);
        }
        self.entry(origin)?.block.statement()
    }

    fn settlement_at(&self, origin: u64) -> Option<&Statement> {
        if origin == 0 {
            return self
                .boundary()?
                .settled
                .as_deref()
                .map(Checkpoint::statement);
        }
        self.entry(origin)?.block.statement()
    }

    pub(crate) fn checkpoint_at(&self, h: u64) -> Option<&Statement> {
        self.active_at(self.entry(h)?.origins.active)
    }

    pub(crate) fn settled_at(&self, h: u64) -> Option<&Statement> {
        if h != 0 && h == self.floor() {
            return self.settlement_at(0);
        }
        self.settlement_at(self.entry(h)?.origins.settled)
    }

    fn active_statement(&self) -> Option<&Statement> {
        self.active_at(self.origins().active)
    }

    fn settled_statement(&self) -> Option<&Statement> {
        self.settlement_at(self.origins().settled)
    }

    pub(super) fn current_receipt(&self) -> Option<&ReceiptRef> {
        match self.origins().active {
            0 => self.boundary()?.checkpoint.as_ref(),
            h => self.entry(h)?.block.receipt(),
        }
    }

    pub(crate) fn active_checkpoint(&self) -> Option<&Checkpoint> {
        self.current_receipt().map(AsRef::as_ref)
    }

    pub(crate) fn settled(&self) -> Option<&ReceiptRef> {
        match self.origins().settled {
            0 => self.boundary()?.settled.as_ref(),
            h => self.entry(h)?.block.receipt(),
        }
    }

    pub(crate) fn claim_amount(&self, proof: &Statement, covered: ProofRewards) -> ProofRewards {
        let settled = self.settled_statement().map_or(0, Statement::checkpoints);
        if self.strand == proof.paying_strand() && settled < proof.checkpoints() {
            covered
        } else {
            ProofRewards::default()
        }
    }

    pub(crate) fn resolve_checkpoint<'a>(
        &'a self,
        block: &SignedMaster,
        receipt: Option<&'a Statement>,
    ) -> Result<Option<&'a Statement>> {
        let id = block.checkpoint_id();
        if id == [0; 32] {
            require(
                receipt.is_none()
                    && block.paid_ticket().covered.total() == 0
                    && block.prover_reward() == 0,
                "invalid empty checkpoint",
            )?;
            return Ok(None);
        }
        let old = self.active_statement();
        let same = old.is_some_and(|prior| prior.id() == id);
        require(
            same == receipt.is_none(),
            "missing or redundant checkpoint proof",
        )?;
        let proof = receipt.or(old).ok_or(Error("missing checkpoint receipt"))?;
        require(proof.id() == id, "wrong checkpoint ID")?;
        if let Some(settled) = self.settled_statement() {
            require(
                settled == proof
                    || settled.id() != id
                        && proof.checkpoints() > settled.checkpoints()
                        && proof.chainwork() > settled.chainwork(),
                "checkpoint already superseded",
            )?;
        }
        require(
            self.claim_amount(proof, block.paid_ticket().covered) == block.proof_rewards(),
            "wrong checkpoint issuance",
        )?;
        Ok(Some(proof))
    }

    pub fn zerosync_window(&self) -> u64 {
        self.zerosync_window
    }

    /// Keep the latest active and settled packets and the next sealed
    /// parent's receipts, even with a zero window. Increasing the window
    /// permits authenticated refills but cannot recreate missing packets.
    pub fn set_zerosync_window(&mut self, heights: u64) -> Result<()> {
        require(
            heights <= HISTORY_LIMIT,
            "ZeroSync window exceeds history limit",
        )?;
        self.zerosync_window = heights;
        let old = self.entries.len().saturating_sub(heights as usize);
        for i in 0..old {
            self.prune_proof(i);
        }
        Ok(())
    }

    fn prune_proof(&mut self, i: usize) {
        let entry = &self.entries[i];
        if entry.block.receipt().is_none() {
            return;
        }
        let h = entry.block.master().height();
        if self.origins().contains(h)
            || self
                .pending
                .as_ref()
                .and_then(|b| self.entry(b.height))
                .is_some_and(|e| e.origins.contains(h))
        {
            return;
        }
        let block = &mut self.entries[i].block;
        block
            .proof_slave_mut()
            .expect("verified proof slot")
            .prune_checkpoint();
        self.trail.refresh_body(block);
    }

    pub(super) fn prune_checkpoint_next(&mut self) {
        let len = self.entries.len();
        if let Some(i) = len.checked_sub(self.zerosync_window as usize + 1) {
            self.prune_proof(i);
        }
        // Overdue protected receipts become eligible on supersession.
        if len >= 2 && self.origins().active == self.height {
            let previous = self.entries[len - 2].origins;
            for h in [previous.active, previous.settled] {
                if h != 0
                    && let Some(age) = distance(h, self.height)
                    && age >= self.zerosync_window
                    && age < len as u64
                {
                    self.prune_proof(len - 1 - age as usize);
                }
            }
        }
    }

    pub(super) fn check_live_receipts(&self) -> Result<()> {
        require(
            self.active_statement().is_some() == self.current_receipt().is_some()
                && self.settled_statement().is_some() == self.settled().is_some(),
            "missing live checkpoint receipt",
        )
    }

    // Rewinding a private candidate can uncover an old, pruned receipt.
    // Establish the exact signed bytes again before using that candidate.
    pub(crate) fn recover_live_receipts(
        &mut self,
        mut fetch: impl FnMut(&SignedMaster, usize) -> Result<Slave>,
    ) -> Result<()> {
        let origins = self.origins();
        for h in [origins.active, origins.settled] {
            if h == 0 {
                continue;
            }
            let i = distance(self.first_height(), h).ok_or(Error("unknown checkpoint origin"))?
                as usize;
            let stored = &mut self
                .entries
                .get_mut(i)
                .ok_or(Error("missing checkpoint origin"))?
                .block;
            if stored.missing_proof_bytes() != 0 {
                let master = stored.master();
                let index = master
                    .checkpoint_slave_index()
                    .ok_or(Error("missing checkpoint slot"))?;
                stored.recover_proof(fetch(master, index)?)?;
                self.trail.refresh_body(stored);
            }
        }
        self.check_live_receipts()
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/ledger/checkpoints.rs");

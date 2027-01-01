//! Compare the independent audit cursor and both endpoints to native history.
//! Proof verification alone can never authorize issuance.
use super::protocol::conservation::{Audit, Endpoints, Heights};
use super::{CheckpointUse, Statement, label};
use crate::codec::Decode;
use crate::node::{History, Node};
use crate::output::Address;
use crate::protocol::{ProofRewards, STRANDS, Strand};
use crate::{Error, Result, require};

impl Node {
    /// Count unpaid, still-retained public rows across all eight strands.
    pub fn unproved_conservation(&self) -> Result<u64> {
        self.ensure_running()?;
        let prior = self
            .settled_checkpoint()
            .ok_or(Error("unsettled genesis checkpoint"))?;
        let heights = self.checkpoint_heights(Some(prior))?;
        let starts = super::protocol::conservation::start(prior.conservation_heights(), &heights);
        super::protocol::paid::new_masters(&starts, &heights).map_err(Error)
    }
}

impl Statement {
    pub fn conservation_beneficiary(&self) -> Option<Address> {
        (self.audit.amount > 0)
            .then(|| Address::from_bytes(&self.audit.payee).expect("checked auditor"))
    }

    pub fn conservation_heights(&self) -> &Heights {
        &self.audit.end
    }

    /// The batch size in the journal. Reusing the receipt earns zero.
    pub fn conservation_count(&self) -> u64 {
        self.audit.amount
    }

    pub(super) fn check_genesis_audit(&self) -> Result<()> {
        require(
            self.audit == Audit::empty([0; STRANDS]),
            "nonempty genesis conservation claim",
        )
    }
}

impl History {
    pub(super) fn audit_endpoints(&self, starts: &Heights, ends: &Heights) -> Result<Endpoints> {
        let mut endpoints = Endpoints::default();
        for strand in Strand::all() {
            let i = strand.index();
            if ends[i] > starts[i] {
                let ledger = self.ledger(strand);
                endpoints.record(
                    i,
                    ledger.money_link(starts[i])?,
                    ledger.money_link(ends[i])?,
                );
            }
        }
        Ok(endpoints)
    }

    // The audit can lag behind a ticket whose own tips are still retained.
    // Always count the rows. A trusted historical prefix may lack an old
    // endpoint, but a new claim and an independent replay require both.
    fn matches_audit(
        &self,
        proof: &Statement,
        starts: &Heights,
        usage: CheckpointUse,
    ) -> Result<bool> {
        let mut expired = false;
        for strand in Strand::all() {
            let i = strand.index();
            let end = proof.audit.end[i];
            if starts[i] == end {
                continue;
            }
            let chain = self.ledger(strand);
            let tip = proof.heights()[i];
            let rank = chain.rank(label(tip)).ok_or(Error("missing audit tip"))?;
            if tip - starts[i] > rank {
                require(
                    usage == CheckpointUse::AuthenticatedPrefix && chain.floor() != 0,
                    "expired conservation opening",
                )?;
                expired = true;
                continue;
            }
            for position in [starts[i], end] {
                require(
                    chain.rank(label(position)) == Some(rank - (tip - position)),
                    "wrong conservation position",
                )?;
            }
        }
        if expired {
            return Ok(true);
        }
        Ok(self.audit_endpoints(starts, &proof.audit.end)?.root() == proof.audit.root)
    }

    pub(super) fn check_audit(
        &self,
        parent: &Statement,
        proof: &Statement,
        checkpoint: u64,
        usage: CheckpointUse,
    ) -> Result<ProofRewards> {
        let audit = &proof.audit;
        let starts = audit
            .check(parent.conservation_heights(), proof.heights(), checkpoint)
            .map_err(|_| Error("invalid conservation coverage"))?;
        if audit.amount != 0 {
            require(
                self.matches_audit(proof, &starts, usage)?,
                "conservation proof differs from native history",
            )?;
        }
        ProofRewards::new(checkpoint, audit.amount)
    }
}

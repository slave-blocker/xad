//! Paid network only. No local peer scores, optional proof cache, receipt
//! arrival times or wall clocks enter the ticket validity calculation.
use super::protocol::paid::{new_masters, paid_coverage};
use super::{Checkpoint, MAX_PACKET_BYTES, Statement, protocol};
use crate::block::SignedMaster;
use crate::codec::{Decode, Encode, Reader};
use crate::node::{History, Node};
use crate::protocol::{ProofRewards, STRANDS, Strand};
use crate::ticket::Tips;
use crate::{Error, Result, require};
use std::sync::Arc;

pub(crate) type ReceiptRef = Arc<Checkpoint>;

/// Only a pinned snapshot or the authenticated prefix of a bootstrap can
/// rely on a previous check of records which have since expired.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckpointUse {
    Admission,
    Replay,
    AuthenticatedPrefix,
}

pub(crate) fn write_attachment(receipt: Option<&ReceiptRef>, out: &mut Vec<u8>) {
    let bytes = receipt.map_or(&[][..], |p| p.as_bytes());
    (bytes.len() as u32).encode(out);
    out.extend_from_slice(bytes);
}

pub(crate) fn read_attachment(input: &mut Reader<'_>) -> Result<Option<ReceiptRef>> {
    let len = u32::decode(input)? as usize;
    if len == 0 {
        return Ok(None);
    }
    require(len <= MAX_PACKET_BYTES, "oversize checkpoint attachment")?;
    Ok(Some(Arc::new(Checkpoint::verify(input.take(len)?)?)))
}

impl Statement {
    pub(crate) const SIZE: usize = protocol::paid::PAID_LEN;

    pub(crate) fn write_local(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.state.paid_journal(
            super::IMAGE.into(),
            &self.payee,
            &self.audit,
        ));
    }

    pub(crate) fn read_local(input: &mut Reader<'_>) -> Result<Self> {
        Self::read(input.take(Self::SIZE)?)
    }

    /// Resolve logical heights only after checking the exact eight tips,
    /// their period seals, dependency closure and timestamp on the replay.
    pub(crate) fn bootstrap_heights(&self, history: &History) -> Result<[u64; STRANDS]> {
        require(
            self.checkpoints() > 1 && self.matches_history(history, true),
            "checkpoint does not authenticate retained history",
        )?;
        Ok(self.heights().map(protocol::label))
    }

    /// The ordinal, independent of the nonce, assigns exactly one paying
    /// strand. Competing claims for this ordinal must share a native fork.
    pub fn paying_strand(&self) -> Strand {
        Strand::all()[((self.checkpoints() - 1) % STRANDS as u64) as usize]
    }

    fn extends(&self, parent: &Self) -> bool {
        self.state.last.header[4..36] == parent.id()
            && self.chainwork() > parent.chainwork()
            && parent.checkpoints().checked_add(1) == Some(self.checkpoints())
    }

    pub(super) fn follows(&self, parent: Option<&Self>) -> bool {
        match parent {
            None => self.checkpoints() == 1 && self.state.last.view == super::genesis().last.view,
            Some(old) if self.id() == old.id() => self == old,
            Some(old) => self.extends(old),
        }
    }
}

impl History {
    pub(crate) fn watermark(&self) -> Option<&Checkpoint> {
        let mut best: Option<&Checkpoint> = None;
        for strand in Strand::all() {
            if let Some(proof) = self.ledger(strand).settled().map(AsRef::as_ref)
                && best.is_none_or(|old| proof.preferred_to(old))
            {
                best = Some(proof);
            }
        }
        best
    }

    pub(crate) fn checkpoint_coverage(
        &self,
        tips: &Tips,
        proof: &Checkpoint,
    ) -> Result<ProofRewards> {
        self.coverage_at(tips, proof, CheckpointUse::Admission)
    }

    fn coverage_at(
        &self,
        tips: &Tips,
        proof: &Statement,
        usage: CheckpointUse,
    ) -> Result<ProofRewards> {
        let replay = usage != CheckpointUse::Admission;
        let labels = proof.heights().map(protocol::label);
        let mut heights = [0; STRANDS];
        let mut best: Option<&Statement> = None;
        for strand in Strand::all() {
            let i = strand.index();
            let chain = self.ledger(strand);
            let h = chain
                .checkpoint_position(&tips[i], replay)
                .ok_or(Error("checkpoint ticket outside retained history"))?;
            heights[i] = h;
            if proof.checkpoints() != 1 {
                let position = chain.rank(h).ok_or(Error("missing ticket rank"))?;
                let old = chain
                    .rank(labels[i])
                    .ok_or(Error("missing checkpoint rank"))?;
                require(old <= position, "checkpoint ahead of ticket")?;
            }
            if let Some(prior) = chain.settled_at(h)
                && best.is_none_or(|p| prior.preferred_to(p))
            {
                best = Some(prior);
            }
        }

        require(
            self.closed_view(&heights, tips, replay),
            "ticket omitted a dependency",
        )?;
        require(
            proof.checkpoints() == 1 || proof.matches_history(self, replay),
            "checkpoint outside ticket history",
        )?;
        require(
            proof.follows(best),
            "checkpoint does not extend ticket watermark",
        )?;
        match best {
            None => {
                proof.check_genesis_audit()?;
                Ok(ProofRewards::default())
            }
            Some(parent) if proof == parent => Ok(ProofRewards::default()),
            Some(parent) => self.new_coverage(parent, proof, usage),
        }
    }

    // Recompute the guest's forward distance on the node. When both
    // tips survive we can also count the actual masters between them.
    // This rules out charging a backward step as a lap around the labels.
    fn new_coverage(
        &self,
        parent: &Statement,
        proof: &Statement,
        usage: CheckpointUse,
    ) -> Result<ProofRewards> {
        for strand in Strand::all() {
            let i = strand.index();
            let old = parent.heights()[i];
            let new = proof.heights()[i];
            let label = protocol::label(new);
            require(
                protocol::advance(old, label) == Some(new)
                    && (old == new) == (parent.tips()[i] == proof.tips()[i]),
                "inconsistent checkpoint advance",
            )?;
            let chain = self.ledger(strand);
            let prior = protocol::label(old);
            if chain.checkpoint_block_id(prior, true) == Some(parent.tips()[i])
                && let Some(start) = chain.rank(prior)
            {
                let end = chain.rank(label).ok_or(Error("missing checkpoint rank"))?;
                require(
                    end.checked_sub(start) == Some(new - old),
                    "checkpoint advance differs from retained masters",
                )?;
            } else {
                require(chain.floor() != 0, "missing settled checkpoint tip")?;
            }
        }
        let fresh = paid_coverage(parent.heights(), proof.heights()).map_err(Error)?;
        self.check_audit(parent, proof, fresh, usage)
    }

    pub(crate) fn check_paid_master(
        &self,
        master: &SignedMaster,
        proof: &Statement,
        usage: CheckpointUse,
    ) -> Result<()> {
        let tips = Strand::all().map(|s| master.ticket_tip(s));
        require(
            self.coverage_at(&tips, proof, usage)? == master.paid_ticket().covered,
            "wrong checkpoint coverage",
        )
    }
}

impl Node {
    /// The on-chain watermark, excluding locally preferred unpaid offers.
    pub fn settled_checkpoint(&self) -> Option<&Checkpoint> {
        self.history.watermark()
    }

    /// Combined logical advance since settlement. Pending offers leave this
    /// count unchanged until one of them settles on its assigned strand.
    pub fn uncheckpointed_masters(&self) -> Result<u64> {
        self.ensure_running()?;
        let parent = self
            .settled_checkpoint()
            .ok_or(Error("unsettled genesis checkpoint"))?;
        let heights = self.checkpoint_heights(Some(parent))?;
        new_masters(parent.heights(), &heights).map_err(Error)
    }

    /// Coverage and one-time awards, in atoms, for both provers.
    pub fn proof_terms(&self) -> Result<(ProofRewards, ProofRewards)> {
        let (_, covered, awards) = self.mining_offer()?;
        Ok((covered, awards))
    }

    /// Keep the receipt and its amounts together when preparing a ticket.
    pub(crate) fn mining_offer(&self) -> Result<(&Checkpoint, ProofRewards, ProofRewards)> {
        let proof = self.mining_checkpoint()?;
        let (covered, awards) = self.checkpoint_terms(proof)?;
        Ok((proof, covered, awards))
    }

    /// A settled checkpoint is already available on its paying strand.
    /// Automatic miners need not put another copy on an idle strand.
    pub fn pending_checkpoint(&self) -> Option<&Checkpoint> {
        let proof = self.zerosync()?;
        self.settled_checkpoint()
            .is_none_or(|prior| prior.checkpoints() < proof.checkpoints())
            .then_some(proof)
    }

    pub(crate) fn checkpoint_terms(
        &self,
        proof: &Checkpoint,
    ) -> Result<(ProofRewards, ProofRewards)> {
        let covered = self.history.checkpoint_coverage(&self.tips(), proof)?;
        let payer = self.ledger(proof.paying_strand());
        let amount = payer.claim_amount(proof, covered);
        require(
            amount.total() <= payer.prover_room(),
            "checkpoint payment awaits strand capacity",
        )?;
        Ok((covered, amount))
    }

    pub fn mining_checkpoint(&self) -> Result<&Checkpoint> {
        self.ensure_running()?;
        self.zerosync().ok_or(Error("no verified checkpoint"))
    }
}

impl History {
    pub(crate) fn check_restored_checkpoint(
        &self,
        master: &SignedMaster,
        proof: &Statement,
        authenticated: bool,
    ) -> Result<()> {
        // Only a local pin or a master inside the authenticated prefix
        // can cover a parent that has since expired.
        let expired = Strand::all().into_iter().any(|s| {
            let chain = self.ledger(s);
            chain.floor() != 0
                && (chain
                    .checkpoint_position(&master.ticket_tip(s), true)
                    .is_none()
                    || (proof.checkpoints() != 1
                        && chain
                            .checkpoint_position(&proof.tips()[s.index()], true)
                            .is_none()))
        });
        if expired && authenticated {
            return Ok(());
        }
        let usage = if authenticated {
            CheckpointUse::AuthenticatedPrefix
        } else {
            CheckpointUse::Replay
        };
        self.check_paid_master(master, proof, usage)
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/zerosync/consensus.rs");

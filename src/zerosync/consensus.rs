//! Paid network only. No local peer scores, optional proof cache, receipt
//! arrival times or wall clocks enter the ticket validity calculation.
use super::{Checkpoint, MAX_PACKET_BYTES, protocol};
use crate::block::SignedMaster;
use crate::codec::{Decode, Encode, Reader};
use crate::node::{History, Node};
use crate::protocol::{STRANDS, Strand};
use crate::ticket::Tips;
use crate::{Error, Result, require};
use std::sync::Arc;

pub const MAX_LAG: u8 = 20;
pub(crate) type ReceiptRef = Arc<Checkpoint>;

// The ticket contains the ID and lag. Only the first use on a strand
// transports a new seal. All subsequent references inherit it by ID.
pub(crate) fn attachment_bytes(receipt: Option<&Checkpoint>) -> usize {
    32 + 1 + 4 + receipt.map_or(0, |p| p.as_bytes().len())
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

// Each additional bit doubles the new work. Round the fresh share to a whole
// slot, then pay only whole slots remaining as the proof ages.
fn slots(bits: u32, lag: u8) -> Result<usize> {
    require(lag < MAX_LAG, "checkpoint expired")?;
    // The payout is already capped at 15 slots by 26 bits.
    let work = 1u64 << bits.min(26);
    let base = 1u64 << 20;
    let denominator = base + work;
    let fresh = ((16 * work + denominator / 2) / denominator).clamp(1, 15);
    Ok((fresh * u64::from(MAX_LAG - lag) / u64::from(MAX_LAG)).max(1) as usize)
}

impl Checkpoint {
    pub fn prover_slots(&self, lag: u8) -> Result<usize> {
        slots(self.difficulty_bits(), lag)
    }

    fn extends(&self, parent: &Self) -> bool {
        self.state.last.header[4..36] == parent.id()
            && self.chainwork() > parent.chainwork()
            && parent.checkpoints().checked_add(1) == Some(self.checkpoints())
    }

    pub(super) fn follows(&self, parent: Option<&Self>) -> bool {
        match parent {
            None => self.checkpoints() == 1,
            Some(old) => self.id() == old.id() || self.extends(old),
        }
    }
}

impl History {
    pub(crate) fn watermark(&self) -> Option<&Checkpoint> {
        let mut best: Option<&Checkpoint> = None;
        for strand in Strand::all() {
            if let Some(proof) = self.ledger(strand).active_checkpoint()
                && best.is_none_or(|old| proof.preferred_to(old))
            {
                best = Some(proof);
            }
        }
        best
    }

    pub(crate) fn checkpoint_lag(&self, tips: &Tips, proof: &Checkpoint) -> Result<u8> {
        let labels = proof.heights().map(protocol::label);
        let mut heights = [0; STRANDS];
        let mut best: Option<&Checkpoint> = None;
        let mut lag = 0u64;
        for strand in Strand::all() {
            let i = strand.index();
            let chain = self.ledger(strand);
            let h = chain
                .position(&tips[i])
                .or_else(|| (chain.block_id(0) == Some(tips[i])).then_some(0))
                .ok_or(Error("checkpoint ticket outside retained history"))?;
            heights[i] = h;
            let position = chain.rank(h).ok_or(Error("missing ticket rank"))?;
            let old = chain
                .rank(labels[i])
                .ok_or(Error("missing checkpoint rank"))?;
            lag += position
                .checked_sub(old)
                .ok_or(Error("checkpoint ahead of ticket"))?;
            if let Some(prior) = chain.checkpoint_at(h)
                && best.is_none_or(|p| prior.preferred_to(p))
            {
                best = Some(prior);
            }
        }
        require(lag < u64::from(MAX_LAG), "checkpoint expired")?;
        require(
            self.closed_view(&heights, tips),
            "ticket omitted a dependency",
        )?;
        require(
            proof.matches_history(self),
            "checkpoint outside ticket history",
        )?;
        require(
            proof.follows(best),
            "checkpoint does not extend ticket watermark",
        )?;
        Ok(lag as u8)
    }

    pub(crate) fn check_paid_master(
        &self,
        master: &SignedMaster,
        proof: &Checkpoint,
    ) -> Result<()> {
        let tips = Strand::all().map(|s| master.ticket_tip(s));
        require(
            self.checkpoint_lag(&tips, proof)? == master.checkpoint_lag(),
            "wrong checkpoint lag",
        )
    }
}

impl Node {
    pub fn paid_terms(&self) -> Result<(u8, usize)> {
        let proof = self.mining_checkpoint()?;
        let lag = self.history.checkpoint_lag(&self.tips(), proof)?;
        Ok((lag, proof.prover_slots(lag)?))
    }

    pub fn mining_checkpoint(&self) -> Result<&Checkpoint> {
        self.ensure_running()?;
        self.zerosync()
            .ok_or(Error("a paid genesis receipt is required"))
    }
}

impl History {
    pub(crate) fn check_restored_checkpoint(
        &self,
        master: &SignedMaster,
        proof: &Checkpoint,
        pinned: bool,
    ) -> Result<()> {
        // A trusted snapshot commits to the complete tip vector. A receipt
        // close to an old cut may name a parent that has since expired.
        let expired = Strand::all().into_iter().any(|s| {
            let chain = self.ledger(s);
            chain.floor() != 0
                && (chain.position(&master.ticket_tip(s)).is_none()
                    || chain.position(&proof.tips()[s.index()]).is_none())
        });
        if expired && pinned {
            return Ok(());
        }
        self.check_paid_master(master, proof)
    }
}

#[test]
fn paid_slots_increase_with_work_and_decay_with_lag() -> Result<()> {
    assert_eq!([slots(19, 0)?, slots(20, 0)?, slots(21, 0)?], [5, 8, 11]);
    assert_eq!([slots(20, 1)?, slots(20, 10)?, slots(20, 19)?], [7, 4, 1]);
    for bits in 1..=255 {
        for lag in 0..MAX_LAG {
            let count = slots(bits, lag)?;
            assert!((1..16).contains(&count));
            if bits > 1 {
                assert!(count >= slots(bits - 1, lag)?);
            }
            if lag > 0 {
                assert!(count <= slots(bits, lag - 1)?);
            }
        }
        assert!(slots(bits, MAX_LAG).is_err());
    }
    Ok(())
}

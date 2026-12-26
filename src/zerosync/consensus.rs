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

pub(crate) type ReceiptRef = Arc<Checkpoint>;

// The ticket contains the ID and new coverage. Only the first use on a strand
// transports a new seal. All subsequent references inherit it by ID.
pub(crate) fn attachment_bytes(receipt: Option<&Checkpoint>) -> usize {
    32 + 8 + 4 + receipt.map_or(0, |p| p.as_bytes().len())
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

fn new_masters(previous: &[u64; STRANDS], current: &[u64; STRANDS]) -> Result<u64> {
    current
        .iter()
        .zip(previous)
        .try_fold(0u64, |sum, (&new, &old)| {
            let delta = new
                .checked_sub(old)
                .ok_or(Error("checkpoint height decreased"))?;
            sum.checked_add(delta)
                .ok_or(Error("checkpoint coverage overflow"))
        })
}

impl Checkpoint {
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
            None => self.checkpoints() == 1,
            Some(old) => self.id() == old.id() || self.extends(old),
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

    pub(crate) fn checkpoint_coverage(&self, tips: &Tips, proof: &Checkpoint) -> Result<u64> {
        let labels = proof.heights().map(protocol::label);
        let mut heights = [0; STRANDS];
        let mut best: Option<&Checkpoint> = None;
        for strand in Strand::all() {
            let i = strand.index();
            let chain = self.ledger(strand);
            let h = chain
                .position(&tips[i])
                .or_else(|| (chain.block_id(0) == Some(tips[i])).then_some(0))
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
            self.closed_view(&heights, tips),
            "ticket omitted a dependency",
        )?;
        require(
            proof.checkpoints() == 1 || proof.matches_history(self),
            "checkpoint outside ticket history",
        )?;
        require(
            proof.follows(best),
            "checkpoint does not extend ticket watermark",
        )?;
        // The ticket establishes ancestry only. Use logical guest heights,
        // never the ticket's distance from the local tips or the receipt.
        match best {
            None => Ok(0), // the genesis receipt covers no masters
            Some(parent) => new_masters(parent.heights(), proof.heights()),
        }
    }

    pub(crate) fn check_paid_master(
        &self,
        master: &SignedMaster,
        proof: &Checkpoint,
    ) -> Result<()> {
        let tips = Strand::all().map(|s| master.ticket_tip(s));
        require(
            self.checkpoint_coverage(&tips, proof)? == master.checkpoint_coverage(),
            "wrong checkpoint coverage",
        )
    }
}

impl Node {
    /// New masters and one-time subsidy if the paying strand settles now.
    pub fn paid_terms(&self) -> Result<(u64, u64)> {
        self.checkpoint_terms(self.mining_checkpoint()?)
    }

    pub(super) fn checkpoint_terms(&self, proof: &Checkpoint) -> Result<(u64, u64)> {
        let covered = self.history.checkpoint_coverage(&self.tips(), proof)?;
        let payer = self.ledger(proof.paying_strand());
        let amount = payer.claim_amount(proof, covered);
        require(
            amount <= payer.prover_room(),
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
fn paid_subsidy_counts_only_new_masters_across_strands() -> Result<()> {
    use crate::protocol::{HISTORY_LIMIT, MAX_PROVER_REWARD, RETAIN};
    let mut before = [0; STRANDS];
    before[0] = protocol::MAX_HEIGHT;
    let mut after = before;
    after[0] += 3;
    after[1] += 5;
    after[7] += 2;
    assert_eq!(new_masters(&before, &after)?, 10);
    assert_eq!(new_masters(&after, &after)?, 0);
    assert!(new_masters(&after, &before).is_err());
    assert!(new_masters(&[0; STRANDS], &[u64::MAX; STRANDS]).is_err());
    let first = crate::block::Block::from_bytes(include_bytes!("../../tests/paid/first.block"))?;
    let root = first.master().attachment.as_deref().unwrap();
    let genesis = *root.heights();
    assert_eq!(genesis, [0; STRANDS]);
    let payee = root.beneficiary().bytes().try_into().unwrap();
    for (height, atoms) in [
        (RETAIN, 2_764_800),
        (HISTORY_LIMIT, 5_529_600),
        (protocol::MAX_HEIGHT, 19_353_600),
    ] {
        let tips = [height; STRANDS];
        assert_eq!(new_masters(&genesis, &tips)?, atoms);
        // Run the paid guest's transition checks on synthetic boundary
        // tips, starting from the real verified genesis receipt.
        let seals = Strand::all().map(|strand| [strand.index() as u8 + 1; 32]);
        let view = protocol::View {
            heights: tips,
            tips: seals,
            anchors: seals,
        };
        root.state
            .paid_template(&view, 1_800_000_000, &payee)
            .unwrap();
    }
    assert_eq!(
        new_masters(&genesis, &[protocol::MAX_HEIGHT; STRANDS])?,
        MAX_PROVER_REWARD
    );
    Ok(())
}

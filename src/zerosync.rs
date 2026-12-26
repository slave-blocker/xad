//! Recursive evidence of SHA-256d checkpoint work over eight XAD tips.
//!
//! The receipt authenticates a guest computation. Only independent XAD
//! validation establishes which masters, transactions and work are valid.
#[cfg(feature = "paid-checkpoints")]
mod consensus;
#[cfg_attr(
    any(not(feature = "zerosync-prover"), feature = "paid-checkpoints"),
    allow(dead_code)
)]
mod protocol;
#[cfg(feature = "paid-checkpoints")]
pub(crate) use consensus::{ReceiptRef, attachment_bytes, read_attachment, write_attachment};
#[cfg(feature = "zerosync-prover")]
mod prover;
#[cfg(test)]
mod tests;
#[cfg(feature = "zerosync-prover")]
pub use prover::{ProvingReport, ProvingRequest};

use crate::codec::{Decode, Reader};
use crate::node::Node;
use crate::protocol::{GENESIS_BLOCKS, STRANDS, Strand};
use crate::{Error, Hash, Result, require};
use bincode::Options;
use protocol::{JOURNAL_LEN, State};
use risc0_zkvm::{Digest, InnerReceipt, Receipt, ReceiptClaim, SuccinctReceipt, digest};

#[cfg(feature = "paid-checkpoints")]
const MAGIC: &[u8; 8] = b"XADpkt03";
#[cfg(not(feature = "paid-checkpoints"))]
const MAGIC: &[u8; 8] = b"XADpkt02";
const ENVELOPE: usize = 16;
pub const MAX_PACKET_BYTES: usize = ENVELOPE + (1 << 20);
#[cfg(feature = "paid-checkpoints")]
const IMAGE: Digest = digest!("01b1703fe16f758d019a7bb341af83b3e28278de8ab1ff366d80561439e736cf");
#[cfg(not(feature = "paid-checkpoints"))]
const IMAGE: Digest = digest!("bfb835a32558307f3a1f5ac341cccee124b9a1cc10b739955beff5a9c8702360");
const _: () =
    assert!(STRANDS == protocol::STRANDS && crate::protocol::MAX_HEIGHT == protocol::MAX_HEIGHT);

fn genesis() -> State {
    State::genesis(GENESIS_BLOCKS.map(|g| g.id()))
}

/// A fully verified checkpoint packet. The sender's bytes are never
/// interpreted as a native snapshot or credited towards RandomX work.
#[derive(Clone)]
pub struct Checkpoint {
    state: State,
    wire: std::sync::Arc<[u8]>,
    // Only the local node can mark a previously checked tip as discarded.
    discarded: [bool; STRANDS],
}

impl Checkpoint {
    /// Verify the proof independently of any node. Network admission also
    /// checks every claimed height and ID against the receiver's ledgers.
    pub fn verify(wire: &[u8]) -> Result<Self> {
        let (state, _) = verify_packet(wire)?;
        Ok(Self {
            state,
            wire: wire.into(),
            discarded: [false; STRANDS],
        })
    }

    #[cfg(feature = "paid-checkpoints")]
    pub fn beneficiary(&self) -> crate::output::Address {
        crate::output::Address::from_bytes(
            &self.wire[ENVELOPE + JOURNAL_LEN..ENVELOPE + protocol::paid::PAID_LEN],
        )
        .expect("verified payee")
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.wire
    }

    pub fn id(&self) -> Hash {
        self.state.id()
    }

    pub fn checkpoints(&self) -> u64 {
        self.state.count
    }

    pub fn heights(&self) -> &[u64; STRANDS] {
        &self.state.last.view.heights
    }

    pub fn tips(&self) -> &[Hash; STRANDS] {
        &self.state.last.view.tips
    }

    pub fn anchors(&self) -> &[Hash; STRANDS] {
        &self.state.last.view.anchors
    }

    /// Big-endian SHA-256d work. Never added to native RandomX work.
    pub fn chainwork(&self) -> &[u8; 40] {
        &self.state.work
    }

    pub fn difficulty_bits(&self) -> u32 {
        self.state.last.bits()
    }

    pub fn next_difficulty_bits(&self) -> u32 {
        self.state.next_bits()
    }

    pub fn is_current(&self, node: &Node) -> bool {
        self.tips() == &node.tips() && self.heights().map(protocol::label) == node.history.heights()
    }

    fn retained_by(&self, node: &Node) -> bool {
        // The guest pins the root even when the first prover joins after a cut.
        #[cfg(feature = "paid-checkpoints")]
        if self.checkpoints() == 1 {
            return self.state.last.view == genesis().last.view;
        }
        let labels = self.heights().map(protocol::label);
        node.history.matches_checkpoint(&labels, self.tips())
            && self.matches_history(&node.history, false)
    }

    fn matches_history(&self, history: &crate::node::History, replay: bool) -> bool {
        let labels = self.heights().map(protocol::label);
        if !history.closed_view(&labels, self.tips(), replay) {
            return false;
        }
        let mut latest = 0;
        for strand in Strand::all() {
            let i = strand.index();
            let chain = history.ledger(strand);
            let h = labels[i];
            let anchor = if h.is_multiple_of(protocol::PERIOD) {
                chain.checkpoint_block_id(h, replay)
            } else {
                chain.anchor_at(h)
            };
            if anchor != Some(self.anchors()[i]) {
                return false;
            }
            let Some(time) = chain.checkpoint_time(h) else {
                return false;
            };
            latest = latest.max(time);
        }
        // A previous checkpoint can have a slightly later time than
        // the current tips. Bound that skew by XAD's timestamp allowance.
        (latest..=latest.saturating_add(crate::difficulty::MAX_FUTURE))
            .contains(&self.state.last.timestamp())
    }

    // Keep settled history independent of the local choice of pending proof.
    pub(crate) fn preferred_to(&self, prior: &Self) -> bool {
        self.chainwork() > prior.chainwork()
            || (self.chainwork() == prior.chainwork() && self.id() < prior.id())
    }

    /// Local mining and relay policy. Only siblings have the same baseline
    /// for the payment, so comparing their height sums cancels the parent.
    pub(crate) fn preferred_offer_to(&self, prior: &Self) -> bool {
        #[cfg(feature = "paid-checkpoints")]
        if self.chainwork() == prior.chainwork()
            && self.state.last.header[4..36] == prior.state.last.header[4..36]
        {
            // Eight logical u64 heights fit in u128 even after rollover.
            let total = |proof: &Self| {
                proof
                    .heights()
                    .iter()
                    .copied()
                    .map(u128::from)
                    .sum::<u128>()
            };
            let (new, old) = (total(self), total(prior));
            if new != old {
                return new > old;
            }
        }
        self.preferred_to(prior)
    }
}

/// Use one bounded, canonical succinct seal. Decoding the general Receipt
/// enum from the wire would admit other formats and recursive containers.
fn verify_packet(wire: &[u8]) -> Result<(State, Receipt)> {
    require(wire.len() <= MAX_PACKET_BYTES, "oversize ZeroSync packet")?;
    let mut input = Reader::new(wire);
    require(input.take(8)? == MAGIC, "wrong ZeroSync format")?;
    let size = u32::decode(&mut input)? as usize;
    require(u32::decode(&mut input)? == 0, "unsealed ZeroSync records")?;
    require(
        size == input.remaining() && size > JOURNAL_LEN,
        "wrong ZeroSync length",
    )?;
    #[cfg(feature = "paid-checkpoints")]
    let journal = input.take(protocol::paid::PAID_LEN)?;
    #[cfg(feature = "paid-checkpoints")]
    crate::output::Address::from_bytes(&journal[JOURNAL_LEN..])?;
    #[cfg(not(feature = "paid-checkpoints"))]
    let journal = input.take(JOURNAL_LEN)?;
    let (image, state) =
        State::read(&journal[..JOURNAL_LEN]).map_err(|_| Error("invalid ZeroSync journal"))?;
    require(image == Hash::from(IMAGE), "wrong ZeroSync guest")?;
    require(state.network == genesis().network, "wrong ZeroSync genesis")?;
    require(state.count != 0, "empty ZeroSync checkpoint")?;
    let seal = input.take(input.remaining())?;
    let inner: SuccinctReceipt<ReceiptClaim> = bincode::options()
        .with_limit(seal.len() as u64)
        .reject_trailing_bytes()
        .deserialize(seal)
        .map_err(|_| Error("invalid ZeroSync seal"))?;
    let canonical = bincode::options()
        .serialize(&inner)
        .map_err(|_| Error("cannot encode ZeroSync seal"))?;
    require(canonical == seal, "noncanonical ZeroSync seal")?;
    let receipt = Receipt::new(InnerReceipt::Succinct(inner), journal.to_vec());
    receipt
        .verify(IMAGE)
        .map_err(|_| Error("ZeroSync proof failed"))?;
    Ok((state, receipt))
}

impl Node {
    /// One local, replaceable receipt. A matching prefix remains useful
    /// as the starting point for the next local proof while the node grows.
    pub fn zerosync(&self) -> Option<&Checkpoint> {
        #[cfg(feature = "paid-checkpoints")]
        {
            let committed = self.history.watermark();
            if self.halt_proof().is_some() {
                return None;
            }
            let mut best = committed;
            for proof in self.checkpoint.iter().chain(
                Strand::all()
                    .into_iter()
                    .filter_map(|s| self.ledger(s).active_checkpoint()),
            ) {
                // An unpaid receipt may outlive one of its native tips.
                // Keep the settled watermark, but only offer usable successors.
                if proof.follows(committed)
                    && best.is_none_or(|old| proof.preferred_offer_to(old))
                    && proof.retained_by(self)
                    && self.checkpoint_terms(proof).is_ok()
                {
                    best = Some(proof);
                }
            }
            best
        }
        #[cfg(not(feature = "paid-checkpoints"))]
        self.checkpoint.as_ref()
    }

    /// Once the paying strand settles, no sibling can displace its receipt.
    /// A peer with more work may still be a source of missing native blocks.
    pub(crate) fn prefers_offer(&self, next: &Checkpoint) -> bool {
        #[cfg(feature = "paid-checkpoints")]
        if self
            .history
            .watermark()
            .is_some_and(|p| next.chainwork() <= p.chainwork())
        {
            return false;
        }
        self.zerosync()
            .is_none_or(|prior| next.preferred_offer_to(prior))
    }

    /// Compare offers only after checking the proof and local chain.
    pub fn import_zerosync(&mut self, wire: &[u8]) -> Result<bool> {
        self.ensure_running()?;
        let next = Checkpoint::verify(wire)?;
        require(
            next.retained_by(self),
            "ZeroSync tips outside local history",
        )?;
        if !self.prefers_offer(&next) {
            return Ok(false);
        }
        #[cfg(feature = "paid-checkpoints")]
        self.checkpoint_terms(&next)?;
        self.checkpoint = Some(next);
        Ok(true)
    }

    pub(crate) fn retain_zerosync(&mut self) {
        let Some(mut proof) = self.checkpoint.take() else {
            return;
        };
        // A cut makes a verified ancestor final. A competing branch
        // displacing a still-live tip must instead invalidate the proof.
        for strand in Strand::all() {
            let i = strand.index();
            let chain = self.ledger(strand);
            let id = proof.tips()[i];
            let height = protocol::label(proof.heights()[i]);
            if proof.discarded[i] || chain.block_id(height) == Some(id) {
                continue;
            }
            if !chain.recognizes_past(&id) {
                return;
            }
            proof.discarded[i] = true;
        }
        self.checkpoint = Some(proof);
    }
}

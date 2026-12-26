//! Optional evidence of SHA-256d checkpoint work over eight XAD tips.
//!
//! The receipt authenticates a guest computation. Only independent XAD
//! validation establishes which masters, transactions and work are valid.
#[cfg_attr(not(feature = "zerosync-prover"), allow(dead_code))]
mod protocol;
#[cfg(feature = "zerosync-prover")]
mod prover;
#[cfg(feature = "zerosync-prover")]
pub use prover::{ProvingReport, ProvingRequest};

use crate::codec::{Decode, Reader};
use crate::node::Node;
use crate::protocol::{GENESIS_BLOCKS, STRANDS};
use crate::{Error, Hash, Result, require};
use bincode::Options;
use protocol::{JOURNAL_LEN, State};
use risc0_zkvm::{Digest, InnerReceipt, Receipt, ReceiptClaim, SuccinctReceipt, digest};

const MAGIC: &[u8; 8] = b"XADpkt01";
const ENVELOPE: usize = 16;
pub const MAX_PACKET_BYTES: usize = ENVELOPE + (1 << 20);
const IMAGE: Digest = digest!("d78ef523b5fba00f9a840c4b940d901c7225520b5ee7ff07bf53aba9e329c470");
const _: () =
    assert!(STRANDS == protocol::STRANDS && crate::protocol::MAX_HEIGHT == protocol::MAX_HEIGHT);

fn genesis() -> State {
    State::genesis(GENESIS_BLOCKS.map(|g| g.id()))
}

/// A fully verified checkpoint packet. The sender's bytes are never
/// interpreted as an XAD snapshot, a balance, or a cumulative work score.
pub struct Checkpoint {
    state: State,
    wire: Box<[u8]>,
}

impl Checkpoint {
    /// Verify the proof independently of any node. Network admission also
    /// checks every claimed height and ID against the receiver's ledgers.
    pub fn verify(wire: &[u8]) -> Result<Self> {
        let (state, _) = verify_packet(wire)?;
        Ok(Self {
            state,
            wire: wire.into(),
        })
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

    pub fn is_current(&self, node: &Node) -> bool {
        self.tips() == &node.tips() && self.heights() == &node.history.heights()
    }

    fn retained_by(&self, node: &Node) -> bool {
        node.history.matches_checkpoint(self.heights(), self.tips())
    }

    /// An announcement can be skipped on positions alone. Admission also
    /// requires the proof, exact IDs and dependencies in local history.
    pub(crate) fn advances(&self, prior: &Self) -> bool {
        self.heights() != prior.heights()
            && self
                .heights()
                .iter()
                .zip(prior.heights())
                .all(|(a, b)| a >= b)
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
    let journal = input.take(JOURNAL_LEN)?;
    let (image, state) = State::read(journal).map_err(|_| Error("invalid ZeroSync journal"))?;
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
        self.checkpoint.as_ref()
    }

    /// Verify before replacing anything. A duplicate, earlier or incomparable
    /// view cannot evict the node's current evidence.
    pub fn import_zerosync(&mut self, wire: &[u8]) -> Result<bool> {
        self.ensure_running()?;
        let next = Checkpoint::verify(wire)?;
        require(
            next.retained_by(self),
            "ZeroSync tips outside local history",
        )?;
        if self.zerosync().is_some_and(|prior| !next.advances(prior)) {
            return Ok(false);
        }
        self.checkpoint = Some(next);
        Ok(true)
    }

    pub(crate) fn retain_zerosync(&mut self) {
        if self
            .zerosync()
            .is_some_and(|proof| !proof.retained_by(self))
        {
            self.checkpoint = None;
        }
    }
}

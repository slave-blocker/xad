//! Test-only overlays on the imported old-only receipt experiment.
use super::*;
use crate::{
    block::Slave,
    ledger::PoolLedger,
    pool::MasterPool,
    protocol::subsidy,
    ticket::{Ticket, Tips},
};
#[path = "chain.rs"]
mod chain;
#[path = "pads.rs"]
mod pads;
#[path = "settle.rs"]
mod settle;

use chain::BoundTicket;
use pads::{Enrollment, Masked, Participant, Roster};

const LINK_BITS: u8 = 8; // A small local test target, independent of network work.
const RADIUS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Release {
    Complete = 0,  // A prior key roster. Shares in the first payment.
    Portable = 2,  // After a first verified ticket, reusable only for the same ordered batch.
    Reply = 1,     // Fresh public keys accompany payments. Needs one later message.
    Overlap = 5,   // Independent spend rings with bounded overlap.
    Separate = 4,  // Membership independent of the spent output.
    Directory = 3, // One submission using a complete public set of old outputs.
}

fn policy(epoch: Hash, when: Release) -> Hash {
    hash(
        b"lab/horizon/policy/v1",
        &[&epoch, &[when as u8, RADIUS as u8, LINK_BITS]],
    )
}
#[path = "bench.rs"]
mod bench;
#[path = "directory.rs"]
mod directory;
#[path = "periods.rs"]
mod periods;
#[path = "receiver.rs"]
mod receiver;

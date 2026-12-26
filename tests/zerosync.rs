//! Exercise the node with real RandomX development blocks and succinct seals.
#![cfg(all(feature = "zerosync", not(feature = "paid-checkpoints")))]
#![forbid(unsafe_code)]

#[path = "zerosync/fixture.rs"]
mod fixture;

use fixture::{NOW, blocks, replay};
use sha2_09::{Digest, Sha256};
use xad::codec::Encode;
use xad::network::Network;
use xad::node::Node;
use xad::protocol::{GENESIS_BLOCKS, Strand};
use xad::ticket::RandomX;
use xad::zerosync::{Checkpoint, MAX_PACKET_BYTES};
use xad::{Error, Hash, Result};

const FIRST: &[u8] = include_bytes!("zerosync/first.packet");
const SECOND: &[u8] = include_bytes!("zerosync/second.packet");
const HEADER: usize = 16 + 128;
const VIEW: usize = HEADER + 84;
const COUNT: usize = 16 + 72;

fn double_sha(bytes: &[u8]) -> Hash {
    Sha256::digest(&Sha256::digest(bytes)).into()
}

#[test]
fn independent_header_and_eight_strand_fingerprints() -> Result<()> {
    let mut network = b"XADroot2".to_vec();
    for genesis in GENESIS_BLOCKS {
        network.extend_from_slice(&genesis.id());
    }
    let network = double_sha(&network);
    let mut previous = network;
    for (wire, count, heights) in [
        (FIRST, 1, [1, 0, 0, 3, 1, 0, 2, 1]),
        (SECOND, 2, [1, 1, 1, 4, 3, 1, 2, 2]),
    ] {
        let proof = Checkpoint::verify(wire)?;
        assert_eq!(proof.as_bytes(), wire);
        assert_eq!(proof.checkpoints(), count);
        assert_eq!(*proof.heights(), heights);
        let header = &wire[HEADER..VIEW];
        assert_eq!(&header[..4], b"XAD2");
        assert_eq!(header[4..36], previous);
        let mut bytes = b"XADview2".to_vec();
        bytes.extend_from_slice(&network);
        let anchors = GENESIS_BLOCKS.map(|g| g.id());
        assert_eq!(*proof.anchors(), anchors);
        for ((height, tip), anchor) in heights.iter().zip(proof.tips()).zip(anchors) {
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(tip);
            bytes.extend_from_slice(&anchor);
        }
        assert_eq!(header[36..68], double_sha(&bytes));
        assert_eq!(header[76..80], 20u32.to_le_bytes());
        assert_eq!(proof.difficulty_bits(), 20);
        assert_eq!(proof.next_difficulty_bits(), 20);
        let mut work = [0; 40];
        work[32..].copy_from_slice(&(count << 20).to_be_bytes());
        assert_eq!(proof.chainwork(), &work);
        previous = double_sha(header);
        assert_eq!(previous, proof.id());
        assert_eq!(previous[30..], [0, 0]);
        assert!(previous[29] <= 0x0f);
    }
    Ok(())
}

#[test]
fn rejects_partial_unsealed_oversize_and_noncanonical_packets() {
    for size in [0, 7, 8, 12, 16, VIEW, VIEW + 576, SECOND.len() - 1] {
        assert!(Checkpoint::verify(&SECOND[..size]).is_err());
    }
    for offset in [0, 8, 12, 16, 24, 56] {
        let mut wire = SECOND.to_vec();
        wire[offset] ^= 1;
        assert!(Checkpoint::verify(&wire).is_err());
    }
    let mut wire = SECOND.to_vec();
    wire.push(0);
    assert!(Checkpoint::verify(&wire).is_err());
    let length = (wire.len() - 16) as u32;
    wire[8..12].copy_from_slice(&length.to_le_bytes());
    assert!(Checkpoint::verify(&wire).is_err());
    wire.resize(MAX_PACKET_BYTES + 1, 0);
    assert!(Checkpoint::verify(&wire).is_err());
}

#[test]
fn the_receipt_binds_the_count_header_and_every_position() {
    for count in [0u64, 1, 2_000_000] {
        let mut wire = SECOND.to_vec();
        wire[COUNT..COUNT + 8].copy_from_slice(&count.to_le_bytes());
        assert!(Checkpoint::verify(&wire).is_err());
    }
    for offset in [0, 4, 36, 68, 72, 76, 80]
        .map(|n| HEADER + n)
        .into_iter()
        .chain([16 + 80, 16 + 119, 16 + 120])
        .chain((0..8).flat_map(|i| [VIEW + 72 * i, VIEW + 72 * i + 8, VIEW + 72 * i + 40]))
        .chain([SECOND.len() / 2, SECOND.len() - 1])
    {
        let mut wire = SECOND.to_vec();
        wire[offset] ^= 1;
        assert!(
            Checkpoint::verify(&wire).is_err(),
            "modified offset {offset}"
        );
    }
    let mut wire = SECOND.to_vec();
    wire[16..VIEW + 576].copy_from_slice(&FIRST[16..VIEW + 576]);
    assert!(Checkpoint::verify(&wire).is_err());
}

#[test]
fn native_sync_recognizes_prefix_then_recursive_receipt() -> Result<()> {
    let mut verifier = RandomX::new()?;
    let mut source = Node::new();
    let mut first = blocks()?;
    let rest = first.split_off(8);
    replay(&mut source, &mut verifier, first)?;
    assert!(source.import_zerosync(FIRST)?);
    let mut net = Network::default();
    net.add(1, source)?;
    net.add(2, Node::new())?;
    assert_eq!(net.fetch_zerosync(2, 1), Err(Error("unconnected peer")));
    assert!(net.receive_zerosync(2, 1, FIRST).is_err());
    net.connect(1, 2)?;
    assert_eq!(
        net.fetch_zerosync(2, 1),
        Err(Error("ZeroSync tips outside local history"))
    );
    assert_eq!(net.node(2)?.retained_work()?, 0);
    assert!(net.node(2)?.zerosync().is_none());
    assert!(net.synchronize_all(2, 1, &mut verifier, NOW)?);
    assert!(net.node(2)?.zerosync().unwrap().is_current(net.node(2)?));
    assert!(!net.fetch_zerosync(2, 1)?);
    replay(net.node_mut(1)?, &mut verifier, rest)?;
    assert!(!net.node(1)?.zerosync().unwrap().is_current(net.node(1)?));
    assert!(net.node_mut(1)?.import_zerosync(SECOND)?);
    net.add(3, Node::new())?;
    net.connect(3, 2)?;
    net.connect(3, 1)?;
    assert_eq!(net.heaviest_zerosync_peer(3)?, Some(1));
    assert_eq!(net.heaviest_zerosync_peer(1)?, None);
    assert_eq!(net.relay_zerosync(1)?, 0);
    assert!(net.node(3)?.zerosync().is_none());
    // The second node only has the older receipt. No new packet is due
    // when the first node polls it, even though their receipt IDs differ.
    assert!(!net.fetch_zerosync(1, 2)?);
    assert!(net.fetch_zerosync(2, 1).is_err());
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), FIRST);
    assert!(net.synchronize(2, 1, Strand::new(4)?, &mut verifier, NOW)?);
    assert_eq!(net.node(2)?.tips(), net.node(1)?.tips());
    assert_eq!(net.node(2)?.retained_work()?, 15);
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), SECOND);
    assert!(!net.receive_zerosync(2, 1, FIRST)?);
    assert!(!net.receive_zerosync(2, 1, SECOND)?);
    let mut wrong = SECOND.to_vec();
    wrong[COUNT] = 1;
    assert!(net.receive_zerosync(2, 1, &wrong).is_err());
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), SECOND);
    assert_eq!(net.node(2)?.retained_work()?, 15);
    Ok(())
}

#[test]
fn a_delayed_proof_can_arrive_without_changing_a_single_block() -> Result<()> {
    let mut verifier = RandomX::new()?;
    let mut source = Node::new();
    replay(&mut source, &mut verifier, blocks()?)?;
    let mut net = Network::default();
    net.add(1, source)?;
    net.add(2, Node::new())?;
    net.connect(1, 2)?;
    assert!(net.synchronize_all(2, 1, &mut verifier, NOW)?);
    assert!(net.node(2)?.zerosync().is_none());
    net.add(3, Node::new())?;
    net.connect(2, 3)?;
    assert!(net.synchronize_all(3, 2, &mut verifier, NOW)?);
    let mut before = Vec::new();
    let pins = net.node(2)?.snapshot(&mut before)?;
    assert!(net.node_mut(1)?.import_zerosync(FIRST)?);
    assert!(!net.synchronize_all(2, 1, &mut verifier, NOW)?);
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), FIRST);
    assert!(net.node_mut(1)?.import_zerosync(SECOND)?);
    assert!(!net.synchronize(2, 1, Strand::new(0)?, &mut verifier, NOW)?);
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), SECOND);
    assert_eq!(net.node(3)?.zerosync().unwrap().as_bytes(), SECOND);
    assert_eq!(net.relay_zerosync(1)?, 0);
    let mut after = Vec::new();
    let after_pins = net.node(2)?.snapshot(&mut after)?;
    assert_eq!(pins.bytes(), after_pins.bytes());
    assert_eq!(before, after);
    let mut restored = Node::restore(&mut after.as_slice(), &pins, &mut verifier, NOW)?;
    assert!(restored.zerosync().is_none());
    assert!(restored.import_zerosync(SECOND)?);
    assert!(restored.zerosync().unwrap().is_current(&restored));
    Ok(())
}

#[test]
fn a_receipt_cannot_override_the_receivers_native_time_check() -> Result<()> {
    let mut verifier = RandomX::new()?;
    let mut source = Node::new();
    replay(&mut source, &mut verifier, blocks()?.into_iter().take(8))?;
    assert!(source.import_zerosync(FIRST)?);
    let mut net = Network::default();
    net.add(1, source)?;
    net.add(2, Node::new())?;
    net.connect(1, 2)?;
    // The sample masters date from late 2023. A receiver whose clock
    // predates the blocks must reject them despite a valid receipt.
    let early = 1_600_000_000;
    assert_eq!(
        net.synchronize_all(2, 1, &mut verifier, early),
        Err(Error("block too far in future"))
    );
    assert_eq!(net.node(2)?.retained_work()?, 0);
    assert!(net.node(2)?.zerosync().is_none());
    assert!(net.synchronize_all(2, 1, &mut verifier, NOW)?);
    assert_eq!(net.node(2)?.zerosync().unwrap().as_bytes(), FIRST);
    Ok(())
}

#[test]
fn winning_native_branch_invalidates_a_displaced_receipt() -> Result<()> {
    let mut verifier = RandomX::new()?;
    let mut source = Node::new();
    replay(&mut source, &mut verifier, blocks()?.into_iter().take(8))?;
    assert!(source.import_zerosync(FIRST)?);
    let mut other = Node::new();
    let fork = fixture::decode(include_bytes!("zerosync/fork.xadref"), 2)?;
    replay(&mut other, &mut verifier, fork)?;
    let mut net = Network::default();
    net.add(1, source)?;
    net.add(2, other)?;
    net.connect(1, 2)?;
    // Seven compatible masters survive. Strand 4 changes at the very
    // same height, and its new child on strand 2 supplies the extra work.
    assert!(net.synchronize_all(1, 2, &mut verifier, NOW)?);
    assert_eq!(net.node(1)?.retained_work()?, 9);
    assert_eq!(net.node(1)?.ledger(Strand::new(4)?).height(), 1);
    assert!(net.node(1)?.zerosync().is_none());
    assert!(net.node_mut(1)?.import_zerosync(FIRST).is_err());
    Ok(())
}

#[cfg(feature = "zerosync-prover")]
#[test]
fn no_prover_job_for_genesis_or_an_unchanged_view() -> Result<()> {
    let mut node = Node::new();
    assert!(node.zerosync_request().is_err());
    let mut verifier = RandomX::new()?;
    let mut prefix = blocks()?;
    let rest = prefix.split_off(8);
    replay(&mut node, &mut verifier, prefix)?;
    let request = node.zerosync_request()?;
    assert!(node.import_zerosync(FIRST)?);
    assert!(node.zerosync_request().is_err());
    replay(&mut node, &mut verifier, rest)?;
    assert!(node.zerosync_request().is_ok());
    // An outstanding request owns its data and does not lock the node.
    drop(request);
    Ok(())
}

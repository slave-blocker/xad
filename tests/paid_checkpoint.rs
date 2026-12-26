#![cfg(feature = "paid-checkpoints")]

use rand_core::OsRng;
use xad::block::Block;
use xad::codec::{Decode, Encode};
use xad::network::Network;
use xad::node::Node;
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;
use xad::zerosync::Checkpoint;
use xad::{Error, Result};

const FIRST: &[u8] = include_bytes!("paid/first.block");
const NEXT: &[u8] = include_bytes!("paid/next.packet");
const NOW: u64 = 1_800_000_000;

fn mine(node: &Node, rx: &mut RandomX, time: u64, miner: &Wallet) -> Result<Block> {
    let mut candidate = Candidate::new(node.tips(), &mut OsRng);
    candidate.bind_checkpoint(node)?;
    let solution = candidate
        .attempt(0, &node.difficulties()?, rx)
        .map_err(|_| Error("no ticket"))?;
    node.assemble(solution, time, miner.address())
}

#[test]
fn the_proof_binds_the_payee_and_the_ticket_binds_its_checkpoint() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    assert!(
        Candidate::new(node.tips(), &mut OsRng)
            .bind_checkpoint(&node)
            .is_err()
    );
    let solution = Candidate::new(node.tips(), &mut OsRng)
        .attempt(0, &node.difficulties()?, &mut rx)
        .map_err(|_| Error("no ticket"))?;
    assert!(
        node.assemble(solution, NOW, Wallet::new().address())
            .is_err()
    );
    let mut altered = FIRST.to_vec();
    altered[1 + 8 + 8 + 8 * 32] ^= 1;
    let bad = Block::from_bytes(&altered)?;
    assert!(node.accept(bad, &mut rx, NOW).is_err());
    assert_eq!(node.retained_work()?, 0);
    let mut wrong_lag = FIRST.to_vec();
    wrong_lag[1 + 8 + 8 + 8 * 32 + 32] = 1;
    assert_eq!(
        node.accept(Block::from_bytes(&wrong_lag)?, &mut rx, NOW),
        Err(Error("wrong checkpoint lag"))
    );
    let first = Block::from_bytes(FIRST)?;
    assert_eq!(first.bytes(), FIRST);
    let first_id = first.master().checkpoint_id();
    let first_strand = first.strand();
    node.accept(first, &mut rx, NOW)?;
    assert_eq!(node.paid_terms()?, (1, 7));
    let chain = node.ledger(first_strand);
    let replay = chain.replay()?;
    assert!(replay.verify(chain.replay_anchor(), NOW, &mut rx).is_err());
    let checked = replay.verify_against(chain.replay_anchor(), NOW, &mut rx, &node)?;
    assert_eq!(checked.tip(), chain.tip());
    let before = node.zerosync().unwrap();
    assert_eq!(before.id(), first_id);
    assert_eq!(before.checkpoints(), 1);
    let mut changed = NEXT.to_vec();
    changed[16 + 788..16 + 788 + 152].copy_from_slice(&before.beneficiary().bytes());
    assert!(Checkpoint::verify(&changed).is_err());
    let next = Checkpoint::verify(NEXT)?;
    assert_eq!(NEXT[16 + 128 + 4..16 + 128 + 36], first_id);
    assert!(next.chainwork() > before.chainwork());
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (0, 8));
    let miner = Wallet::new();
    let block = mine(&node, &mut rx, NOW + 120, &miner)?;
    let strand = block.strand();
    assert_eq!(block.master().checkpoint_id(), next.id());
    assert_eq!(block.master().checkpoint_lag(), 0);
    node.accept(Block::from_bytes(&block.bytes())?, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 132000);
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let restored = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, NOW + 120)?;
    assert_eq!(restored.tips(), node.tips());
    assert_eq!(restored.mining_checkpoint()?.id(), next.id());
    assert_eq!(restored.paid_terms()?, node.paid_terms()?);
    Ok(())
}

#[test]
fn only_checked_advances_earn_relay_credit() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut net = Network::default();
    net.add(0, Node::new())?;
    net.add(1, Node::new())?;
    net.connect(0, 1)?;
    assert!(net.receive_zerosync(1, 0, NEXT).is_err());
    assert_eq!(net.checkpoint_service(1, 0), (0, 0));
    net.node_mut(0)?
        .accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    assert!(net.synchronize_all(1, 0, &mut rx, NOW)?);
    assert_eq!(net.checkpoint_service(1, 0), (1, 0));
    net.tick(5000)?;
    assert!(net.node_mut(0)?.import_zerosync(NEXT)?);
    assert!(net.fetch_zerosync(1, 0)?);
    assert!(!net.receive_zerosync(1, 0, NEXT)?);
    assert_eq!(net.checkpoint_service(1, 0), (2, 5000));
    assert_eq!(net.checkpoint_service(0, 1), (0, 0));
    net.disconnect(1, 0)?;
    assert_eq!(net.checkpoint_service(1, 0), (0, 0));
    Ok(())
}

#[test]
fn twenty_masters_require_an_extension_and_reuse_omits_the_seal() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let first = Block::from_bytes(FIRST)?;
    let first_index = first.strand().index();
    node.accept(first, &mut rx, NOW)?;
    let miner = Wallet::new();
    let mut seen = [false; 8];
    seen[first_index] = true;
    for lag in 1..20 {
        let (actual, slots) = node.paid_terms()?;
        assert_eq!(actual, lag);
        let time = NOW + u64::from(lag) * 120;
        let block = mine(&node, &mut rx, time, &miner)?;
        let strand = block.strand();
        let i = strand.index();
        assert_eq!(block.bytes().len() < 10_000, seen[i]);
        seen[i] = true;
        let before = miner.balance(node.ledger(strand))?.total;
        node.accept(Block::from_bytes(&block.bytes())?, &mut rx, time)?;
        let earned = miner.balance(node.ledger(strand))?.total - before;
        assert_eq!(earned, (16 - slots as u128) * 16500);
    }
    assert_eq!(node.paid_terms(), Err(Error("checkpoint expired")));
    assert!(
        Candidate::new(node.tips(), &mut OsRng)
            .bind_checkpoint(&node)
            .is_err()
    );
    // The successor covers one of those 20 masters, leaving 19 uncovered.
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (19, 1));
    Ok(())
}

#[test]
fn later_receipt_arrival_does_not_change_a_valid_tickets_payout() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    node.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    let miner = Wallet::new();
    let pending = mine(&node, &mut rx, NOW + 120, &miner)?;
    let strand = pending.strand();
    assert_eq!(pending.master().checkpoint_lag(), 1);
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (0, 8));
    node.accept(pending, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 9 * 16500);
    assert_eq!(node.paid_terms()?, (1, 7));
    Ok(())
}

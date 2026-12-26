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
const SECOND: &[u8] = include_bytes!("paid/second.block");
const WIDER: &[u8] = include_bytes!("paid/wider.packet");
const NOW: u64 = 1_800_000_000;

fn mine_on(
    node: &Node,
    rx: &mut RandomX,
    time: u64,
    miner: &Wallet,
    target: Option<usize>,
    bind: bool,
) -> Result<Block> {
    for _ in 0..512 {
        let mut candidate = Candidate::new(node.tips(), &mut OsRng);
        if bind {
            candidate.bind_checkpoint(node)?;
        }
        if let Ok(solution) = candidate.attempt(0, &node.difficulties()?, rx)
            && target.is_none_or(|s| solution.strand().index() == s)
        {
            return node.assemble(solution, time, miner.address());
        }
    }
    Err(Error("no development ticket"))
}

fn mine(node: &Node, rx: &mut RandomX, time: u64, miner: &Wallet) -> Result<Block> {
    mine_on(node, rx, time, miner, None, true)
}

#[test]
fn randomx_alone_mines_with_or_without_a_cached_receipt() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut node = Node::new();
    let first = mine(&node, &mut rx, NOW, &miner)?;
    let strand = first.strand();
    assert_eq!(first.master().checkpoint_id(), [0; 32]);
    assert_eq!(first.master().prover_reward(), 0);
    node.accept(Block::from_bytes(&first.bytes())?, &mut rx, NOW)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert_eq!(node.ledger(strand).audit_supply()?.issued, 264000);
    assert!(node.zerosync().is_none());
    let mut node = Node::new();
    node.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    assert!(node.import_zerosync(NEXT)?);
    let next = mine_on(&node, &mut rx, NOW + 120, &miner, Some(1), false)?;
    assert_eq!(next.master().checkpoint_id(), [0; 32]);
    node.accept(next, &mut rx, NOW + 120)?;
    assert_eq!(node.paid_terms()?, (1, 1));
    Ok(())
}

#[test]
fn the_proof_binds_the_payee_and_the_ticket_binds_its_checkpoint() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let mut altered = FIRST.to_vec();
    altered[1 + 8 + 8 + 8 * 32] ^= 1;
    let bad = Block::from_bytes(&altered)?;
    assert!(node.accept(bad, &mut rx, NOW).is_err());
    assert_eq!(node.retained_work()?, 0);
    let mut wrong_count = FIRST.to_vec();
    wrong_count[1 + 8 + 8 + 8 * 32 + 32] = 1;
    assert!(
        node.accept(Block::from_bytes(&wrong_count)?, &mut rx, NOW)
            .is_err()
    );
    let first = Block::from_bytes(FIRST)?;
    assert_eq!(first.bytes(), FIRST);
    let first_id = first.master().checkpoint_id();
    let first_strand = first.strand();
    node.accept(first, &mut rx, NOW)?;
    assert_eq!(node.paid_terms()?, (0, 0));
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
    assert_eq!(node.paid_terms()?, (1, 1));
    let miner = Wallet::new();
    let block = mine_on(
        &node,
        &mut rx,
        NOW + 120,
        &miner,
        Some(next.paying_strand().index()),
        true,
    )?;
    assert_eq!(block.master().prover_reward(), 1);
    assert_eq!(block.master().reward(), 264000);
    assert_eq!(block.master().reward_amount(16), Some(1));
    let strand = block.strand();
    assert_eq!(block.master().checkpoint_id(), next.id());
    assert_eq!(block.master().checkpoint_coverage(), 1);
    node.accept(Block::from_bytes(&block.bytes())?, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert!(miner.scan_for_scammers(node.ledger(strand))?.is_none());
    assert_eq!(node.ledger(strand).audit_supply()?.issued, 264001);
    assert_eq!(node.paid_terms()?, (0, 0));
    node.set_slave_window(strand, 0)?;
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let restored = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, NOW + 120)?;
    assert_eq!(restored.tips(), node.tips());
    assert_eq!(restored.mining_checkpoint()?.id(), next.id());
    assert_eq!(restored.paid_terms()?, node.paid_terms()?);
    Ok(())
}

#[test]
fn fresh_zerosync_requires_settlement_and_checks_the_native_tail_atomically() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut net = Network::default();
    let miner = Wallet::new();
    let mut pending = Node::new();
    pending.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    pending.accept(Block::from_bytes(SECOND)?, &mut rx, NOW + 120)?;
    assert!(pending.import_zerosync(WIDER)?);
    assert_eq!(pending.settled_checkpoint().unwrap().checkpoints(), 1);
    net.add(1, pending)?;

    let mut settled = Node::new();
    let first = Block::from_bytes(FIRST)?;
    let strand = first.strand();
    settled.accept(first, &mut rx, NOW)?;
    assert!(settled.import_zerosync(NEXT)?);
    let proof = Checkpoint::verify(NEXT)?;
    let payer = proof.paying_strand();
    let payment = mine_on(
        &settled,
        &mut rx,
        NOW + 120,
        &miner,
        Some(payer.index()),
        true,
    )?;
    settled.accept(payment.clone(), &mut rx, NOW + 120)?;
    let later = NOW + 7_500;
    let tail = mine_on(&settled, &mut rx, later, &miner, Some(2), false)?;
    settled.accept(tail, &mut rx, later)?;
    net.add(2, settled)?;

    let mut fresh = Node::new();
    fresh.set_slave_window(strand, 0)?;
    let genesis = fresh.tips();
    net.add(0, fresh)?;
    net.connect(0, 1)?;
    net.connect(0, 2)?;
    // The wider pending offer wins ordinary relay ranking, but cannot
    // supersede a settled anchor even when that source fails replay.
    assert_eq!(net.heaviest_zerosync_peer(0)?, Some(1));
    assert_eq!(
        net.synchronize_zerosync(0, &mut rx, NOW),
        Err(Error("block too far in future"))
    );
    assert_eq!(net.node(0)?.tips(), genesis);
    assert!(net.node(0)?.zerosync().is_none());
    assert_eq!(net.checkpoint_service(0, 2), (0, 0));

    assert_eq!(net.synchronize_zerosync(0, &mut rx, later)?, Some(2));
    let local = net.node(0)?;
    assert_eq!(local.tips(), net.node(2)?.tips());
    assert_eq!(local.retained_work()?, net.node(2)?.retained_work()?);
    assert_eq!(local.ledger(strand).slave_window(), 0);
    assert_eq!(local.ledger(payer).audit_supply()?.issued, 264001);
    assert_eq!(local.mining_checkpoint()?.id(), proof.id());
    assert_eq!(net.checkpoint_service(0, 2), (1, 0));
    assert_eq!(net.synchronize_zerosync(0, &mut rx, later)?, None);

    // At the earlier local time another supplier can still provide the
    // same settlement without the future-dated tail.
    let mut alternate = Node::new();
    alternate.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    alternate.accept(payment, &mut rx, NOW + 120)?;
    net.add(3, alternate)?;
    net.add(4, Node::new())?;
    net.connect(4, 2)?;
    net.connect(4, 3)?;
    assert_eq!(net.synchronize_zerosync(4, &mut rx, NOW)?, Some(3));
    assert_eq!(net.node(4)?.tips(), net.node(3)?.tips());
    assert_eq!(net.checkpoint_service(4, 2), (0, 0));
    assert_eq!(net.checkpoint_service(4, 3), (1, 0));
    assert!(net.synchronize_all(4, 2, &mut rx, later)?);
    assert_eq!(net.node(4)?.tips(), net.node(2)?.tips());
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
fn stale_references_continue_past_twenty_and_omit_repeated_seals() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let first = Block::from_bytes(FIRST)?;
    let first_index = first.strand().index();
    node.accept(first, &mut rx, NOW)?;
    let miner = Wallet::new();
    let mut seen = [false; 8];
    seen[first_index] = true;
    for height in 1u64..=22 {
        let (actual, bonus) = node.paid_terms()?;
        assert_eq!(bonus, 0);
        assert_eq!(actual, 0);
        let time = NOW + height * 120;
        let block = mine(&node, &mut rx, time, &miner)?;
        let strand = block.strand();
        let i = strand.index();
        assert_eq!(block.bytes().len() < 10_000, seen[i]);
        seen[i] = true;
        let before = miner.balance(node.ledger(strand))?.total;
        node.accept(Block::from_bytes(&block.bytes())?, &mut rx, time)?;
        let earned = miner.balance(node.ledger(strand))?.total - before;
        assert_eq!(earned, 264000);
    }
    assert_eq!(node.paid_terms()?, (0, 0));
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (1, 1));
    let block = mine_on(&node, &mut rx, NOW + 23 * 120, &miner, Some(1), true)?;
    assert_eq!(block.master().prover_reward(), 1);
    node.accept(block, &mut rx, NOW + 23 * 120)?;
    assert_eq!(node.paid_terms()?, (0, 0));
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
    assert_eq!(pending.master().checkpoint_coverage(), 0);
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (1, 1));
    node.accept(pending, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert_eq!(node.paid_terms()?, (1, 1));
    Ok(())
}

#[test]
fn parallel_references_pay_once_even_after_omission_and_restore() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut node = Node::new();
    node.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    assert!(node.import_zerosync(NEXT)?);
    // Eight tickets use exactly the same parent vector. Deliver the paying
    // strand last so arrival order cannot affect the allocation.
    let mut parallel = Vec::new();
    for index in [0, 2, 3, 4, 5, 6, 7, 1] {
        let block = mine_on(&node, &mut rx, NOW + 120, &miner, Some(index), true)?;
        assert_eq!(
            block.master().prover_reward(),
            if index == 1 { 1 } else { 0 }
        );
        parallel.push(block);
    }
    for block in parallel {
        if block.strand().index() == 1 {
            // Seven more masters arrived but this receipt still covers
            // exactly one new master relative to its proof parent.
            assert_eq!(node.paid_terms()?, (1, 1));
            assert_eq!(block.master().checkpoint_coverage(), 1);
            assert_eq!(block.master().prover_reward(), 1);
        }
        node.accept(Block::from_bytes(&block.bytes())?, &mut rx, NOW + 120)?;
    }
    let strand = Checkpoint::verify(NEXT)?.paying_strand();
    let skip = mine_on(&node, &mut rx, NOW + 240, &miner, Some(1), false)?;
    node.accept(skip, &mut rx, NOW + 240)?;
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let mut restored = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, NOW + 240)?;
    let again = mine_on(&restored, &mut rx, NOW + 360, &miner, Some(1), true)?;
    assert_eq!(again.master().prover_reward(), 0);
    restored.accept(again, &mut rx, NOW + 360)?;
    assert_eq!(restored.ledger(strand).audit_supply()?.prover_issued, 1);
    let mut issued = 0;
    for s in xad::protocol::Strand::all() {
        issued += restored.ledger(s).audit_supply()?.prover_issued;
    }
    assert_eq!(issued, 1);
    Ok(())
}

#[test]
fn delayed_claim_keeps_its_value_and_a_reorg_removes_the_payment() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut local = Node::new();
    let mut peer = Node::new();
    for n in [&mut local, &mut peer] {
        n.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
    }
    assert!(local.import_zerosync(NEXT)?);
    let delayed = mine_on(&local, &mut rx, NOW + 120, &miner, Some(2), true)?;
    local.accept(delayed, &mut rx, NOW + 120)?;
    let claim = mine_on(&local, &mut rx, NOW + 240, &miner, Some(1), true)?;
    let s = claim.strand();
    assert_eq!(claim.master().prover_reward(), 1);
    local.accept(claim, &mut rx, NOW + 240)?;
    assert_eq!(local.ledger(s).audit_supply()?.prover_issued, 1);
    for i in 1..=3 {
        let block = mine_on(&peer, &mut rx, NOW + 120 * i, &miner, Some(1), false)?;
        peer.accept(block, &mut rx, NOW + 120 * i)?;
    }
    let mut net = Network::default();
    net.add(0, local)?;
    net.add(1, peer)?;
    net.connect(0, 1)?;
    assert!(net.synchronize_all(0, 1, &mut rx, NOW + 360)?);
    assert_eq!(net.node(0)?.ledger(s).audit_supply()?.prover_issued, 0);
    Ok(())
}

#[test]
fn wider_sibling_wins_locally_until_a_paying_master_settles() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut net = Network::default();
    let narrow = Checkpoint::verify(NEXT)?;
    let wide = Checkpoint::verify(WIDER)?;
    assert_eq!(narrow.chainwork(), wide.chainwork());
    assert_eq!(narrow.checkpoints(), wide.checkpoints());
    assert_eq!(narrow.paying_strand(), wide.paying_strand());
    let payer = wide.paying_strand();
    for (peer, receipt, amount) in [(0, NEXT, 1), (1, WIDER, 2)] {
        let mut node = Node::new();
        node.accept(Block::from_bytes(FIRST)?, &mut rx, NOW)?;
        node.accept(Block::from_bytes(SECOND)?, &mut rx, NOW + 120)?;
        assert!(node.import_zerosync(receipt)?);
        assert_eq!(node.paid_terms()?, (amount, amount));
        net.add(peer, node)?;
    }
    net.connect(0, 1)?;
    let old_ticket = mine_on(
        net.node(0)?,
        &mut rx,
        NOW + 240,
        &miner,
        Some(payer.index()),
        true,
    )?;
    assert_eq!(net.heaviest_zerosync_peer(0)?, Some(1));
    assert_eq!(net.heaviest_zerosync_peer(1)?, None);
    assert_eq!(net.relay_zerosync(1)?, 1);
    assert_eq!(net.checkpoint_service(0, 1), (0, 0));
    for peer in [0, 1] {
        let node = net.node_mut(peer)?;
        assert!(!node.import_zerosync(NEXT)?);
        assert_eq!(node.mining_checkpoint()?.id(), wide.id());
        assert_eq!(node.paid_terms()?, (2, 2));
    }

    // One node receives the already signed narrow claim first. Preference
    // must not turn local receipt arrival order into a consensus rule.
    let a = net.node_mut(0)?;
    a.accept(old_ticket, &mut rx, NOW + 240)?;
    assert_eq!(a.ledger(payer).audit_supply()?.prover_issued, 1);
    assert!(!a.import_zerosync(WIDER)?);
    assert_eq!(a.mining_checkpoint()?.id(), narrow.id());
    assert_eq!(a.paid_terms()?, (0, 0));
    assert_eq!(net.heaviest_zerosync_peer(0)?, None);
    assert!(!net.fetch_zerosync(0, 1)?);

    // From the same parents a fresh ticket chooses the wider proof.
    let b = net.node_mut(1)?;
    let claim = mine_on(b, &mut rx, NOW + 240, &miner, Some(payer.index()), true)?;
    assert_eq!(claim.master().checkpoint_id(), wide.id());
    assert_eq!(claim.master().prover_reward(), 2);
    b.accept(claim, &mut rx, NOW + 240)?;
    assert_eq!(b.ledger(payer).audit_supply()?.prover_issued, 2);
    assert!(!b.import_zerosync(NEXT)?);
    assert_eq!(b.paid_terms()?, (0, 0));
    Ok(())
}

use super::DEFAULT_ZEROSYNC_WINDOW;
use crate::block::Block;
use crate::codec::Encode;
use crate::network::Network;
use crate::node::Node;
use crate::protocol::{HISTORY_LIMIT, MINER_SHARE, Strand};
use crate::ticket::{VerifyWork, test_solution_for};
use crate::transaction::WorkLevel;
use crate::wallet::Wallet;
use crate::zerosync::fixture::{self, NOW};
use crate::{Error, Hash, Result};
use std::collections::VecDeque;
use std::sync::Arc;

// Simulate the selected strand only. All master signatures, proof packets,
// payment witnesses, projections and checkpoint terms are checked normally.
struct Work(VecDeque<Strand>);
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        let mut digest = [0; 32];
        digest[31] = self.0.pop_front().unwrap().index() as u8;
        digest
    }
}

fn accept(node: &mut Node, block: Block, now: u64) -> Result<()> {
    let mut work = Work([block.strand()].into());
    node.accept_with(block, &mut work, now)
}

fn restore(node: &Node) -> Result<Node> {
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let mut work = Work(
        Strand::all()
            .into_iter()
            .flat_map(|s| node.ledger(s).masters().map(move |_| s))
            .collect(),
    );
    let restored = Node::restore_with(&mut bytes.as_slice(), &pins, &mut work, NOW + 100_000)?;
    assert!(work.0.is_empty());
    assert_eq!(restored.tips(), node.tips());
    Ok(restored)
}

fn batch() -> Result<Node> {
    let mut node = Node::new();
    for block in fixture::blocks()? {
        accept(&mut node, block, NOW)?;
    }
    Ok(node)
}

fn append(node: &mut Node, miner: &Wallet, s: Strand, bind: bool) -> Result<()> {
    let mut solution = test_solution_for(node.tips(), s);
    if bind {
        solution.candidate.bind_checkpoint(node)?;
    }
    let time = NOW + 120 * node.ledger(s).next_height();
    let block = node.assemble(solution, time, miner)?;
    accept(node, block, time)
}

#[test]
fn signed_first_use_requires_the_proof_and_reuse_forbids_it() -> Result<()> {
    let mut node = batch()?;
    let s = Strand::new(1)?;
    let miner = Wallet::new();
    for duplicate in [false, true] {
        let mut solution = test_solution_for(node.tips(), s);
        solution.candidate.bind_checkpoint(&node)?;
        solution.candidate.attach = duplicate;
        let packing =
            crate::block::Packing::for_ticket(node.ledger(s), solution.extra_bytes(), false);
        let time = NOW + 120 * node.ledger(s).next_height();
        let invalid = Block::assemble(
            solution,
            time,
            miner.address(),
            packing,
            &mut rand_core::OsRng,
        )?;
        let tips = node.tips();
        assert_eq!(
            accept(&mut node, invalid, time),
            Err(Error("missing or redundant checkpoint proof"))
        );
        assert_eq!(node.tips(), tips);
        append(&mut node, &miner, s, true)?;
    }
    assert!(
        node.ledger(s)
            .master(1)
            .unwrap()
            .checkpoint_slave_index()
            .is_some()
    );
    assert!(
        node.ledger(s)
            .master(2)
            .unwrap()
            .checkpoint_slave_index()
            .is_none()
    );
    Ok(())
}

#[test]
#[ignore = "advances one strand through six target days of signed masters"]
fn default_window_expires_at_exactly_4320_later_masters() -> Result<()> {
    let mut node = batch()?;
    let miner = Wallet::new();
    let s = Strand::new(1)?;
    let other = Strand::new(0)?;
    append(&mut node, &miner, s, true)?;
    let first = node.ledger(s).tip();
    assert!(node.import_zerosync(fixture::NEXT)?);
    append(&mut node, &miner, s, true)?;
    for _ in 3..=4320 {
        append(&mut node, &miner, s, false)?;
    }
    assert_eq!(node.ledger(s).height(), 4320);
    assert!(node.ledger(s).slave(1, 0).is_some());
    append(&mut node, &miner, s, false)?;
    assert!(node.ledger(s).slave(1, 0).is_none());
    assert!(node.ledger(s).slave(1, 1).is_some());
    assert!(node.ledger(s).slave(2, 0).is_some());
    assert!(node.ledger(other).slave(1, 0).is_some());
    assert_eq!(node.ledger(s).block_id(1), Some(first));
    assert_eq!(node.ledger(s).storage_stats().pruned_zerosync_slaves, 1);
    assert_eq!(node.settled_checkpoint().unwrap().checkpoints(), 2);
    assert_eq!(node.ledger(s).audit_supply()?.prover_issued, 20);
    Ok(())
}

#[test]
fn overdue_proof_is_released_and_recovered_only_from_a_matching_slave() -> Result<()> {
    let mut node = batch()?;
    let miner = Wallet::new();
    let s = Strand::new(1)?;
    node.set_zerosync_window(s, 0)?;
    append(&mut node, &miner, s, true)?;
    let old = node.ledger(s).block(1).unwrap();
    let weak = Arc::downgrade(old.receipt().unwrap());
    let packet_len = old.receipt().unwrap().as_bytes().len();
    let wire = old.slave(0).unwrap().bytes();
    append(&mut node, &miner, s, true)?;
    assert!(node.ledger(s).slave(1, 0).is_some());
    assert!(node.import_zerosync(fixture::NEXT)?);
    append(&mut node, &miner, s, true)?;
    assert!(node.ledger(s).slave(1, 0).is_none());
    let stats = node.ledger(s).storage_stats();
    assert_eq!(
        stats.original_bytes - stats.stored_bytes,
        (packet_len - crate::zerosync::Statement::SIZE) as u64
    );
    // Neither the repeated reference nor the payment trail kept the Arc.
    assert!(weak.upgrade().is_none());
    let mut branch = node.ledger(s).clone();
    branch.begin_branch(2, 4)?;
    assert!(
        branch
            .recover_live_receipts(|_, _| Err(Error("offline")))
            .is_err()
    );
    let wrong = node.ledger(s).slave(3, 0).unwrap();
    assert!(
        branch
            .recover_live_receipts(|_, _| Ok(wrong.clone()))
            .is_err()
    );
    assert!(branch.slave(1, 0).is_none());
    branch.recover_live_receipts(|master, index| master.decode_slave(index, &wire))?;
    assert_eq!(branch.active_checkpoint().unwrap().checkpoints(), 1);
    assert!(branch.slave(1, 0).is_some());
    assert_eq!(node.settled_checkpoint().unwrap().checkpoints(), 2);
    assert!(node.ledger(s).slave(1, 0).is_none());
    Ok(())
}

#[test]
fn a_sealed_parent_keeps_its_proof_after_supersession() -> Result<()> {
    let mut node = batch()?;
    let s = Strand::new(1)?;
    let miner = Wallet::new();
    append(&mut node, &miner, s, true)?;
    append(&mut node, &miner, s, true)?;
    // Model the pending seal at this prefix without constructing 16 months
    // of blocks. Its active receipt comes from the preceding master.
    let chain = node.history.ledger_mut(s);
    chain.pending = Some(Arc::new(crate::ledger::Boundary::capture(
        chain,
        chain.tip(),
    )));
    chain.set_zerosync_window(0)?;
    assert!(node.import_zerosync(fixture::NEXT)?);
    append(&mut node, &miner, s, true)?;
    let chain = node.history.ledger_mut(s);
    assert!(chain.slave(1, 0).is_some());
    assert!(chain.slave(3, 0).is_some());
    chain.pending = None;
    chain.set_zerosync_window(0)?;
    assert!(chain.slave(1, 0).is_none());
    Ok(())
}

#[test]
fn peer_reorganization_restores_a_pruned_active_receipt_on_the_common_prefix() -> Result<()> {
    let mut local = batch()?;
    let s = Strand::new(1)?;
    let miner = Wallet::new();
    local.set_zerosync_window(s, 0)?;
    append(&mut local, &miner, s, true)?;
    append(&mut local, &miner, s, true)?;
    let mut peer = Node::with_history(local.history.clone());
    assert!(local.import_zerosync(fixture::NEXT)?);
    append(&mut local, &miner, s, true)?;
    assert!(local.ledger(s).slave(1, 0).is_none());
    assert_eq!(local.ledger(s).audit_supply()?.prover_issued, 20);
    // Both replacement tickets inherit genesis from the common prefix.
    // Neither replacement body supplies that proof directly.
    append(&mut peer, &miner, s, true)?;
    append(&mut peer, &miner, s, true)?;
    let mut net = Network::default();
    net.add(0, local)?;
    net.add(1, peer)?;
    net.connect(0, 1)?;
    assert!(net.sync_all_with(0, 1, &mut Work([s, s].into()), NOW + 480)?);
    let adopted = net.node(0)?;
    assert_eq!(adopted.tips(), net.node(1)?.tips());
    assert_eq!(adopted.ledger(s).zerosync_window(), 0);
    assert_eq!(
        adopted
            .ledger(s)
            .slave(1, 0)
            .unwrap()
            .checkpoint()
            .unwrap()
            .checkpoints(),
        1
    );
    assert_eq!(adopted.settled_checkpoint().unwrap().checkpoints(), 1);
    assert_eq!(adopted.ledger(s).audit_supply()?.prover_issued, 0);
    Ok(())
}

#[test]
fn both_pruning_orders_preserve_payments_and_allow_separate_refills() -> Result<()> {
    let mut node = batch()?;
    let s = Strand::new(1)?;
    let mut sender = Wallet::new();
    let recipient = Wallet::new();
    let miner = Wallet::new();
    for i in 1..=60 {
        append(&mut node, if i == 1 { &sender } else { &miner }, s, false)?;
    }
    sender.set_work_level(WorkLevel::new(1)?);
    let amount = MINER_SHARE - 1;
    let tx = sender.send(node.ledger(s), recipient.address(), amount, 1)?;
    node.submit(tx, 0)?;
    append(&mut node, &miner, s, true)?;
    let mixed = node.ledger(s).block(61).unwrap();
    assert_eq!(mixed.master().checkpoint_slave_index(), Some(1));
    assert_eq!(mixed.transaction_count(), 2);
    assert_eq!(mixed.slave_count(), 3);
    let original = mixed.bytes();
    assert!(node.import_zerosync(fixture::NEXT)?);
    append(&mut node, &miner, s, true)?;
    let mut net = Network::default();
    for (peer, payments_first) in [(0, true), (1, false)] {
        let mut pruned = Node::with_history(node.history.clone());
        if payments_first {
            pruned.set_slave_window(s, 0)?;
        } else {
            pruned.set_zerosync_window(s, 0)?;
        }
        let pruned = restore(&pruned)?;
        let chain = pruned.ledger(s);
        assert_eq!(chain.slave(61, 0).is_none(), payments_first);
        assert_eq!(chain.slave(61, 1).is_some(), payments_first);
        assert!(chain.slave(61, 2).unwrap().coinbase().is_some());
        assert_eq!(
            recipient.scan_report(chain)?.pruned_masters,
            usize::from(payments_first)
        );
        assert_eq!(recipient.balance(chain)?.total, u128::from(amount));
        assert_eq!(chain.audit_supply()?.prover_issued, 20);
        let mut pruned = pruned;
        pruned.set_slave_window(s, 0)?;
        pruned.set_zerosync_window(s, 0)?;
        let mut pruned = restore(&pruned)?;
        assert_eq!(pruned.ledger(s).storage_stats().pruned_slaves, 2);
        if payments_first {
            pruned.set_slave_window(s, HISTORY_LIMIT)?;
        } else {
            pruned.set_zerosync_window(s, HISTORY_LIMIT)?;
        }
        net.add(peer, pruned)?;
    }
    net.add(2, node)?;
    for (peer, payment) in [(0, true), (1, false)] {
        assert!(net.refill(peer, s, 61).is_err());
        net.connect(peer, 2)?;
        net.refill(peer, s, 61)?;
        let chain = net.node(peer)?.ledger(s);
        assert_eq!(chain.slave(61, 0).is_some(), payment);
        assert_eq!(chain.slave(61, 1).is_none(), payment);
        assert!(chain.block(61).is_none());
        assert_eq!(chain.storage_stats().pruned_slaves, 1);
        assert_eq!(recipient.balance(chain)?.total, u128::from(amount));
        assert!(recipient.scan_for_scammers(chain)?.is_none());
        net.node_mut(peer)?.set_slave_window(s, HISTORY_LIMIT)?;
        net.node_mut(peer)?
            .set_zerosync_window(s, DEFAULT_ZEROSYNC_WINDOW)?;
        net.refill(peer, s, 61)?;
        let full = net.node(peer)?.ledger(s);
        assert!(full.block(61).unwrap().bytes() == original);
        assert_eq!(full.storage_stats().pruned_slaves, 0);
        assert_eq!(full.audit_supply()?.prover_issued, 20);
    }
    Ok(())
}

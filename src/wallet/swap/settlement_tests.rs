//! Use real transaction and slave bytes with simulated ticket hashes.
//! Run from genesis for snapshot replay and from synthetic cutoff seals
//! for settlements with pruned funding.
use super::*;
use crate::block::Block;
use crate::node::Node;
use crate::protocol::{REWARD_AGE, SPEND_AGE};
use crate::ticket::{VerifyWork, test_solution_for};

struct Work;

impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, ticket: &[u8]) -> Hash {
        let mut digest = [0; 32];
        // test_solution_for puts the strand number in the ticket nonce.
        digest[31] = ticket[ticket.len() - 8] & 7;
        digest
    }
}

fn mine(node: &mut Node, strand: Strand, miner: &Wallet, count: u64) -> Result<()> {
    for _ in 0..count {
        let now = node.ledger(strand).next_height() * 120;
        let ticket = test_solution_for(node.tips(), strand);
        let block = node.assemble(ticket, now, miner)?;
        node.accept_with(Block::from_bytes(&block.bytes())?, &mut Work, now)?;
    }
    Ok(())
}

fn confirm(node: &mut Node, miner: &Wallet, tx: Transaction) -> Result<()> {
    let strand = tx.strand();
    node.submit(Transaction::from_bytes(&tx.bytes())?, 0)?;
    node.tick(600_000);
    mine(node, strand, miner, 1)?;
    assert!(node.ledger(strand).validate_transaction(&tx).is_err());
    Ok(())
}

#[test]
fn swap_claims_and_refund_after_cut_with_pruned_funding() -> Result<()> {
    let mut node = Node::new();
    for s in [Strand::new(0)?, Strand::new(1)?] {
        *node.history.ledger_mut(s) =
            Ledger::test_parent_at_cut(s, HISTORY_LIMIT, 0, Default::default())?;
        node.set_slave_window(s, 0)?;
    }
    exercise_swap(node)
}

#[test]
fn swap_claims_and_refund_survive_full_and_pruned_restore() -> Result<()> {
    exercise_swap(Node::new())
}

fn restart(node: &Node) -> Result<Node> {
    let mut snapshot = Vec::new();
    let pins = node.snapshot(&mut snapshot)?;
    let restored = Node::restore_with(&mut snapshot.as_slice(), &pins, &mut Work, 20_000)?;
    assert_eq!(restored.tips(), node.tips());
    Ok(restored)
}

fn exercise_swap(mut node: Node) -> Result<()> {
    let (a, b) = (Strand::new(0)?, Strand::new(1)?);
    let mut alice = Wallet::new();
    let mut bob = Wallet::new();
    let from_genesis = node.ledger(a).height() == 0;
    mine(&mut node, a, &alice, REWARD_AGE)?;
    mine(&mut node, b, &bob, REWARD_AGE)?;
    let leg = |s, amount, delay| Leg {
        strand: s,
        scale: node.ledger(s).next_scale(),
        amount,
        refund_at: node.ledger(s).next_height() + delay,
    };
    // The first strand advances alone while the first lock matures.
    // Preserve the full relative margin when Bob funds the second leg.
    let short = SPEND_AGE + SWAP_MARGIN;
    let long = short + SPEND_AGE + SWAP_MARGIN;
    let offer = alice.offer_swap(
        bob.address(),
        leg(a, 200, long),
        leg(b, 150, short),
        node.ledger(a),
        node.ledger(b),
    )?;
    let id = offer.id();
    bob.accept_swap(offer, node.ledger(a), node.ledger(b))?;
    let first = alice.fund_swap(id, node.ledger(a), node.ledger(b), 1)?;
    confirm(&mut node, &alice, first)?;
    assert_eq!(
        node.ledger(a).block(node.ledger(a).height()).is_some(),
        from_genesis
    );
    let mut timeout = Node::with_history(node.history.clone());

    mine(&mut node, a, &alice, SPEND_AGE - 1)?;
    let second = bob.fund_swap(id, node.ledger(a), node.ledger(b), 1)?;
    confirm(&mut node, &bob, second)?;
    mine(&mut node, b, &bob, SPEND_AGE - 1)?;
    let claim = alice.claim_swap(id, node.ledger(a), node.ledger(b), 2)?;
    confirm(&mut node, &bob, claim)?;
    let claim = bob.claim_swap(id, node.ledger(a), node.ledger(b), 3)?;
    confirm(&mut node, &alice, claim)?;
    if from_genesis {
        node = restart(&node)?;
        for strand in [a, b] {
            node.set_slave_window(strand, 0)?;
        }
        node = restart(&node)?;
    }
    let status = bob.swap_status(id, node.ledger(a), node.ledger(b))?;
    assert_eq!(
        (status.first, status.second),
        (State::Claimed, State::Claimed)
    );
    assert_eq!(alice.balance(node.ledger(b))?.total, 148);
    assert_eq!(bob.balance(node.ledger(a))?.total, 197);
    assert!(
        alice
            .refund_swap(id, node.ledger(a), node.ledger(b), 1)
            .is_err()
    );

    // Same first leg on a branch where the second deposit never arrives.
    let wait = offer.first.refund_at - timeout.ledger(a).next_height();
    mine(&mut timeout, a, &alice, wait)?;
    let refund = alice.refund_swap(id, timeout.ledger(a), timeout.ledger(b), 4)?;
    confirm(&mut timeout, &alice, refund)?;
    if from_genesis {
        timeout = restart(&timeout)?;
        timeout.set_slave_window(a, 0)?;
        timeout = restart(&timeout)?;
    }
    let status = alice.swap_status(id, timeout.ledger(a), timeout.ledger(b))?;
    assert_eq!(status.first, State::Refunded);
    Ok(())
}

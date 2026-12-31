use super::*;
use crate::network::Network;
use crate::node::Node;
use crate::protocol::{HISTORY_LIMIT, Strand};
use crate::ticket::{VerifyWork, test_solution};
use crate::wallet::Wallet;
use crate::{Hash, SafetyProof};

struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

#[test]
fn rejected_money_never_changes_the_parent() -> Result<()> {
    let mut ledger = PoolLedger::default();
    let reward = INITIAL_SUBSIDY;
    ledger.apply_amounts(1, reward, 0, [])?;
    let before = ledger.clone();
    for (height, credit, fees, source, debit) in [
        (2, 2 * reward + 1, 0, 1, reward),
        (2, 2 * reward - 1, 0, 1, reward),
        (2, 2 * reward, u64::MAX, 1, reward),
        (2, u64::MAX, 0, 1, reward),
        (2, 2 * reward, 0, 1, u64::MAX),
        (u64::MAX, 2 * reward, 0, 1, reward),
        (2, 2 * reward, 0, u64::MAX, reward),
        (2, 2 * reward - 1, 0, 1, reward - 1),
    ] {
        assert!(
            ledger
                .apply_amounts(height, credit, fees, [(source, debit)])
                .is_err()
        );
        assert_eq!(ledger, before);
    }
    assert!(
        ledger
            .apply_amounts(2, 2 * reward, 0, [(1, reward), (1, 1)])
            .is_err()
    );
    assert_eq!(ledger, before);
    ledger.apply_amounts(2, 2 * reward, 0, [(1, reward)])?;
    assert_eq!(ledger.pool_balance(1), Some(0));
    assert_eq!(ledger.pool_balance(2), Some(2 * reward));
    Ok(())
}

#[test]
fn every_master_conserves_stock_including_the_last_renewal_and_expiry() -> Result<()> {
    let mut ledger = PoolLedger::default();
    let mut total = 0u128;
    for height in 1..=HISTORY_LIMIT + 1 {
        let before = ledger.supply();
        let issue = subsidy(height);
        let moved = if height == HISTORY_LIMIT { 3 } else { 0 };
        let carry = ledger.current;
        let deductions = [(RETAIN, moved), (height - 1, carry)]
            .into_iter()
            .filter(|&(_, x)| x > 0);
        let credit = carry + moved + issue;
        if height == HISTORY_LIMIT {
            let parent = ledger.clone();
            assert!(
                ledger
                    .apply_amounts(height, credit + 1, 2, deductions.clone())
                    .is_err()
            );
            assert_eq!(ledger, parent);
        }
        ledger.apply_amounts(height, credit, moved.min(2), deductions)?;
        let after = ledger.supply();
        total += u128::from(issue);
        if height == HISTORY_LIMIT {
            assert_eq!(after.expired, RETAIN * INITIAL_SUBSIDY - 3);
            total -= u128::from(after.expired);
        }
        assert_eq!(total, u128::from(after.remaining));
        assert_eq!(
            before.remaining + issue,
            after.remaining
                + if height == HISTORY_LIMIT {
                    after.expired
                } else {
                    0
                }
        );
    }
    Ok(())
}

#[test]
fn boundary_encoding_stores_only_the_closing_balance_and_rejects_reassigned_atoms() -> Result<()> {
    let value = INITIAL_SUBSIDY * RETAIN;
    let ledger = PoolLedger::test_snapshot(RETAIN, value, 0, 0, 0)?;
    let mut bytes = vec![];
    ledger.encode(&mut bytes);
    assert_eq!(
        bytes.len(),
        8 * (3 + usize::from(cfg!(feature = "paid-checkpoints")))
    );
    let mut input = Reader::new(&bytes);
    assert_eq!(PoolLedger::read(RETAIN, &mut input)?, ledger);
    assert_eq!(input.remaining(), 0);

    for end in 0..bytes.len() {
        assert!(PoolLedger::read(RETAIN, &mut Reader::new(&bytes[..end])).is_err());
    }
    for offset in (0..bytes.len()).step_by(8) {
        let mut changed = bytes.clone();
        let field = &mut changed[offset..offset + 8];
        let before = u64::from_le_bytes(field.try_into().unwrap());
        field.copy_from_slice(&(before + 1).to_le_bytes());
        assert!(PoolLedger::read(RETAIN, &mut Reader::new(&changed)).is_err());
    }
    let last = bytes.len() - 8;
    assert_eq!(&bytes[last..], &value.to_le_bytes());
    bytes[last..].copy_from_slice(&(value - 1).to_le_bytes());
    assert!(PoolLedger::read(RETAIN, &mut Reader::new(&bytes)).is_err());
    Ok(())
}

#[test]
fn only_an_independently_reproduced_accounting_fault_stops_a_peer() -> Result<()> {
    let strand = Strand::new(0)?;
    let wallet = Wallet::new();
    let mut node = Node::new();
    let block = node.assemble(test_solution(node.tips()), 120, &wallet)?;
    let stale = SafetyProof::accounting(node.ledger(strand));
    node.accept_with(block.clone(), &mut Work, 120)?;
    assert!(node.accept_with(block, &mut Work, 120).is_err());
    assert!(node.halt_proof().is_none());
    node.set_slave_window(strand, 0)?;
    let clean = Node::with_history(node.history.clone());
    let proof = SafetyProof::accounting(node.ledger(strand));
    let bytes = proof.bytes();
    assert_eq!(bytes.len(), 34);
    assert!(SafetyProof::from_bytes(&bytes[..33]).is_err());
    assert!(node.report(SafetyProof::from_bytes(&bytes)?).is_err());
    assert!(node.halt_proof().is_none());

    // Inject a single incorrect atom into a private copy of accepted state.
    // The clean peer has the same tip. No network packet can set this value.
    node.history.ledger_mut(strand).pools.supply.remaining += 1;
    assert!(stale.verify(&node).is_err());
    // A second peer's cached maturity hold disagrees with replay only.
    // The automatic notice should reach it even though its tip check passes.
    let mut other = Node::with_history(clean.history.clone());
    other.history.ledger_mut(strand).pools.immature.total += 1;
    other.ledger(strand).check_pool_tip()?;
    let mut network = Network::default();
    network.add(0, node)?;
    network.add(1, clean)?;
    network.add(2, other)?;
    network.connect(0, 1)?;
    network.connect(0, 2)?;
    network.tick(0)?;
    assert_eq!(network.node(0)?.halt_proof().unwrap().bytes(), bytes);
    assert!(network.node(0)?.difficulties().is_err());
    assert!(network.node(1)?.halt_proof().is_none());
    assert_eq!(network.audit_supply(1, strand)?.remaining, INITIAL_SUBSIDY);
    assert_eq!(network.node(2)?.halt_proof().unwrap().bytes(), bytes);
    assert!(network.node(2)?.difficulties().is_err());
    let next = network
        .node(1)?
        .assemble(test_solution(network.node(1)?.tips()), 240, &wallet)?;
    assert!(
        network
            .node_mut(0)?
            .accept_with(next.clone(), &mut Work, 240)
            .is_err()
    );
    network.node_mut(1)?.accept_with(next, &mut Work, 240)?;
    assert_eq!(
        network.audit_supply(1, strand)?.remaining,
        2 * INITIAL_SUBSIDY
    );
    Ok(())
}

#[test]
fn private_renewal_replay_requires_the_flag_exactly_when_backing_moves() -> Result<()> {
    use crate::pool::MasterPool;
    let height = RETAIN + 1;
    let parent = PoolLedger::test_snapshot(RETAIN, INITIAL_SUBSIDY * RETAIN, 0, 0, 0)?;
    for amount in [0u64, 3] {
        let mut bytes = Vec::new();
        (INITIAL_SUBSIDY + amount).encode(&mut bytes);
        ((1u32 << 31) | u32::from(amount > 0)).encode(&mut bytes);
        (if amount == 0 { 0u64 } else { 2u64 }).encode(&mut bytes);
        #[cfg(feature = "paid-checkpoints")]
        0u64.encode(&mut bytes);
        if amount > 0 {
            RETAIN.encode(&mut bytes);
            amount.encode(&mut bytes);
            bytes[7] |= 0x80;
        }
        let mut book = parent.clone();
        let correct = MasterPool::from_bytes(&bytes)?;
        bytes[7] ^= 0x80;
        let wrong = MasterPool::from_bytes(&bytes)?;
        assert_eq!(
            book.apply_master(height, &wrong, SpendAges::default()),
            Err(Error("incorrect reservation flag"))
        );
        assert_eq!(book, parent);
        book.apply_master(height, &correct, SpendAges::default())?;
        assert_eq!(book.private_carry, amount > 0);
        assert_eq!(book.previous, parent.previous - amount);
        assert_eq!(book.current, INITIAL_SUBSIDY + amount);
    }
    Ok(())
}

#[test]
fn private_reservations_cannot_force_an_ambiguous_cut() -> Result<()> {
    let expired = 2 * RETAIN * INITIAL_SUBSIDY - RETAINED_LIMIT;
    let mut book = PoolLedger::test_snapshot(HISTORY_LIMIT, RETAINED_LIMIT, expired, 0, 0)?;
    let parent = book.clone();
    let height = HISTORY_LIMIT + 1;
    let ages = SpendAges::default();
    let room = RETAINED_LIMIT - RETAIN * TAIL_SUBSIDY;
    let enter = |book: &mut PoolLedger, amount: u64| {
        book.apply_step(
            height,
            amount + TAIL_SUBSIDY,
            (2, true),
            [(HISTORY_LIMIT, amount)],
            ages,
            0,
        )
    };
    assert_eq!(
        enter(&mut book, room + 1),
        Err(Error("private renewals leave insufficient reduction room"))
    );
    assert_eq!(book, parent);
    enter(&mut book, room)?;
    assert!(book.private_carry);
    assert_eq!(book.prover_room(), 0);
    let unchanged = book.clone();
    let extra = book.current + TAIL_SUBSIDY + 3;
    assert_eq!(
        book.apply_step(
            height + 1,
            extra,
            (2, false),
            [(HISTORY_LIMIT, 3), (height, book.current)],
            ages,
            0,
        ),
        Err(Error("private renewals leave insufficient reduction room"))
    );
    assert_eq!(book, unchanged);
    // Later masters still have room to pay every scheduled miner.
    for h in height + 1..=HISTORY_LIMIT + RETAIN {
        let carry = book.current;
        book.apply_amounts(h, carry + TAIL_SUBSIDY, 0, [(h - 1, carry)])?;
    }
    assert_eq!(book.previous, RETAINED_LIMIT);
    assert_eq!(book.supply.reduced, 0);
    assert_eq!(book.supply.expired, RETAIN * TAIL_SUBSIDY);
    assert!(!book.private_carry);
    Ok(())
}

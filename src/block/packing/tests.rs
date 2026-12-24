use super::*;

#[test]
fn sender_work_exact_tier_edges() -> Result<()> {
    for baseline in [300_000, 321_093] {
        for level in 0..=MAX_LEVEL {
            let ceiling = baseline * (10 + usize::from(level)) / 10;
            let mut budget = SenderBudget::default();
            budget.add(WorkLevel::new(level)?, ceiling - 4000);
            assert!(budget.allows(ceiling, baseline, false));
            assert!(!budget.allows(ceiling + 1, baseline, false));
        }
    }
    let mut budget = SenderBudget::default();
    budget.add(WorkLevel::new(10)?, MAX_BLOCK_BYTES / 2);
    assert!(budget.allows(MAX_BLOCK_BYTES, 20_000_000, false));
    assert!(!budget.allows(MAX_BLOCK_BYTES + 1, 20_000_000, false));
    Ok(())
}

#[test]
fn sender_work_covers_own_bytes_in_any_order() -> Result<()> {
    // Include 4,000 bytes of overhead and 296,000 base-level bytes.
    let low = (WorkLevel::default(), 296_000);
    let middle = (WorkLevel::new(2)?, 60_000);
    let high = (WorkLevel::new(10)?, 1_000);
    for entries in [
        [low, middle, high],
        [high, low, middle],
        [middle, high, low],
    ] {
        let mut budget = SenderBudget::default();
        for (level, bytes) in entries {
            budget.add(level, bytes);
        }
        assert!(budget.allows(361_000, 300_000, false));
        // An extra header byte cannot borrow the high-level payment's work.
        assert!(!budget.allows(361_001, 300_000, false));
        budget.add(middle.0, 1);
        assert!(!budget.allows(361_001, 300_000, false));
    }
    Ok(())
}

#[test]
fn sender_work_solo_batch_exception_is_limited() {
    let mut budget = SenderBudget::default();
    let limit = crate::block::BATCH_BLOCK_FLOOR;
    budget.add(WorkLevel::default(), limit - 4000);
    assert!(budget.allows(limit, 300_000, true));
    assert!(!budget.allows(limit, 300_000, false));
    assert!(!budget.allows(limit + 1, 300_000, true));
    assert!(!budget.allows(limit, 3999, true));
}

#[test]
#[ignore = "fills a 300 kB block with distinct signed payments"]
fn sender_work_controls_expansion_on_a_live_strand() -> Result<()> {
    use crate::codec::Decode;
    use crate::node::Node;
    use crate::protocol::{MINER_SHARE, Strand};
    use crate::ticket::{VerifyWork, test_solution};
    use crate::transaction::PAYMENT_FEE;
    use crate::wallet::Wallet;
    use rand_core::OsRng;

    // Mock only ticket hashing. Each sender earns an independent reward.
    struct Work;
    impl VerifyWork for Work {
        fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
            [0; 32]
        }
    }

    let mut node = Node::new();
    let strand = Strand::new(0)?;
    let miner = Wallet::new();
    let mut senders: Vec<_> = (0..30).map(|_| Wallet::new()).collect();
    for h in 1..=90 {
        let wallet = senders.get(h - 1).unwrap_or(&miner);
        let time = h as u64 * 120;
        let block = node.assemble(test_solution(node.tips()), time, wallet)?;
        node.accept_with(block, &mut Work, time)?;
    }
    let receiver = Wallet::new();
    let time = 91 * 120;
    let baseline = node.ledger(strand).weight_baseline();
    assert_eq!(baseline, 300_000);
    let mut packing = Packing::for_ticket(node.ledger(strand), 0);
    for sender in &mut senders {
        let amount = MINER_SHARE + 1;
        let tx = sender.send(node.ledger(strand), receiver.address(), amount, PAYMENT_FEE)?;
        let bytes = tx.bytes().len();
        if packing.push_public(&tx, bytes) {
            node.submit(tx, 0)?;
            continue;
        }
        // Assemble an otherwise ordinary block as if the miner had used
        // a higher median. The receiver derives its own baseline.
        packing.baseline *= 2;
        assert!(packing.push_public(&tx, bytes));
        let estimate = packing.weight;
        let bad = Block::assemble(
            test_solution(node.tips()),
            time,
            miner.address(),
            packing,
            &mut OsRng,
        )?;
        let wire = bad.bytes();
        assert_eq!(wire.len(), estimate);
        assert!(wire.len() > baseline && wire.len() <= baseline * 11 / 10);
        let tips = node.tips();
        assert_eq!(
            node.accept_with(Block::from_bytes(&wire)?, &mut Work, time),
            Err(crate::Error("insufficient sender work for block weight"))
        );
        assert_eq!(node.tips(), tips);

        // Only the last sender opts into expansion and signs again.
        sender.set_work_level(WorkLevel::new(1)?);
        let expanded = sender.send(node.ledger(strand), receiver.address(), amount, PAYMENT_FEE)?;
        node.submit(expanded, 0)?;
        node.tick(600_000);
        let good = node.assemble(test_solution(tips), time, &miner)?;
        let wire = good.bytes();
        assert!(wire.len() > baseline && wire.len() <= baseline * 11 / 10);
        assert_eq!(good.transactions().count(), bad.transactions().count());
        assert_eq!(good.reward(), bad.reward());
        node.accept_with(Block::from_bytes(&wire)?, &mut Work, time)?;
        return Ok(());
    }
    panic!("expected to exhaust the baseline");
}

use super::*;

#[cfg(feature = "paid-checkpoints")]
#[test]
fn paid_packing_charges_the_prover_output_only_when_due() -> Result<()> {
    use crate::codec::Decode;
    use crate::ledger::Ledger;
    let first = Block::from_bytes(include_bytes!("../../../tests/paid/first.block"))?;
    let ledger = Ledger::new(first.strand());
    let overhead = first.master().extra_bytes();
    assert_eq!(first.master().prover_reward(), 0);
    let unpaid = Packing::for_ticket(&ledger, overhead, false);
    assert_eq!(unpaid.weight, first.bytes().len());
    assert_eq!(unpaid.remaining + unpaid.weight, ledger.weight_limit());
    let paid = Packing::for_ticket(&ledger, overhead, true);
    let slot = first.coinbase().outputs()[0].bytes().len();
    assert_eq!(paid.weight, unpaid.weight + slot);
    assert_eq!(paid.remaining + slot, unpaid.remaining);
    Ok(())
}

#[test]
fn sender_work_exact_tier_edges() -> Result<()> {
    for baseline in [300_000, 321_093] {
        for level in 0..=MAX_LEVEL {
            let ceiling = baseline * (10 + usize::from(level)) / 10;
            let mut budget = SenderBudget::default();
            budget.add(WorkLevel::new(level)?, ceiling - 4000, baseline);
            assert!(budget.allows(ceiling, baseline, false));
            assert!(!budget.allows(ceiling + 1, baseline, false));
        }
    }
    let mut budget = SenderBudget::default();
    budget.add(WorkLevel::new(10)?, MAX_BLOCK_BYTES / 2, 20_000_000);
    assert!(budget.allows(MAX_BLOCK_BYTES, 20_000_000, false));
    assert!(!budget.allows(MAX_BLOCK_BYTES + 1, 20_000_000, false));
    Ok(())
}

#[test]
fn sender_work_covers_the_last_byte_of_each_payment() -> Result<()> {
    let base = 300_000;
    let low = WorkLevel::default();
    let middle = WorkLevel::new(2)?;
    let high = WorkLevel::new(10)?;
    let mut budget = SenderBudget::default();
    budget.add(low, 296_000, base);
    budget.add(middle, 60_000, base);
    budget.add(high, 1_000, base);
    assert!(budget.allows(361_000, base, false));
    assert!(!budget.allows(361_001, base, false));
    // Early excess work cannot sponsor a later payment in the expansion zone.
    let mut reversed = SenderBudget::default();
    reversed.add(high, 1_000, base);
    reversed.add(low, 296_000, base);
    reversed.add(middle, 60_000, base);
    assert!(!reversed.allows(361_000, base, false));
    // A higher level never restricts a later eligible bid. Compare the
    // running ceiling to a direct prefix check with varying header sizes.
    for a in 0..=MAX_LEVEL {
        for b in 0..=MAX_LEVEL {
            let mut budget = SenderBudget::default();
            budget.add(WorkLevel::new(a)?, 296_000, base);
            budget.add(WorkLevel::new(b)?, 60_000, base);
            for overhead in [3_999, 4_000, 4_001, 34_000] {
                let allowed = overhead + 296_000 <= base * (10 + usize::from(a)) / 10
                    && overhead + 356_000 <= base * (10 + usize::from(b)) / 10;
                assert_eq!(budget.allows(overhead + 356_000, base, false), allowed);
            }
        }
    }
    Ok(())
}

#[test]
fn sender_work_solo_batch_exception_is_limited() {
    let mut budget = SenderBudget::default();
    let limit = crate::block::BATCH_BLOCK_FLOOR;
    budget.add(WorkLevel::default(), limit - 4000, 300_000);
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
    let mut packing = Packing::for_ticket(
        node.ledger(strand),
        test_solution(node.tips()).extra_bytes(),
        false,
    );
    let mut candidates = senders.iter_mut();
    while let Some(sender) = candidates.next() {
        let amount = MINER_SHARE + 1;
        let tx = sender.send(node.ledger(strand), receiver.address(), amount, 10)?;
        let bytes = tx.bytes().len();
        if packing.push_public(&tx, bytes) {
            node.submit(tx, 0)?;
            continue;
        }
        // Assemble an otherwise ordinary block as if the miner had used
        // a higher median. The receiver derives its own baseline.
        packing.baseline *= 2;
        packing.budget.ceiling = Some(packing.baseline);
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

        // A no-work bid competes for the same base space, while the
        // next senders bid for expansion in reverse fee order.
        node.submit(tx, 0)?;
        for (level, bid) in [(2, 3), (1, 7)] {
            let bidder = candidates
                .next()
                .expect("enough independently funded wallets");
            bidder.set_work_level(WorkLevel::new(level)?);
            let extra = bidder.send(node.ledger(strand), receiver.address(), amount, bid)?;
            node.submit(extra, 0)?;
        }
        node.tick(600_000);
        let good = node.assemble(test_solution(tips), time, &miner)?;
        let wire = good.bytes();
        assert!(wire.len() > baseline && wire.len() <= baseline * 12 / 10);
        let normal = bad.transactions().count() - 1;
        let mut expected = vec![10; normal];
        expected.extend([7, 3]);
        assert_eq!(
            good.transactions()
                .map(Transaction::fee)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            good.transactions()
                .take(normal)
                .all(|t| t.work_level().level() == 0)
        );
        assert_eq!(good.reward(), subsidy(91) + expected.iter().sum::<u64>());
        node.accept_with(Block::from_bytes(&wire)?, &mut Work, time)?;
        return Ok(());
    }
    panic!("expected to exhaust the baseline");
}

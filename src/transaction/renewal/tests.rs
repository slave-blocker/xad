use super::*;
use crate::block::{Block, Packing};
use crate::output::Account;
use crate::pool::MasterPool;
use crate::protocol::{
    FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, next_height, previous_period, subsidy,
};
use crate::ticket::{VerifyWork, test_solution};
use crate::transaction::tests::Chain;
use rand::seq::SliceRandom;

// A sparse parent view with independent receipts, not an assertion that
// all intervening masters or the historical issuance were replayed.
fn parents(start: u64, reduced: bool) -> Result<(Chain, Directory, Vec<(Spend, Address)>)> {
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    let id = *chain.outputs.keys().next().unwrap();
    let input = chain.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let split = chain.pay(
        &[input],
        vec![
            Payment::ordinary(owner.address(), 400),
            Payment::ordinary(owner.address(), 599),
        ],
    );
    let bounds = split.outputs()[0].bounds;
    chain.outputs.clear();
    chain.height = next_height(start + RETAIN);
    chain.scale =
        DecimalScale::at_height(chain.height).with_shortfall(if reduced { 100 } else { 0 });
    let mut rings = vec![];
    let mut participants = vec![];
    for lane in 0..LANES {
        let ring = std::array::from_fn(|m| OutputId {
            height: start + 61 + m as u64 * BLOCKS_PER_MONTH,
            index: FIRST_PAYMENT_INDEX + 2 * lane as u32,
        });
        for id in ring {
            let recipient = Account::generate(&mut OsRng);
            let value = 100 + participants.len() as u64;
            let (mut output, mask) = Payment::ordinary(recipient.address(), value).seal(
                chain.strand(),
                DecimalScale::at_height(id.height),
                &mut OsRng,
            )?;
            output.bounds = bounds;
            output.binding = Some(Box::new(fail_stop::funding::Binding::normalized(
                value, mask,
            )));
            let record = output.record();
            assert!(RingRecord::from_bytes(&record.bytes())? == record);
            chain.outputs.insert(id, output);
            participants.push((
                chain.spend(&recipient, id, Action::Ordinary, Role::Ordinary),
                recipient.address(),
            ));
        }
        rings.push(ring);
    }
    let directory = Directory::checked(&chain, rings)?;
    let receipts = || chain.outputs.iter().map(|(&id, out)| (id, out));
    let id = participants.last().unwrap().0.id;
    assert_eq!(Directory::select(&chain, receipts, id)?.id, directory.id);
    assert!(Directory::select(&chain, || receipts().skip(1), id).is_err());
    Ok((chain, directory, participants))
}

#[test]
#[ignore = "full 64-wallet signed renewal with a sparse parent view"]
fn signed_renewal_batch() -> Result<()> {
    check_signed_batch(0)
}

#[test]
#[ignore = "full 64-wallet signed renewal at the rotating height boundary"]
fn signed_renewal_batch_after_wrap() -> Result<()> {
    check_signed_batch(MAX_HEIGHT - RETAIN)
}

fn check_signed_batch(start: u64) -> Result<()> {
    let (mut chain, mut dir, mut people) = parents(start, false)?;
    let replay = if start != 0 {
        assert_eq!(chain.height, LOOP_START + 1);
        let parent = Ledger::wrapped_test_parent(
            chain.strand(),
            chain
                .outputs
                .iter()
                .map(|(&id, out)| (id, out.record()))
                .collect(),
        )?;
        chain.anchor = parent.tip();
        let anchored = Directory::checked(&chain, dir.rings)?;
        assert_ne!(anchored.id, dir.id);
        dir = anchored;
        Some(parent)
    } else {
        None
    };
    let expected = people.iter().map(|(s, _)| s.opening.amount).sum::<u64>();
    let mut batch = RenewalBatch::new(dir.id);
    people.shuffle(&mut OsRng);
    assert_eq!(people.len(), BATCH_SIZE);
    // One owner sends the whole net receipt to an independent offline
    // wallet. The other 63 keep their original self-renewals.
    let receiver = crate::wallet::Wallet::new();
    let net = people[0].0.units(chain.next_scale())? - RENEWAL_FEE;
    people[0].1 = Address::from_bytes(&receiver.address().bytes())?;
    for (spend, to) in people {
        let sub = RenewalSubmission::make(&chain, &dir, spend, to)?;
        let bytes = sub.bytes();
        let copy = RenewalSubmission::from_bytes(&bytes)?;
        if batch.count() == 0 {
            assert!(copy.member.verify(&chain).is_err());
            let mut altered = bytes.clone();
            let last = altered.len() - 5;
            altered[last] ^= 1;
            assert!(RenewalSubmission::from_bytes(&altered).is_err());
            assert!(RenewalSubmission::from_bytes(&bytes[..bytes.len() - 1]).is_err());
            let mut other = RenewalBatch::new([0; 32]);
            assert!(other.push(&chain, copy.clone()).is_err());
        }
        batch.push(&chain, copy)?;
        if batch.count() == 1 {
            assert!(batch.push(&chain, sub).is_err());
            assert_eq!(batch.count(), 1);
            assert!(batch.combine(&chain).is_err());
        }
    }
    let signed = batch.combine(&chain)?;
    let bytes = signed.bytes();
    let tx = Transaction::from_bytes(&bytes)?;
    assert_eq!(tx.bytes(), bytes);
    assert_eq!(tx.migration(), expected);
    assert_eq!(tx.fee(), BATCH_SIZE as u64);
    assert_eq!(tx.outputs().len(), BATCH_SIZE);
    assert_eq!(tx.rings().count(), BATCH_SIZE);
    assert!(
        tx.references()
            .all(|id| previous_period(id.height) == start)
    );
    chain.anchor[0] ^= 1;
    assert!(tx.verify(&chain).is_err());
    chain.anchor[0] ^= 1;
    let height = chain.next_height();
    let standard = crate::difficulty::History::default().weight_limit();
    let mut packing = Packing::at_rollover(height, chain.next_scale(), standard);
    assert_eq!(packing.missing_payments(), 16);
    assert!(packing.push_public(&tx, bytes.len()));
    assert_eq!(packing.missing_payments(), 0);
    // Simulate the cached wire charge for a batch with additional ranges.
    let mut extended = Packing::at_rollover(height, chain.next_scale(), standard);
    assert!(!extended.push_priority(&tx, 1024 * 1024));
    assert!(!extended.push_public(&tx, crate::block::BATCH_BLOCK_FLOOR));
    assert!(extended.push_public(&tx, 1024 * 1024));
    assert!(!extended.push_public(&tx, bytes.len()));
    // Reuse a transaction solely to charge its wire cost. Both packing
    // passes must share the same limit, even with ample room in the block.
    let roomy = || {
        Packing::at_rollover(
            height,
            chain.next_scale(),
            crate::difficulty::MAX_BLOCK_BYTES,
        )
    };
    let mut scarce = roomy();
    assert_eq!(scarce.plan_rollover([bytes.len(); 10].into_iter()), 10);
    assert!(scarce.push_priority(&tx, bytes.len()));
    assert!(!scarce.push_public(&tx, bytes.len()));
    let mut surplus = roomy();
    assert_eq!(surplus.plan_rollover([bytes.len(); 11].into_iter()), 11);
    assert!(surplus.push_priority(&tx, bytes.len()));
    assert!(surplus.push_public(&tx, bytes.len()));
    assert!(!surplus.push_public(&tx, bytes.len()));
    let miner = Account::generate(&mut OsRng);
    let mut tips = [[0; 32]; crate::protocol::STRANDS];
    tips[chain.strand().index()] = chain.anchor;
    let solution = test_solution(tips);
    let block = Block::assemble(solution, height * 120, miner.address(), packing, &mut OsRng)?;
    let block = Block::from_bytes(&block.bytes())?;
    struct Work;
    impl VerifyWork for Work {
        fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
            [0; 32]
        }
    }
    block.master().verify(chain.anchor, 1, &mut Work)?;
    block.verify_payments(&chain)?;
    assert_eq!(block.slave_count(), 2);
    assert_eq!(
        block.master().weight_limit(600_000),
        crate::block::BATCH_BLOCK_FLOOR
    );
    crate::ledger::check_pruned_batch(&block)?;
    assert_eq!(block.master().images().count(), BATCH_SIZE);
    assert_eq!(block.master().signed_payment_count(), BATCH_SIZE);
    assert_eq!(block.master().renewal_batches(), 1);
    assert_eq!(block.slave(0).unwrap().transactions()[0].id(), tx.id());
    let pool = block.master().pool();
    let pool = MasterPool::from_bytes(&pool.bytes())?;
    pool.check_migrations(height, std::iter::once(&tx))?;
    assert_eq!(
        pool.deductions().collect::<Vec<_>>(),
        vec![(previous_period(height), expected)]
    );
    assert_eq!(pool.created(), expected + subsidy(height));
    assert_eq!(pool.fees(), BATCH_SIZE as u64);
    let mut wrong = tx.clone();
    if let Projection::Batch(seal) = &mut wrong.projection {
        seal.moved += 1;
    }
    assert!(
        pool.check_migrations(height, std::iter::once(&wrong))
            .is_err()
    );
    assert!(wrong.verify(&chain).is_err());
    let mut broken = tx.clone();
    if let Projection::Batch(seal) = &mut broken.projection {
        seal.audit += Fr::one();
    }
    assert!(broken.verify(&chain).is_err());
    let mut forged = tx.clone();
    if let Projection::Batch(seal) = &mut forged.projection {
        let first = tx.member(0, dir.id);
        let digest = stamp(dir.id, &first, seal.stamps[0])?;
        seal.links[0] = (0..u32::MAX)
            .find(|&n| work(LINK, seal.seed, digest, n)[0] != 0)
            .unwrap();
    }
    assert!(forged.verify(&chain).is_err());
    assert!(Transaction::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    if let Some(mut replay) = replay {
        // A private stem must neither count toward the public batch supply
        // nor enter a template before it becomes public.
        let strand = replay.strand();
        let mut node = crate::node::Node::new();
        *node.history.ledger_mut(strand) = replay.clone();
        node.connect(1, crate::relay::Direction::Outgoing)?;
        assert_eq!(node.rollover_status(strand), (10, 0));
        let stem = node.submit(tx.clone(), 0)?.expect("one outgoing stem");
        assert_eq!(node.rollover_status(strand), (10, 0));
        assert_eq!(
            node.assemble(test_solution(node.tips()), height * 120, miner.address())
                .err(),
            Some(Error(
                "rollover needs a complete public renewal batch that fits this block"
            ))
        );
        node.receive(1, stem.packet, 1)?;
        assert_eq!(node.rollover_status(strand), (10, 1));
        let selected = node.assemble(test_solution(node.tips()), height * 120, miner.address())?;
        assert_eq!(selected.master().renewal_batches(), 1);
        assert_eq!(selected.transactions().next().unwrap().id(), tx.id());
        let before = replay.supply().remaining;
        replay.append(block, &mut Work, height * 120)?;
        for window in [RETAIN, 0] {
            replay.set_slave_window(window)?;
            let coins = receiver.coins(&replay)?;
            assert_eq!(coins.len(), 1);
            assert_eq!(
                coins[0].id,
                OutputId {
                    height,
                    index: FIRST_PAYMENT_INDEX
                }
            );
            assert_eq!(coins[0].amount, net);
            assert!(!coins[0].spendable);
        }
        assert_eq!(replay.period_anchor(), chain.anchor);
        assert_eq!(replay.rank(MAX_HEIGHT), Some(0));
        assert_eq!(replay.rank(height), Some(1));
        assert_eq!(replay.resolve_number(RETAIN + 1), Some(height));
        assert_eq!(replay.supply().remaining, before + subsidy(height));
        assert_eq!(replay.pool_balance(MAX_HEIGHT), Some(before - expected));
        assert_eq!(
            replay.pool_balance(height),
            Some(expected + subsidy(height))
        );
        assert_eq!(replay.work(), 1);
        // The sparse fixture deliberately supplies only the first master.
        assert!(replay.finish_branch(height).is_err());
    }
    chain.height = 2 * RETAIN + 1;
    assert!(tx.verify(&chain).is_err());
    Ok(())
}

#[test]
fn reduced_private_receipt_requires_both_remainder_and_credit_proofs() -> Result<()> {
    let (chain, dir, mut people) = parents(RETAIN, true)?;
    let (spend, _) = people.pop().unwrap();
    let receiver = Account::generate(&mut OsRng);
    let amount = spend.units(chain.next_scale())?;
    assert_eq!(amount + 1, spend.opening.amount);
    let sub = RenewalSubmission::make(&chain, &dir, spend, receiver.address())?;
    let tx = RenewalSubmission::from_bytes(&sub.bytes())?.member;
    tx.verify_payment(&chain)?;
    let [output] = tx.outputs() else {
        panic!("expected exactly one renewal output")
    };
    let received = output
        .open(&receiver, chain.strand(), Role::Ordinary)
        .unwrap();
    assert_eq!(received.amount, amount - RENEWAL_FEE);
    assert!(tx.verify(&chain).is_err());
    let proof = &tx.core.proofs[0].funding;
    let mut bytes = proof.as_bytes().to_vec();
    bytes.drain(..96);
    assert!(compact::verify(&chain, &tx, &FundingProof::from_bytes(&bytes)?).is_err());
    let truncated = &proof.as_bytes()[..proof.as_bytes().len() - 1];
    assert!(compact::verify(&chain, &tx, &FundingProof::from_bytes(truncated)?).is_err());
    Ok(())
}

use super::*;
use crate::block::{Block, Packing};
use crate::output::Account;
use crate::pool::MasterPool;
use crate::protocol::{
    FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, next_height, previous_period, subsidy,
};
use crate::ticket::{VerifyWork, test_bound_solution, test_solution};
use crate::transaction::tests::Chain;
use rand::seq::SliceRandom;

fn invalid_closing_nonce(lid: &RenewalLid) -> u32 {
    let id = lid.id();
    (0..=u32::MAX)
        .find(|&n| FerryWork::Close.check(&id, n).is_err())
        .unwrap()
}

// A sparse parent view with independent receipts, not an assertion that
// all intervening masters or the historical issuance were replayed.
pub(super) fn parents(
    start: u64,
    reduced: bool,
) -> Result<(Chain, Directory, Vec<(Spend, Address)>)> {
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
    // At the first rollover, include a payment from the very last master.
    // It needs the ticket's nine side confirmations even as a decoy.
    if start == 0 {
        chain.ages.payment = 1;
    }
    for lane in 0..LANES {
        let ring = std::array::from_fn(|m| OutputId {
            height: if start == 0 && m == RING_SIZE - 1 {
                RETAIN
            } else {
                start + 61 + m as u64 * BLOCKS_PER_MONTH
            },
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
fn all_renewal_lanes_must_be_mature_on_the_same_ticket() -> Result<()> {
    let (mut chain, directory, people) = parents(0, false)?;
    let first = people[0].0.id;
    let last = people.last().unwrap().0.id;
    let receipts = || chain.outputs.iter().map(|(&id, out)| (id, out));
    chain.ages.payment = 2;
    assert!(Directory::select(&chain, receipts, first).is_err());
    assert!(Directory::select(&chain, receipts, last).is_err());
    chain.ages.payment = 1;
    for id in [first, last] {
        assert_eq!(Directory::select(&chain, receipts, id)?.id, directory.id);
    }
    Ok(())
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
        let parent = Ledger::test_parent_at_cut(
            chain.strand(),
            MAX_HEIGHT,
            40_000,
            chain
                .outputs
                .iter()
                .map(|(&id, out)| (id, out.record()))
                .collect(),
        )?;
        chain.anchor = parent.tip();
        chain.parent = parent.tip();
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
    let bid = 7;
    let fees = bid + (BATCH_SIZE as u64 - 1) * RENEWAL_FEE;
    let net = people[0].0.units(chain.next_scale())? - bid;
    people[0].1 = Address::from_bytes(&receiver.address().bytes())?;
    let (last, destination) = people.pop().unwrap();
    for (spend, to) in people {
        let level = WorkLevel::new(u8::from(batch.count() == 0))?;
        let fee = if batch.count() == 0 { bid } else { RENEWAL_FEE };
        let sub = RenewalSubmission::make(&chain, &dir, spend, to, fee, level, None)?;
        let bytes = sub.bytes();
        let copy = RenewalSubmission::from_bytes(&bytes)?;
        if batch.count() == 0 {
            assert!(copy.member.verify(&chain).is_err());
            let mut altered = bytes.clone();
            altered[copy.member.bytes().len()] ^= 1;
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
            assert!(batch.commitment().is_err());
        }
    }
    let prefix = batch.prefix()?;
    assert_eq!(batch.count(), 63);
    assert!(batch.push(&chain, batch.members[0].clone()).is_err());
    let sign_lid = |view: &Chain, prefix| {
        let spend = Spend {
            id: last.id,
            action: last.action,
            opening: Opening {
                secret: last.opening.secret,
                debit: last.opening.debit,
                amount: last.opening.amount,
                mask: last.opening.mask,
            },
        };
        PendingLid::make(
            view,
            &dir,
            spend,
            destination,
            RENEWAL_FEE,
            WorkLevel::default(),
            prefix,
        )
    };
    struct Digest(Hash);
    impl VerifyWork for Digest {
        fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
            self.0
        }
    }
    // A competing parent at the same height misses this batch.
    chain.parent[0] ^= 1;
    chain.difficulty = 2;
    let missed = sign_lid(&chain, prefix)?;
    batch.close_with(&chain, missed.lid().clone())?;
    let old_id = batch.commitment()?;
    let old_solution = test_bound_solution([chain.tip(); 8], old_id);
    let old_request = batch.request(&old_solution)?;
    let mut weak = [0xff; 32];
    weak[31] = 0;
    assert!(
        missed
            .release_with(&old_request, &chain, &mut Digest(weak))
            .is_err()
    );
    let old_reply = missed.release_with(&old_request, &chain, &mut Digest([0; 32]))?;
    batch.add_reply(RenewalReply::from_bytes(&old_reply.bytes())?)?;
    chain.parent[0] ^= 1;
    assert!(
        missed
            .release_with(&old_request, &chain, &mut Digest([0; 32]))
            .is_err()
    );
    assert!(batch.combine(&chain).is_err());
    batch.expire(chain.tip());
    assert_eq!(batch.count(), 63);
    assert_eq!(batch.prefix()?, prefix);
    assert!(batch.reply.is_none());
    assert!(batch.close_with(&chain, missed.lid().clone()).is_err());
    chain.difficulty = 1;
    let wrong = sign_lid(&chain, [99; 32])?;
    assert!(batch.close_with(&chain, wrong.lid().clone()).is_err());
    let pending = sign_lid(&chain, prefix)?;
    let lid = RenewalLid::from_bytes(&pending.lid().bytes())?;
    chain.difficulty = 2;
    assert!(batch.close_with(&chain, lid.clone()).is_err());
    chain.difficulty = 1;
    batch.close_with(&chain, lid)?;
    assert_eq!(batch.count(), BATCH_SIZE);
    assert!(batch.add_reply(old_reply).is_err());
    let mut tips = [[0; 32]; crate::protocol::STRANDS];
    tips[chain.strand().index()] = chain.tip();
    let commitment = batch.commitment()?;
    assert_ne!(commitment, old_id);
    assert!(batch.combine(&chain).is_err());
    assert!(batch.request(&test_solution(tips)).is_err());
    let solution = test_bound_solution(tips, commitment);
    let request = batch.request(&solution)?.bytes();
    assert!(request.len() < 512);
    assert!(RenewalRequest::from_bytes(&request[..request.len() - 1]).is_err());
    let request = RenewalRequest::from_bytes(&request)?;
    assert!(
        pending
            .release_with(&request, &chain, &mut Digest([1; 32]))
            .is_err()
    );
    assert!(
        wrong
            .release_with(&request, &chain, &mut Digest([0; 32]))
            .is_err()
    );
    let reply = pending
        .release_with(&request, &chain, &mut Digest([0; 32]))?
        .bytes();
    let mut altered = reply.clone();
    altered[32] ^= 1;
    assert!(
        batch
            .add_reply(RenewalReply::from_bytes(&altered)?)
            .is_err()
    );
    batch.add_reply(RenewalReply::from_bytes(&reply)?)?;
    assert!(batch.add_reply(RenewalReply::from_bytes(&reply)?).is_err());
    let signed = batch.combine(&chain)?;
    assert_eq!(signed.renewal_commitment(), Some(commitment));
    let bytes = signed.bytes();
    let tx = Transaction::from_bytes(&bytes)?;
    assert_eq!(tx.bytes(), bytes);
    assert_eq!(tx.migration(), expected);
    chain.parent[1] ^= 1;
    assert!(tx.verify(&chain).is_err());
    chain.parent[1] ^= 1;
    chain.difficulty = 2;
    assert!(tx.verify(&chain).is_err());
    chain.difficulty = 1;
    assert_eq!(tx.work_level().level(), 0);
    let mut weak_close = tx.clone();
    if let Projection::Batch(seal) = &mut weak_close.projection {
        seal.closing_nonce = invalid_closing_nonce(pending.lid());
    }
    assert_eq!(
        Transaction::from_bytes(&weak_close.bytes())?
            .verify(&chain)
            .err(),
        Some(Error("invalid renewal closing work"))
    );
    let mut swapped = tx.clone();
    if let Projection::Batch(seal) = &mut swapped.projection {
        assert_eq!(seal.stamps[0].level().level(), 1);
        assert!(seal.stamps[1..].iter().all(|stamp| stamp.bits() == 0));
        seal.stamps.swap(0, 1);
    }
    assert!(swapped.verify(&chain).is_err());
    assert_eq!(tx.fee(), fees);
    let mut mismatched = tx.clone();
    if let Projection::Batch(seal) = &mut mismatched.projection {
        seal.fees[0] += 1;
    }
    assert!(Transaction::from_bytes(&mismatched.bytes()).is_err());
    let mut reordered = tx.clone();
    if let Projection::Batch(seal) = &mut reordered.projection {
        seal.fees.swap(0, 1);
    }
    assert!(reordered.verify(&chain).is_err());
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
    let mut packing = Packing::for_test(height, chain.next_scale(), standard);
    if start == 0 {
        assert!(!packing.push_public(&tx, bytes.len()));
    }
    packing.ages = chain.ages;
    assert!(packing.push_public(&tx, bytes.len()));
    // Simulate the cached wire charge for a batch with additional ranges.
    let mut extended = Packing::for_test(height, chain.next_scale(), standard);
    extended.ages = chain.ages;
    assert!(!extended.push_priority(&tx, 1024 * 1024));
    assert!(!extended.push_public(&tx, crate::block::BATCH_BLOCK_FLOOR));
    assert!(extended.push_public(&tx, 1024 * 1024));
    assert!(!extended.push_public(&tx, bytes.len()));
    // With no mandatory batches at later heights, both passes can use
    // the available capacity. Only exercise packing here, not double spends.
    let mut roomy = Packing::for_test(
        height,
        chain.next_scale(),
        crate::difficulty::MAX_BLOCK_BYTES,
    );
    roomy.ages = chain.ages;
    assert!(roomy.push_priority(&tx, bytes.len()));
    assert!(roomy.push_public(&tx, bytes.len()));
    let miner = Account::generate(&mut OsRng);
    let block = Block::assemble(solution, height * 120, miner.address(), packing, &mut OsRng)?;
    let block = Block::from_bytes(&block.bytes())?;
    assert_eq!(block.master().spend_ages(), chain.ages);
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
        block.coinbase().outputs().len(),
        crate::protocol::coinbase_outputs(BATCH_SIZE)
    );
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
    assert_eq!(pool.fees(), fees);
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
        seal.tip[0] ^= 1;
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
        let stem = node.submit(tx.clone(), 0)?.expect("one outgoing stem");
        let quiet = node.assemble(test_solution(node.tips()), height * 120, miner.address())?;
        assert_eq!(quiet.transactions().count(), 0);
        assert_eq!(quiet.coinbase().outputs().len(), 16);
        quiet.verify_payments(&replay)?;
        node.receive(1, stem.packet, 1)?;
        let unbound = node.assemble(test_solution(node.tips()), height * 120, miner.address())?;
        assert_eq!(unbound.master().renewal_batches(), 0);
        let selected = node.assemble(
            test_bound_solution(node.tips(), commitment),
            height * 120,
            miner.address(),
        )?;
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
        crate::node::maturity::tests::respend_renewal(replay, &receiver, net)?;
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
    let sub = RenewalSubmission::make(
        &chain,
        &dir,
        spend,
        receiver.address(),
        RENEWAL_FEE,
        WorkLevel::default(),
        None,
    )?;
    let tx = RenewalSubmission::from_bytes(&sub.bytes())?.member;
    assert_eq!(tx.work_level().level(), 0);
    assert_eq!(tx.core.stamp.bits(), 0);
    let mut batch = RenewalBatch::new(dir.id);
    // Claiming expansion still requires a valid stamp before admission.
    let mut weak = sub.clone();
    for nonce in 0..256 {
        weak.member.core.stamp = Stamp::from_bits((1 << 28) | nonce)?;
        if weak.member.check_sender_work().is_err() {
            break;
        }
    }
    assert_eq!(
        RenewalSubmission::from_bytes(&weak.bytes()).err(),
        Some(Error("invalid sender work"))
    );
    assert_eq!(batch.push(&chain, weak), Err(Error("invalid sender work")));
    assert_eq!(batch.count(), 0);
    batch.push(&chain, sub)?;
    assert_eq!(batch.count(), 1);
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

fn win_ticket(
    mut candidate: crate::ticket::Candidate,
    view: &Ledger,
    engine: &mut crate::ticket::RandomX,
) -> Result<crate::ticket::Solution> {
    let mut targets = [0; crate::protocol::STRANDS];
    targets[view.strand().index()] = view.difficulty()?;
    for nonce in 0..512 {
        match candidate.attempt(nonce, &targets, engine) {
            Err(next) => candidate = next,
            Ok(solution) => return Ok(solution),
        }
    }
    Err(Error("no ticket selected the test strand"))
}

#[test]
fn lid_wallet_checks_real_ticket_against_its_own_node() -> Result<()> {
    use crate::ticket::{Candidate, RandomX};

    // Test the final sender in isolation with a fixed prefix digest.
    let (chain, dir, mut people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = chain.strand();
    let mut node = crate::node::Node::new();
    *node.history.ledger_mut(strand) = Ledger::test_parent_at_cut(
        strand,
        MAX_HEIGHT,
        40_000,
        chain
            .outputs
            .iter()
            .map(|(&id, out)| (id, out.record()))
            .collect(),
    )?;
    let mut engine = RandomX::new()?;
    #[cfg(feature = "paid-checkpoints")]
    {
        // Put a real master above the sparse boundary so the ticket has a
        // retained parent. The first paid receipt can arrive after a cut.
        let first = win_ticket(
            Candidate::new(node.tips(), &mut OsRng),
            node.ledger(strand),
            &mut engine,
        )?;
        let block = node.assemble(first, 120, Account::generate(&mut OsRng).address())?;
        node.accept(block, &mut engine, 120)?;
        let fixture = Block::from_bytes(include_bytes!("../../../tests/paid/first.block"))?;
        let root = fixture.master().attachment.as_ref().unwrap();
        assert!(node.import_zerosync(root.as_bytes())?);
    }
    let view = node.ledger(strand);
    let directory = Directory::checked(view, dir.rings)?;
    let (spend, to) = people.pop().unwrap();
    let pending = PendingLid::make(
        view,
        &directory,
        spend,
        to,
        RENEWAL_FEE,
        WorkLevel::default(),
        [42; 32],
    )?;
    let mut candidate = Candidate::new(node.tips(), &mut OsRng);
    let lid = RenewalLid::from_bytes(&pending.lid().bytes())?;
    assert_eq!(lid.member.core.stamp.bits(), 0);
    let (closing_nonce, commitment) = FerryWork::Close.solve(&lid.id())?;
    candidate.bind_renewals(vec![commitment])?;
    #[cfg(feature = "paid-checkpoints")]
    candidate.bind_checkpoint(&node)?;
    let solution = win_ticket(candidate, view, &mut engine)?;
    let mut wire = solution.ticket().bytes();
    let last_commitment_byte = wire.len() - 1;
    wire.push(0); // native work
    let mut weak = wire.clone();
    invalid_closing_nonce(pending.lid()).encode(&mut weak);
    let invalid = RenewalRequest::from_bytes(&weak)?;
    assert_eq!(
        pending.release(&invalid, &node, &mut engine).err(),
        Some(Error("invalid renewal closing work"))
    );
    closing_nonce.encode(&mut wire);
    assert_eq!(
        wire.len(),
        if cfg!(feature = "paid-checkpoints") {
            397
        } else {
            357
        }
    );
    let request = RenewalRequest::from_bytes(&wire)?;
    let reply = pending.release(&request, &node, &mut engine)?;
    assert_eq!(reply.bytes().len(), 124);
    #[cfg(feature = "paid-checkpoints")]
    {
        // Same validated chain, no local copy of the pending receipt.
        assert_ne!(solution.ticket().checkpoint, [0; 32]);
        let wallet_node = crate::node::Node::with_history(node.history.clone());
        assert!(wallet_node.zerosync().is_none());
        let again = pending.release(&request, &wallet_node, &mut engine)?;
        assert_eq!(again.bytes(), reply.bytes());
    }
    // A different commitment must still fail before releasing any share.
    wire[last_commitment_byte] ^= 1;
    let wrong = RenewalRequest::from_bytes(&wire)?;
    assert_eq!(
        pending.release(&wrong, &node, &mut engine).err(),
        Some(Error("wrong renewal commitment"))
    );
    let other = crate::node::Node::new();
    assert!(pending.release(&request, &other, &mut engine).is_err());
    Ok(())
}

use crate::block::{Block, Packing};
use crate::codec::{Decode, Encode};
use crate::ledger::Ledger;
use crate::node::Node;
use crate::protocol::{SPEND_AGE, Strand};
use crate::ticket::{Tips, VerifyWork, test_solution_for};
use crate::wallet::Wallet;
use crate::{Error, Hash, Result};
use rand_core::OsRng;

// The test ticket nonce names a strand. Real master signatures, payment
// proofs and computed per-strand difficulties are still checked.
struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, ticket: &[u8]) -> Hash {
        let mut digest = [0; 32];
        digest[31] = ticket[ticket.len() - 8] & 7;
        digest
    }
}

fn mine(node: &mut Node, strand: Strand, tips: Tips, time: u64, wallet: &Wallet) -> Result<Block> {
    let block = node.assemble(test_solution_for(tips, strand), time, wallet.address())?;
    node.accept_with(Block::from_bytes(&block.bytes())?, &mut Work, time)?;
    Ok(block)
}

#[cfg(feature = "zerosync")]
#[test]
fn checkpoint_cannot_omit_a_retained_ticket_dependency() -> Result<()> {
    let mut node = Node::new();
    let wallet = Wallet::new();
    let genesis = node.tips();
    mine(&mut node, Strand::new(0)?, genesis, 120, &wallet)?;
    let prefix = node.tips();
    let prefix_heights = node.history.heights();
    mine(&mut node, Strand::new(1)?, prefix, 240, &wallet)?;
    assert!(node.history.matches_checkpoint(&prefix_heights, &prefix));
    let mut tips = node.tips();
    let mut heights = node.history.heights();
    assert!(node.history.matches_checkpoint(&heights, &tips));
    // Both positions exist locally, but the second requires the first.
    tips[0] = genesis[0];
    heights[0] = 0;
    assert!(!node.history.matches_checkpoint(&heights, &tips));
    Ok(())
}

// Called by the signed 64-wallet test with a pruned renewal master.
pub(crate) fn respend_renewal(ledger: Ledger, receiver: &Wallet, net: u64) -> Result<()> {
    let mut node = Node::new();
    let local = ledger.strand();
    let side = Strand::new(1)?;
    let other = Strand::new(2)?;
    let miner = Wallet::new();
    let h = ledger.height();
    *node.history.ledger_mut(local) = ledger;
    node.history.index = super::ConfirmationIndex::build(&node.history)?;
    let stale = node.tips();
    // Only the first side block directly references the funding master.
    mine(&mut node, side, stale, 120, &miner)?;
    for i in 1..=8 {
        let mut tips = node.tips();
        tips[local.index()] = Ledger::genesis(local);
        mine(&mut node, other, tips, 120 * i, &miner)?;
        if i < 8 {
            assert_eq!(receiver.balance(node.ledger(local))?.spendable, 0);
        }
    }
    let chain = node.ledger(local);
    assert_eq!(chain.next_payment_age(), 1);
    let status = node.side_confirmations(local, h)?;
    assert_eq!(status.total(), 10);
    assert_eq!(status.local, 1);
    assert_eq!(status.by_strand[side.index()], 1);
    assert_eq!(status.by_strand[other.index()], 8);
    assert_eq!(receiver.balance(chain)?.spendable, u128::from(net));
    let buyer = Wallet::new();
    let tx = receiver.send(chain, buyer.address(), net - 1, 1)?;
    assert!(
        tx.references()
            .any(|id| id.height == h && id.index == crate::protocol::FIRST_PAYMENT_INDEX)
    );
    node.submit(tx, 0)?;
    let time = (h + 1) * 120;
    let old = node.assemble(test_solution_for(stale, local), time, &miner)?;
    assert_eq!(old.master().payment_age(), SPEND_AGE);
    assert_eq!(old.transactions().count(), 0);
    let tips = node.tips();
    let paid = mine(&mut node, local, tips, time, &miner)?;
    assert_eq!(paid.master().payment_age(), 1);
    assert_eq!(paid.transactions().count(), 1);
    assert_eq!(
        buyer.balance(node.ledger(local))?.total,
        u128::from(net - 1)
    );
    Ok(())
}

#[test]
fn ten_equal_confirmations_release_payments_and_recheck_after_side_forks() -> Result<()> {
    let mut node = Node::new();
    let s = Strand::new(0)?;
    let side = Strand::new(1)?;
    let miner = Wallet::new();
    let buyer = Wallet::new();
    for h in 1..=60 {
        let tips = node.tips();
        mine(&mut node, s, tips, h * 120, &miner)?;
    }
    // This side prefix has no dependency on the upcoming payment. Its
    // short interval raises the next difficulty to 12. It still counts once.
    for time in [120, 130] {
        let tips = node.tips();
        mine(&mut node, side, tips, time, &miner)?;
    }
    assert_eq!(node.ledger(side).difficulty()?, 12);
    let mut rival = Node::with_history(node.history.clone());
    let first = miner.send(node.ledger(s), buyer.address(), 500, 1)?;
    node.submit(first, 0)?;
    let tips = node.tips();
    let first_paid = mine(&mut node, s, tips, 60 * 120 + 1, &miner)?;
    // Two qualifying side masters bring the third reward to 60.
    assert_eq!(first_paid.master().spend_ages().reward, 58);
    assert_eq!(node.side_confirmations(s, 61)?.total(), 1);
    assert_eq!(node.ledger(s).next_payment_age(), SPEND_AGE);
    assert!(buyer.send(node.ledger(s), miner.address(), 499, 1).is_err());

    // A higher difficulty on the funding strand cannot shorten the lock.
    let mut local = Node::with_history(node.history.clone());
    assert!(local.ledger(s).difficulty()? > 1);
    for h in 62..=70 {
        let tips = local.tips();
        mine(&mut local, s, tips, h * 120, &miner)?;
        let status = local.side_confirmations(s, 61)?;
        assert_eq!(status.local, h - 60);
        assert_eq!(status.total(), status.local);
        assert_eq!(local.ledger(s).next_payment_age(), SPEND_AGE);
        if h == 69 {
            assert_eq!(buyer.balance(local.ledger(s))?.spendable, 0);
        }
    }
    assert_eq!(buyer.balance(local.ledger(s))?.spendable, 500);

    for i in 1..=8 {
        let tips = node.tips();
        mine(&mut node, side, tips, 130 + i * 120, &miner)?;
        assert_eq!(node.side_confirmations(s, 61)?.total(), 1 + i);
        assert_eq!(node.ledger(s).next_payment_age(), SPEND_AGE);
    }
    assert_eq!(buyer.balance(node.ledger(s))?.spendable, 0);
    let stale = node.tips();

    // Either strand can supply the tenth confirmation.
    let mut mixed = Node::with_history(node.history.clone());
    mine(&mut mixed, s, stale, 62 * 120, &miner)?;
    let counts = mixed.side_confirmations(s, 61)?;
    assert_eq!(counts.local, 2);
    assert_eq!(counts.by_strand[side.index()], 8);
    assert_eq!(counts.total(), 10);
    assert_eq!(mixed.ledger(s).next_payment_age(), 2);
    assert_eq!(buyer.balance(mixed.ledger(s))?.spendable, 500);

    mine(&mut node, side, stale, 130 + 9 * 120, &miner)?;
    assert_eq!(node.ledger(s).next_payment_age(), 1);
    assert_eq!(node.side_confirmations(s, 61)?.total(), 10);
    assert_eq!(buyer.balance(node.ledger(s))?.spendable, 500);
    let tx = buyer.send(node.ledger(s), miner.address(), 499, 1)?;
    let id = tx.id();
    node.submit(tx, 0)?;
    let mut adversary = Packing::for_chain(node.ledger(s), node.ledger(s).weight_limit());
    adversary.ages = node.ledger(s).next_spend_ages();
    let forged = Block::assemble(
        test_solution_for(stale, s),
        62 * 120,
        miner.address(),
        adversary,
        &mut OsRng,
    )?;
    assert_eq!(
        node.accept_with(forged, &mut Work, 62 * 120),
        Err(super::TOO_FEW_CONFIRMATIONS)
    );
    assert_eq!(node.tips()[s.index()], stale[s.index()]);

    // Replace all nine confirming masters with an unrelated heavier branch.
    // Preview maturity and the pending pool must both roll back.
    let mut branch = Vec::new();
    for i in 1..=10 {
        let time = 130 + i * 120;
        let tips = rival.tips();
        branch.push(mine(&mut rival, side, tips, time, &miner)?);
    }
    let mut rolled = Node::with_history(node.history.clone());
    rolled.submit(node.public_transaction(s, &id).unwrap().clone(), 0)?;
    rolled.reorganize_with(side, 2, branch.clone(), &mut Work, 8000)?;
    assert_eq!(rolled.side_confirmations(s, 61)?.total(), 1);
    assert_eq!(rolled.ledger(s).next_payment_age(), SPEND_AGE);
    assert_eq!(buyer.balance(rolled.ledger(s))?.spendable, 0);
    assert!(rolled.public_transaction(s, &id).is_none());

    let tips = node.tips();
    let block = mine(&mut node, s, tips, 62 * 120, &miner)?;
    assert_eq!(block.master().payment_age(), 1);
    assert_eq!(block.transactions().count(), 1);
    assert!(
        node.reorganize_with(side, 2, branch, &mut Work, 8000)
            .is_err()
    );
    let ledger = node.ledger(s);
    assert!(buyer.scan_report(ledger)?.warning.is_none());
    assert!(miner.scan_report(ledger)?.warning.is_none());
    let replay = ledger.replay()?;
    let anchor = ledger.replay_anchor();
    assert_eq!(
        replay.verify_with(anchor, 8000, &mut Work).err(),
        Some(Error("early release requires verified side history"))
    );
    let verified = replay.verify_context(anchor, 8000, &mut Work, Some(&node.history))?;
    assert_eq!(verified.tip(), ledger.tip());
    node.set_slave_window(s, 0)?;
    let mut snapshot = vec![];
    let pins = node.snapshot(&mut snapshot)?;
    let mut restored = Node::restore_with(&mut snapshot.as_slice(), &pins, &mut Work, 8000)?;
    assert_eq!(restored.tips(), node.tips());
    assert_eq!(restored.ledger(s).next_payment_age(), 2);
    assert!(buyer.scan_report(restored.ledger(s))?.warning.is_none());
    restored.ledger(s).audit_trail()?;
    restored.ledger(s).audit_supply()?;

    // A higher funding difficulty cannot lengthen the wait either.
    let other = Strand::new(2)?;
    assert_eq!(restored.ledger(s).block_work(62), Some(2));
    for i in 1..=9 {
        let tips = restored.tips();
        assert_eq!(restored.ledger(other).difficulty()?, 1);
        mine(&mut restored, other, tips, 120 * i, &miner)?;
        assert_eq!(restored.side_confirmations(s, 62)?.total(), i + 1);
        let age = if i < 9 { 2 } else { 1 };
        assert_eq!(restored.ledger(s).next_payment_age(), age);
    }
    Ok(())
}

#[test]
fn long_indirect_paths_and_overlapping_dependencies_count_once() -> Result<()> {
    let mut node = Node::new();
    let local = Strand::new(0)?;
    let a = Strand::new(1)?;
    let b = Strand::new(2)?;
    let miner = Wallet::new();
    let genesis = node.tips();
    mine(&mut node, local, genesis, 120, &miner)?;
    let first = node.tips();
    mine(&mut node, a, first, 120, &miner)?;
    let bridge = node.tips();
    // Only the first block on b points to a. Later tickets deliberately
    // use old side tips. Their own parents still carry the dependency.
    for i in 1..=12 {
        let mut tips = genesis;
        tips[b.index()] = node.ledger(b).tip();
        if i == 1 {
            tips[a.index()] = bridge[a.index()];
        }
        mine(&mut node, b, tips, 120 * i, &miner)?;
    }
    let before = node.tips();
    let partial = node.side_confirmations(local, 1)?;
    assert_eq!(partial.total(), 14);
    assert_eq!(partial.by_strand[b.index()], 12);
    // One new ticket now has several paths to the same payment.
    mine(&mut node, a, before, 240, &miner)?;
    let status = node.side_confirmations(local, 1)?;
    assert_eq!(status.total(), 15);
    assert_eq!(status.by_strand.iter().sum::<u64>(), 14);
    // A ticket with a stale direct entry can still commit to b through a.
    let mut tips = genesis;
    tips[local.index()] = first[local.index()];
    tips[a.index()] = node.ledger(a).tip();
    let index = super::ConfirmationIndex::build(&node.history)?;
    for (ticket, expected) in [(first, 1), (bridge, 2), (before, 14), (tips, 15)] {
        let reached = index.ancestors(&node.history, &ticket).unwrap();
        assert_eq!(
            index.counts(reached, local, 1).iter().sum::<u64>(),
            expected
        );
    }
    Ok(())
}

#[test]
fn reward_release_requires_sixty_and_tracks_the_spending_ticket() -> Result<()> {
    use crate::protocol::{INITIAL_SUBSIDY, REWARD_AGE, SpendAges};

    let mut node = Node::new();
    let local = Strand::new(0)?;
    let side = Strand::new(1)?;
    let last = Strand::new(2)?;
    let miner = Wallet::new();
    let owner = Wallet::new();
    let receiver = Wallet::new();
    // Give the owner only the last reward of the 60-block bootstrap.
    for h in 1..=REWARD_AGE {
        let tips = node.tips();
        let beneficiary = if h == REWARD_AGE { &owner } else { &miner };
        let block = mine(&mut node, local, tips, 120 * h, beneficiary)?;
        assert_eq!(block.master().spend_ages(), SpendAges::default());
    }
    for i in 1..=58 {
        let tips = node.tips();
        let time = if i == 1 { 120 } else { 130 + (i - 2) * 120 };
        mine(&mut node, side, tips, time, &miner)?;
    }
    assert_eq!(node.ledger(side).block_work(3), Some(12));
    let stale = node.tips();
    assert_eq!(node.side_confirmations(local, 60)?.total(), 59);
    assert_eq!(node.ledger(local).next_spend_ages().reward, 2);
    assert_eq!(owner.balance(node.ledger(local))?.spendable, 0);
    assert_eq!(
        node.ledger(local).spend_pool()?.locked_rewards,
        INITIAL_SUBSIDY
    );

    // The final confirmation reaches the reward via the first side strand.
    let mut indirect = stale;
    indirect[local.index()] = Ledger::genesis(local);
    mine(&mut node, last, indirect, 120, &miner)?;
    assert_eq!(node.side_confirmations(local, 60)?.total(), 60);
    let chain = node.ledger(local);
    assert_eq!(chain.next_spend_ages().reward, 1);
    assert_eq!(chain.next_payment_age(), SPEND_AGE);
    assert_eq!(chain.spend_pool()?.locked_rewards, 0);
    assert_eq!(owner.balance(chain)?.spendable, u128::from(INITIAL_SUBSIDY));
    let tx = owner.send(chain, receiver.address(), 500, 1)?;
    let id = tx.id();
    let mut rolled = Node::with_history(node.history.clone());
    rolled.submit(tx.clone(), 0)?;
    node.submit(tx, 0)?;
    let old = node.assemble(test_solution_for(stale, local), 61 * 120, &miner)?;
    assert_eq!(old.master().spend_ages().reward, 2);
    assert_eq!(old.transactions().count(), 0);

    // Even an otherwise empty master cannot authorize an unearned release.
    let mut packing = Packing::for_chain(node.ledger(local), node.ledger(local).weight_limit());
    packing.ages.reward = 1;
    let invalid = Block::assemble(
        test_solution_for(stale, local),
        61 * 120,
        miner.address(),
        packing,
        &mut OsRng,
    )?;
    assert_eq!(
        node.accept_with(invalid, &mut Work, 61 * 120),
        Err(super::TOO_FEW_CONFIRMATIONS)
    );

    let mut rival = Node::new();
    let mut branch = vec![];
    for time in [120, 240] {
        let tips = rival.tips();
        branch.push(mine(&mut rival, last, tips, time, &miner)?);
    }
    rolled.reorganize_with(last, 0, branch.clone(), &mut Work, 8000)?;
    assert_eq!(rolled.side_confirmations(local, 60)?.total(), 59);
    assert_eq!(owner.balance(rolled.ledger(local))?.spendable, 0);
    assert!(rolled.public_transaction(local, &id).is_none());

    let tips = node.tips();
    let block = mine(&mut node, local, tips, 61 * 120, &miner)?;
    assert_eq!(block.master().spend_ages().reward, 1);
    assert_eq!(block.transactions().count(), 1);
    assert_eq!(receiver.balance(node.ledger(local))?.total, 500);
    assert!(
        node.reorganize_with(last, 0, branch, &mut Work, 8000)
            .is_err()
    );
    let chain = node.ledger(local);
    assert!(owner.scan_report(chain)?.warning.is_none());
    assert!(receiver.scan_report(chain)?.warning.is_none());
    assert_eq!(
        chain
            .replay()?
            .verify_with(chain.replay_anchor(), 8000, &mut Work)
            .err(),
        Some(Error("early release requires verified side history"))
    );
    node.set_slave_window(local, 0)?;
    let mut bytes = vec![];
    let pins = node.snapshot(&mut bytes)?;
    let restored = Node::restore_with(&mut bytes.as_slice(), &pins, &mut Work, 8000)?;
    let chain = restored.ledger(local);
    assert_eq!(chain.next_spend_ages().reward, 2);
    assert_eq!(chain.spend_pool()?.locked_rewards, INITIAL_SUBSIDY + 1);
    chain.audit_trail()?;
    chain.audit_supply()?;
    chain.audit_live_supply()?;
    Ok(())
}

#[test]
fn public_renewal_needs_only_one_wallet_and_an_ordinary_block_after_wrap() -> Result<()> {
    use crate::protocol::{MAX_HEIGHT, OutputId, REWARD_AGE, subsidy};
    use crate::transaction::{RENEWAL_FEE, Transaction, WorkLevel};

    let mut node = Node::new();
    let local = Strand::new(0)?;
    let side = Strand::new(1)?;
    let mut owner = Wallet::new();
    let receiver = Wallet::new();
    let miner = Wallet::new();
    let last = Block::assemble(
        test_solution_for(node.tips(), local),
        120,
        owner.address(),
        Packing::for_test(
            MAX_HEIGHT,
            crate::amount::DecimalScale::at_height(MAX_HEIGHT),
            600_000,
        ),
        &mut OsRng,
    )?;
    let id = OutputId {
        height: MAX_HEIGHT,
        index: 0,
    };
    let gross = last.master().reward_amount(id.index).unwrap();
    *node.history.ledger_mut(local) = Ledger::test_retained_close(last)?;
    node.history.index = super::ConfirmationIndex::build(&node.history)?;
    assert!(
        owner
            .renew_public(node.ledger(local), id, owner.address(), RENEWAL_FEE)
            .is_err()
    );
    // Mature the last retained coinbase while the new period is still empty.
    for i in 1..REWARD_AGE {
        let tips = node.tips();
        mine(&mut node, side, tips, 120 * i, &miner)?;
    }
    let view = node.ledger(local);
    let first = view.next_height();
    let before = view.supply();
    let previous = view.pool_balance(MAX_HEIGHT).unwrap();
    assert_eq!(owner.balance(view)?.spendable, 0);
    assert!(!view.ferry_registered(id));
    assert!(
        owner
            .renew(view, id, receiver.address(), RENEWAL_FEE, &owner, 1)
            .is_err()
    );
    assert!(
        receiver
            .renew_public(view, id, receiver.address(), RENEWAL_FEE)
            .is_err()
    );
    assert!(owner.renew_public(view, id, receiver.address(), 1).is_err());
    assert!(
        owner
            .renew_public(view, id, receiver.address(), gross)
            .is_err()
    );
    owner.set_work_level(WorkLevel::new(1)?);
    let tx = owner.renew_public(view, id, receiver.address(), RENEWAL_FEE)?;
    let bytes = tx.bytes();
    let tx = Transaction::from_bytes(&bytes)?;
    assert_eq!(tx.bytes(), bytes);
    assert_eq!(tx.public_renewal_amount(), Some(gross));
    assert_eq!(tx.work_level().level(), 1);
    assert_eq!(tx.migration(), gross);
    assert_eq!(tx.miner_fee(), RENEWAL_FEE);
    assert_eq!(tx.registration_burn(), 0);
    assert!(tx.renewal_commitment().is_none() && tx.ferry_certificate().is_none());
    assert_eq!(tx.references().count(), crate::RING_SIZE);
    assert_eq!(tx.images().count(), 1);
    assert_eq!(tx.outputs().len(), 1);
    view.validate_transaction(&tx)?;
    let other = owner.renew_public(view, id, owner.address(), RENEWAL_FEE + 1)?;
    node.submit(tx.clone(), 0)?;
    assert!(node.submit(other, 0).is_err());
    node.tick(600_000);
    assert!(node.public_transaction(local, &tx.id()).is_some());
    assert_eq!(node.public_ferries(local).count(), 0);
    let parent = node.ledger(local).clone();
    let tips = node.tips();
    let paid = mine(&mut node, local, tips, 240, &miner)?;
    crate::ledger::check_pruned_solo(&paid, &parent, &mut Work)?;
    assert_eq!(paid.transactions().next().unwrap().id(), tx.id());
    assert_eq!(paid.master().public_renewals(), 1);
    assert_eq!(paid.master().renewal_batches(), 0);
    assert!(paid.master().renewals().is_empty());
    assert_eq!(paid.reward(), subsidy(first) + RENEWAL_FEE);
    assert_eq!(paid.master().pool().burned(), 0);
    let chain = node.ledger(local);
    assert_eq!(chain.pool_balance(MAX_HEIGHT), Some(previous - gross));
    assert_eq!(chain.pool_balance(first), Some(subsidy(first) + gross));
    assert_eq!(chain.supply().remaining, before.remaining + subsidy(first));
    assert_eq!(chain.supply().burned, before.burned);
    assert!(
        owner
            .renew_public(chain, id, owner.address(), RENEWAL_FEE)
            .is_err()
    );
    assert!(chain.validate_transaction(&tx).is_err());
    assert_eq!(
        receiver.balance(chain)?.total,
        u128::from(gross - RENEWAL_FEE)
    );
    assert_eq!(receiver.balance(chain)?.spendable, 0);
    node.set_slave_window(local, 0)?;
    let chain = node.ledger(local);
    assert!(chain.block(first).is_none());
    assert!(!chain.ferry_confirmed_at(first, &tx.id()));
    assert!(chain.ferry_certificates_at(first)?.is_empty());
    assert_eq!(
        receiver.balance(chain)?.total,
        u128::from(gross - RENEWAL_FEE)
    );
    assert!(
        owner
            .renew_public(chain, id, owner.address(), RENEWAL_FEE)
            .is_err()
    );
    // Let the new receipt and the current decoys mature. Spend the net
    // payment from the pruned master through the ordinary wallet path.
    for i in 1..REWARD_AGE {
        let tips = node.tips();
        mine(&mut node, local, tips, 240 + 120 * i, &miner)?;
    }
    let chain = node.ledger(local);
    let net = gross - RENEWAL_FEE;
    assert_eq!(receiver.balance(chain)?.spendable, u128::from(net));
    let renewed = receiver.coins(chain)?[0].id;
    assert!(
        receiver
            .renew_public(chain, renewed, receiver.address(), RENEWAL_FEE)
            .is_err()
    );
    let beneficiary = Wallet::new();
    let payment = receiver.send(chain, beneficiary.address(), net - 1, 1)?;
    assert_eq!(payment.migration(), 0);
    assert_eq!(payment.public_renewal_amount(), None);
    node.submit(payment, 600_000)?;
    let tips = node.tips();
    mine(&mut node, local, tips, 240 + 120 * REWARD_AGE, &miner)?;
    assert_eq!(
        beneficiary.balance(node.ledger(local))?.total,
        u128::from(net - 1)
    );
    Ok(())
}

#[test]
fn last_payment_and_reward_mature_before_ferry_registration_after_wrap() -> Result<()> {
    use crate::protocol::{FIRST_PAYMENT_INDEX, MAX_HEIGHT, OutputId, REWARD_AGE};

    let mut node = Node::new();
    let local = Strand::new(0)?;
    let side = Strand::new(1)?;
    let miner = Wallet::new();
    let mut packing = Packing::for_test(
        MAX_HEIGHT,
        crate::amount::DecimalScale::at_height(MAX_HEIGHT),
        600_000,
    );
    let tx = crate::transaction::tests::closing_payment();
    assert!(packing.push_public(&tx, tx.bytes().len()));
    let last = Block::assemble(
        test_solution_for(node.tips(), local),
        120,
        miner.address(),
        packing,
        &mut OsRng,
    )?;
    *node.history.ledger_mut(local) = Ledger::test_retained_close(last)?;
    node.history.index = super::ConfirmationIndex::build(&node.history)?;
    let reward = OutputId {
        height: MAX_HEIGHT,
        index: 0,
    };
    let payment = OutputId {
        index: FIRST_PAYMENT_INDEX,
        ..reward
    };
    for i in 1..REWARD_AGE {
        let tips = node.tips();
        mine(&mut node, side, tips, 120 * i, &miner)?;
        let chain = node.ledger(local);
        let eligible =
            |id: OutputId| id.eligible_with(chain.next_height(), chain.next_spend_ages());
        assert_eq!(eligible(payment), i + 1 >= SPEND_AGE);
        assert_eq!(eligible(reward), i + 1 >= REWARD_AGE);
        if i + 1 == SPEND_AGE || i + 1 == REWARD_AGE {
            let mut early = Packing::for_chain(chain, chain.weight_limit());
            early.ages = chain.next_spend_ages();
            let stale = Block::assemble(
                test_solution_for(tips, local),
                240,
                miner.address(),
                early,
                &mut OsRng,
            )?;
            assert_eq!(
                node.history.check_spend_ages(stale.master()),
                Err(super::TOO_FEW_CONFIRMATIONS)
            );
        }
    }
    let view = node.ledger(local);
    let pass = miner.ferry_reservation(view, reward)?;
    assert_eq!(pass.output(), reward);
    assert!(Wallet::new().ferry_reservation(view, reward).is_err());
    assert!(miner.check_ferry(view, reward, 2).is_err());
    // The old reward itself cannot finance its registration.
    assert!(miner.register_ferry(view, vec![pass], 1).is_err());
    let tips = node.tips();
    let first = mine(&mut node, local, tips, 240, &miner)?;
    assert_eq!(first.master().payment_age(), 1);
    assert_eq!(first.master().spend_ages().reward, 1);
    assert_eq!(node.ledger(local).next_spend_ages().reward, 2);

    // Once a current reward matures, the owner can start a renewal and
    // resume the paid seat without creating a second registration.
    for i in REWARD_AGE..2 * REWARD_AGE - 1 {
        let tips = node.tips();
        mine(&mut node, side, tips, 120 * i, &miner)?;
    }
    let receiver = Wallet::new();
    let view = node.ledger(local);
    assert!(
        miner
            .renew(view, reward, receiver.address(), 1, &miner, 1)
            .is_err()
    );
    let plan = miner.renew(view, reward, receiver.address(), 2, &miner, 1)?;
    let tx = plan.registration().expect("unregistered output");
    assert_eq!(tx.fee(), 1);
    node.submit(tx.clone(), 0)?;
    let tips = node.tips();
    let paid = mine(&mut node, local, tips, 360, &miner)?;
    assert_eq!(paid.transactions().count(), 1);
    let view = node.ledger(local);
    assert!(view.ferry_registered(reward));
    assert!(miner.check_ferry(view, reward, 1).is_err());
    miner.check_ferry(view, reward, 2)?;
    let resume = miner.renew(view, reward, receiver.address(), 5, &miner, 2)?;
    assert!(resume.registration().is_none());
    assert_eq!(plan.seat(), resume.seat());

    // A confirmed seat never commits the owner to boarding. The same
    // input can still be spent independently, with its own signed fee.
    let burned = view.supply().burned;
    let public = miner.renew_public(view, reward, receiver.address(), 5)?;
    let gross = public.migration();
    node.submit(public, 0)?;
    let tips = node.tips();
    let settled = mine(&mut node, local, tips, 480, &miner)?;
    assert_eq!(settled.master().public_renewals(), 1);
    assert_eq!(settled.master().pool().miner_fees(), 5);
    let view = node.ledger(local);
    assert_eq!(view.supply().burned, burned);
    assert_eq!(receiver.balance(view)?.total, u128::from(gross - 5));
    assert!(view.ferry_registered(reward));
    assert!(miner.check_ferry(view, reward, 2).is_err());
    Ok(())
}

#[test]
fn first_reward_after_wrap_can_fund_the_second_master_without_renewals() -> Result<()> {
    use crate::protocol::{MAX_HEIGHT, TAIL_SUBSIDY};
    let mut node = Node::new();
    let local = Strand::new(0)?;
    let side = Strand::new(1)?;
    let miner = Wallet::new();
    let receiver = Wallet::new();
    *node.history.ledger_mut(local) =
        Ledger::test_parent_at_cut(local, MAX_HEIGHT, 0, Default::default())?;
    let tips = node.tips();
    let mut wrong = Packing::for_chain(node.ledger(local), node.ledger(local).weight_limit());
    wrong.ages.reward = 1;
    let wrong = Block::assemble(
        test_solution_for(tips, local),
        120,
        miner.address(),
        wrong,
        &mut OsRng,
    )?;
    assert_eq!(
        node.accept_with(wrong, &mut Work, 120),
        Err(super::TOO_FEW_CONFIRMATIONS)
    );
    let first = mine(&mut node, local, tips, 120, &miner)?;
    let h = first.height();
    assert_eq!(first.outputs().count(), 16);
    for i in 1..=59 {
        let tips = node.tips();
        mine(&mut node, side, tips, 120 * i, &miner)?;
        if i == 58 {
            assert_eq!(miner.balance(node.ledger(local))?.spendable, 0);
            let mut mixed = Node::with_history(node.history.clone());
            let tips = mixed.tips();
            mine(&mut mixed, local, tips, 240, &receiver)?;
            assert_eq!(mixed.ledger(local).next_spend_ages().reward, 2);
            assert_eq!(mixed.side_confirmations(local, h)?.total(), 60);
        }
    }
    let chain = node.ledger(local);
    assert_eq!(miner.balance(chain)?.spendable, u128::from(TAIL_SUBSIDY));
    let tx = miner.send(chain, receiver.address(), 100, 1)?;
    assert!(tx.references().all(|id| id.height == h && id.index < 16));
    node.submit(tx, 0)?;
    let tips = node.tips();
    let paid = mine(&mut node, local, tips, 240, &miner)?;
    assert_eq!(paid.height(), h + 1);
    assert_eq!(paid.master().payment_age(), SPEND_AGE);
    assert_eq!(paid.master().spend_ages().reward, 1);
    assert_eq!(paid.transactions().count(), 1);
    assert_eq!(receiver.balance(node.ledger(local))?.total, 100);
    assert_eq!(
        node.ledger(local).spend_pool()?.locked_rewards,
        TAIL_SUBSIDY + 1
    );
    Ok(())
}

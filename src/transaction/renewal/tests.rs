use super::*;
use crate::block::{Block, Packing};
use crate::output::Account;
use crate::pool::MasterPool;
use crate::protocol::{
    BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, next_height, previous_period,
    subsidy,
};
use crate::ticket::{VerifyWork, test_bound_solution, test_solution};
use crate::transaction::by_version;
use crate::transaction::tests::Chain;
use crate::wallet::Wallet;
use rand::seq::SliceRandom;

struct Work;
pub(super) const SPARSE_PLAN: FerryCertificate = FerryCertificate {
    seed_height: RETAIN + 2,
    plan: [5; 32],
    covered: BATCH_SIZE as u64,
    ferries: 1,
    partition: 0,
};
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

#[test]
fn ferry_fees_apply_to_each_registration_and_each_settled_member() -> Result<()> {
    check_payment_fee(1, 1)?;
    check_payment_fee(64, BATCH_SIZE)?;
    assert!(check_payment_fee(63, BATCH_SIZE).is_err());
    assert_eq!(MIN_BATCH_FEE, 128);
    let mut bids = [2; BATCH_SIZE];
    assert_eq!(batch_fee(&bids)?, 128);
    bids[0] = 3;
    assert_eq!(batch_fee(&bids)?, 129);
    bids[BATCH_SIZE - 1] = 1;
    assert_eq!(bids.iter().sum::<u64>(), 128);
    assert!(batch_fee(&bids).is_err());
    Ok(())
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
    assert!(split.outputs()[0].first_split);
    assert!(!split.outputs()[1].first_split);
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
            } else if start == MAX_HEIGHT - RETAIN {
                // Exercise a whole ferry from a single month across label wrap.
                start + 61 + m as u64
            } else {
                start + 61 + m as u64 * BLOCKS_PER_MONTH
            },
            index: FIRST_PAYMENT_INDEX + 2 * lane as u32,
        });
        for id in ring {
            let recipient = Account::generate(&mut OsRng);
            let value = 100 + participants.len() as u64;
            let (mut output, _) = Payment::ordinary(recipient.address(), value).seal(
                chain.strand(),
                DecimalScale::at_height(id.height),
                &mut OsRng,
            )?;
            output.first_split = split.outputs()[0].first_split;
            let record = output.record();
            assert!(RingRecord::from_bytes(&record.bytes())? == record);
            chain.outputs.insert(id, output);
            chain.seats.insert(id, FerryState::Registered);
            participants.push((
                chain.spend(&recipient, id, Action::Ordinary, Role::Ordinary),
                recipient.address(),
            ));
        }
        rings.push(ring);
    }
    let directory = Directory::checked(&chain, rings, SPARSE_PLAN.plan)?;
    Ok((chain, directory, participants))
}

#[test]
fn all_renewal_lanes_must_be_mature_on_the_same_ticket() -> Result<()> {
    let (mut chain, directory, _) = parents(0, false)?;
    chain.ages.payment = 2;
    assert!(Directory::checked(&chain, directory.rings.clone(), SPARSE_PLAN.plan).is_err());
    chain.ages.payment = 1;
    assert_eq!(
        Directory::checked(&chain, directory.rings, SPARSE_PLAN.plan)?.id,
        directory.id
    );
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

// Start with authenticated old ring records and no current-period funds.
fn renewal_node(chain: &Chain) -> Result<crate::node::Node> {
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
    Ok(node)
}

// Replay the first current rewards above a synthetic sealed parent. The
// registration fee comes from an unrelated payer's real spend. Only ticket
// hashing is stubbed here, not payment or registration verification.
fn paid_node(
    chain: &Chain,
    people: &[(Spend, Address)],
    payer: &Wallet,
    tip: u64,
) -> Result<crate::node::Node> {
    use crate::protocol::REWARD_AGE;
    let strand = chain.strand();
    let mut node = renewal_node(chain)?;
    for offset in 1..=REWARD_AGE {
        let now = (LOOP_START + offset) * 120;
        let block = node.assemble(test_solution(node.tips()), now, payer)?;
        node.accept_with(block, &mut Work, now)?;
    }
    let view = node.ledger(strand);
    let mut seats = people
        .iter()
        .map(|(spend, _)| FerryReservation::new(view, spend))
        .collect::<Result<Vec<_>>>()?;
    let burned = seats.len() as u64;
    let fee = burned + tip;
    assert!(
        payer
            .register_ferry(view, seats.clone(), burned - 1)
            .is_err()
    );
    seats.reverse();
    let tx = payer.register_ferry(view, seats, fee)?;
    let bytes = tx.bytes();
    let tx = Transaction::from_bytes(&bytes)?;
    assert_eq!(tx.bytes(), bytes);
    assert_eq!(tx.migration(), 0);
    assert_eq!(tx.fee(), fee);
    assert_eq!(tx.registration_burn(), burned);
    assert_eq!(tx.miner_fee(), tip);
    assert_eq!(tx.ferry_registrations().len(), people.len());
    assert!(
        tx.ferry_registrations()
            .windows(2)
            .all(|p| p[0].output() < p[1].output())
    );
    let mut underpaid = tx.clone();
    underpaid.core.fee = burned - 1;
    assert!(underpaid.effects(view).is_err());
    let mut duplicate = tx.clone();
    if let Projection::Registration(seats) = &mut duplicate.projection {
        seats[1] = seats[0];
    }
    assert!(duplicate.effects(view).is_err());
    // Each authorization is covered by the payer's signature as well.
    let mut stripped = tx.clone();
    stripped.projection = Projection::Current;
    assert!(stripped.verify(view).is_err());
    let mut effects = tx.effects(view)?;
    let mut twice = effects.clone();
    twice.images.clear();
    twice.keys.clear();
    assert_eq!(effects.merge(twice), Err(Error("conflicting ferry seat")));
    effects.forget(&tx);
    assert!(effects.seats.is_empty());
    let id = people[0].0.id;
    let now = view.next_height() * 120;
    node.submit(tx.clone(), 0)?;
    node.tick(600_000);
    assert_eq!(node.public_ferries(strand).count(), 0);
    assert!(!node.ledger(strand).ferry_registered(id));
    // Let the payer mine its own registration, including any extra bid.
    let block = node.assemble(test_solution(node.tips()), now, payer)?;
    assert_eq!(block.fees()?, fee);
    assert_eq!(block.transactions().count(), 1);
    assert_eq!(block.master().pool().burned(), burned);
    assert_eq!(block.master().pool().miner_fees(), tip);
    assert_eq!(block.reward(), subsidy(block.height()) + tip);
    assert_eq!(block.reward() + burned, subsidy(block.height()) + fee);
    assert!(
        block
            .master()
            .pool()
            .check_migrations(block.height(), [&stripped].into_iter())
            .is_err()
    );
    let before = node.ledger(strand).supply();
    crate::ledger::check_pruned_registration(&block, node.ledger(strand), people.len())?;
    node.accept_with(Block::from_bytes(&block.bytes())?, &mut Work, now)?;
    let view = node.ledger(strand);
    assert_eq!(view.supply().burned, before.burned + burned);
    assert_eq!(
        view.supply().remaining + fee,
        before.remaining + block.reward()
    );
    if tip > 0 {
        let actual = payer.balance(view)?.total;
        let gross = (REWARD_AGE + 1) * subsidy(block.height());
        assert_eq!(actual + u128::from(burned), u128::from(gross));
    }
    assert!(!view.ferry_confirmed_at(block.height(), &tx.id()));
    assert_eq!(view.ferry_seats().count(), people.len());
    assert!(
        view.ferry_registrations()
            .all(|(_, height)| height == block.height())
    );
    assert!(view.ferry_registered(id));
    assert_eq!(
        tx.effects(view).err(),
        Some(Error("seat already registered"))
    );
    assert!(FerryReservation::new(view, &people[0].0).is_err());
    let mut rival = view.clone();
    rival.set_slave_window(0)?;
    rival.begin_branch(view.height() - 1, view.height())?;
    assert_eq!(rival.supply(), before);
    assert!(!rival.ferry_registered(id));
    assert!(tx.effects(&rival).is_ok());
    // The registration block is only a snapshot. All 64 owners must
    // wait for a later master before they can know their assignment.
    assert!(view.matched_ferry(id)?.is_none());
    let mut pruned = view.clone();
    pruned.set_slave_window(0)?;
    let seed = node.assemble(test_solution(node.tips()), now + 120, payer)?;
    pruned.append(seed.clone(), &mut Work, now + 120)?;
    node.accept_with(seed, &mut Work, now + 120)?;
    let view = node.ledger(strand);
    let round = view.ferry_round()?.unwrap();
    assert_eq!(round.snapshot_height(), block.height());
    assert_eq!(round.seed_height(), view.height());
    assert_eq!(round.id(), pruned.ferry_round()?.unwrap().id());
    assert_eq!(round.group_count(), people.len() / BATCH_SIZE);
    if people.len() == BATCH_SIZE {
        let roster = view.matched_ferry(id)?.unwrap();
        assert_eq!(pruned.matched_ferry(id)?.unwrap().bytes(), roster.bytes());
        let proof = view.check_assignment(id, &roster)?;
        assert_eq!((proof.covered, proof.ferries), (64, 1));
        assert_eq!(proof.bytes().len(), 57);
        assert_eq!(FerryCertificate::from_bytes(&proof.bytes())?, proof);
        pruned.check_construction(proof, id, roster.directory())?;
        assert!(pruned.check_construction(proof, id, [0; 32]).is_err());
        for wrong in [
            FerryCertificate {
                covered: 65,
                ferries: 2,
                ..proof
            },
            FerryCertificate {
                ferries: 2,
                ..proof
            },
            FerryCertificate {
                plan: [7; 32],
                ..proof
            },
            FerryCertificate {
                partition: 1,
                ..proof
            },
            FerryCertificate {
                seed_height: proof.seed_height + 4,
                ..proof
            },
            FerryCertificate {
                seed_height: proof.seed_height - 1,
                ..proof
            },
        ] {
            assert!(
                view.check_construction(wrong, id, roster.directory())
                    .is_err()
            );
        }
        let signed = node.propose_ferry(round.id(), &roster)?;
        node.verify_ferry_proposal(&signed)?;
        assert!(node.propose_ferry([3; 32], &roster).is_err());
        let mut wallet_score = crate::node::FerryReputation::default();
        wallet_score.observe(&node, &signed, round.id(), &roster, id, true)?;
        assert_eq!(wallet_score.matched(), 1);
    }
    let mut fork = pruned.clone();
    fork.begin_branch(block.height(), view.height())?;
    assert_eq!(
        fork.ferry_registrations().collect::<Vec<_>>(),
        view.ferry_registrations().collect::<Vec<_>>()
    );
    assert!(fork.ferry_round()?.unwrap().id() != round.id());
    assert!(fork.matched_ferry(id)?.is_none());
    if people.len() == BATCH_SIZE {
        let proposal = node.propose_ferry(round.id(), &view.matched_ferry(id)?.unwrap())?;
        let proof = round.certificate(round.id()).unwrap();
        assert!(
            fork.check_construction(proof, id, proposal.roster().directory())
                .is_err()
        );
        proposal.check_view(&pruned)?;
        assert!(proposal.check_view(&fork).is_err());
        check_readiness(view, &pruned, &fork, &people[0].0, round.id())?;
    }
    Ok(node)
}

fn check_readiness(
    view: &Ledger,
    pruned: &Ledger,
    fork: &Ledger,
    spend: &Spend,
    partition: Hash,
) -> Result<()> {
    use crate::wallet::{FerryReadiness, READINESS_TTL_MS};
    let ready = FerryReadiness::for_spend(view, spend, partition, 1)?;
    let copy = FerryReadiness::from_bytes(&ready.bytes())?;
    assert_eq!(copy.output(), spend.id);
    assert_eq!(copy.partition(), partition);
    assert_eq!(
        copy.directory(),
        view.matched_ferry(spend.id)?.unwrap().directory()
    );
    assert_eq!(copy.strand(), view.strand());
    assert_eq!(copy.tip(), view.tip());
    assert_eq!(copy.issued_ms(), 1);
    copy.verify(view, 1)?;
    copy.verify(pruned, READINESS_TTL_MS)?;
    assert!(copy.verify(view, 0).is_err());
    assert!(copy.verify(view, READINESS_TTL_MS + 1).is_err());
    assert!(copy.verify(fork, 1).is_err());
    assert!(FerryReadiness::for_spend(view, spend, [3; 32], 1).is_err());
    assert!(FerryReadiness::for_spend(fork, spend, partition, 1).is_err());
    Ok(())
}

#[test]
fn ferry_registration_is_paid_confirmed_and_reversible() -> Result<()> {
    let (chain, _, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let mut node = paid_node(&chain, &people[..2], &Wallet::new(), 3)?;
    let strand = chain.strand();
    let view = node.ledger(strand);
    let seats = view.ferry_registrations().collect::<Vec<_>>();
    let round = view.ferry_round()?.unwrap().id();
    let miner = crate::wallet::Wallet::new();
    for _ in 0..crate::ledger::FERRY_ROUND_BLOCKS {
        let now = node.ledger(strand).next_height() * 120;
        let block = node.assemble(test_solution(node.tips()), now, &miner)?;
        assert_eq!(block.fees()?, 0);
        node.accept_with(block, &mut Work, now)?;
    }
    let next = node.ledger(strand);
    assert_ne!(next.ferry_round()?.unwrap().id(), round);
    assert_eq!(next.ferry_registrations().collect::<Vec<_>>(), seats);
    assert!(next.matched_ferry(people[0].0.id)?.is_none());
    Ok(())
}

// A fork with existing masters needs the matching ticket ancestry index.
fn node_on_branch(ledger: Ledger) -> Result<crate::node::Node> {
    let mut chains = Strand::all().map(Ledger::new);
    let index = ledger.strand().index();
    chains[index] = ledger;
    crate::node::Node::from_ledgers(chains)
}

fn check_signed_batch(start: u64) -> Result<()> {
    let (mut chain, mut dir, mut people) = parents(start, false)?;
    let miner = Wallet::new();
    let construction;
    let replay = if start != 0 {
        assert_eq!(chain.height, LOOP_START + 1);
        let parent = paid_node(&chain, &people, &miner, 0)?
            .ledger(chain.strand())
            .clone();
        chain.anchor = parent.period_anchor();
        chain.height = parent.next_height();
        chain.parent = parent.tip();
        chain.difficulty = parent.difficulty()?;
        chain.seats = parent
            .ferry_seats()
            .map(|id| (id, FerryState::Registered))
            .collect();
        assert!(
            people
                .iter()
                .all(|(s, _)| s.id.month() == people[0].0.id.month())
        );
        let roster = parent.matched_ferry(people[0].0.id)?.unwrap();
        construction = parent.check_assignment(people[0].0.id, &roster)?;
        let anchored = roster.checked(&parent)?;
        assert_ne!(anchored.id, dir.id);
        assert_eq!(
            Directory::checked(&chain, anchored.rings.clone(), construction.plan)?.id,
            roster.directory()
        );
        dir = anchored;
        Some(parent)
    } else {
        // Paid registrations in the first master, seed in the second.
        construction = SPARSE_PLAN;
        chain.height += 2;
        chain.ages.payment = 2;
        None
    };
    chain.construction = Some((construction, dir.id));
    let expected = people.iter().map(|(s, _)| s.opening.amount).sum::<u64>();
    let mut batch = RenewalBatch::new(dir.id);
    people.shuffle(&mut OsRng);
    assert_eq!(people.len(), BATCH_SIZE);
    // At rollover the payer mines both blocks. Route all proceeds back to
    // that wallet except one payment to the offline wallet tested below.
    if replay.is_some() {
        for (_, to) in &mut people {
            *to = miner.address();
        }
    }
    let receiver = Wallet::new();
    let bid = 7;
    let fees = bid + (BATCH_SIZE as u64 - 1) * RENEWAL_FEE;
    let net = people[0].0.units(chain.next_scale())? - bid;
    people[0].1 = Address::from_bytes(&receiver.address().bytes())?;
    for (spend, to) in people {
        let level = WorkLevel::new(u8::from(batch.count() == 0))?;
        let fee = if batch.count() == 0 { bid } else { RENEWAL_FEE };
        let sub = RenewalSubmission::make(&chain, &dir, spend, to, fee, level, construction)?;
        let bytes = sub.bytes();
        let copy = RenewalSubmission::from_bytes(&bytes)?;
        assert_eq!(copy.ferry_certificate(), construction);
        if batch.count() == 0 {
            assert!(copy.member.verify(&chain).is_err());
            let mut altered = bytes.clone();
            altered[copy.member.bytes().len()] ^= 1;
            assert!(RenewalSubmission::from_bytes(&altered).is_err());
            assert!(RenewalSubmission::from_bytes(&bytes[..bytes.len() - 1]).is_err());
            let mut other = RenewalBatch::new([0; 32]);
            assert!(other.push(&chain, copy.clone()).is_err());
        }
        if batch.count() == BATCH_SIZE - 1 {
            assert!(batch.close_with(&chain).is_err());
        }
        if let Some(view) = &replay {
            if batch.count() == 0 {
                let mut invalid = copy.clone();
                invalid.construction.ferries += 1;
                assert!(batch.append(view, invalid).is_err());
                assert_eq!(batch.count(), 0);
            } else if batch.count() == 1 {
                let mut mixed = copy.clone();
                mixed.construction.ferries += 1;
                assert_eq!(
                    batch.append(view, mixed),
                    Err(Error("mixed ferry certificates"))
                );
            }
            batch.append(view, copy)?;
        } else {
            batch.push(&chain, copy)?;
        }
        if batch.count() == 1 {
            assert!(batch.push(&chain, sub).is_err());
            assert_eq!(batch.count(), 1);
            assert!(batch.combine(&chain).is_err());
            assert!(batch.commitment().is_err());
        }
    }
    assert_eq!(batch.count(), BATCH_SIZE);
    assert!(batch.push(&chain, batch.members[0].clone()).is_err());
    let required = dir.rings[3][15];
    chain.seats.remove(&required);
    assert!(batch.close_with(&chain).is_err());
    chain.seats.insert(required, FerryState::Registered);
    // A bad contribution should fail before the 23-bit closing search.
    batch.members[0].share.value ^= 1;
    assert_eq!(
        batch.close_with(&chain),
        Err(Error("wrong aggregate funding amount"))
    );
    assert!(batch.commitment().is_err());
    batch.members[0].share.value ^= 1;
    // A competing parent at the same height misses this batch. The
    // collector can repeat the closing work with the same 64 members.
    chain.parent[0] ^= 1;
    batch.close_with(&chain)?;
    let old_id = batch.commitment()?;
    assert!(batch.close_with(&chain).is_err());
    chain.parent[0] ^= 1;
    assert!(batch.combine(&chain).is_err());
    batch.close_with(&chain)?;
    let commitment = batch.commitment()?;
    assert_ne!(commitment, old_id);
    let mut tips = Strand::all().map(Ledger::genesis);
    tips[chain.strand().index()] = chain.tip();
    let solution = test_bound_solution(tips, commitment);
    let signed = batch.combine(&chain)?;
    assert_eq!(signed.renewal_commitment(), Some(commitment));
    assert_eq!(signed.ferry_certificate(), Some(construction));
    let mut inflated = signed.clone();
    if let Projection::Batch(seal) = &mut inflated.projection {
        seal.construction.ferries += 1;
    }
    assert!(inflated.verify(&chain).is_err());
    let bytes = signed.bytes();
    // Both periods have identical byte costs for this set of 64
    // one-byte bids, without a supply reduction.
    assert_eq!(bytes.len(), by_version(712_248, 660_408));
    assert_eq!(batch.combine(&chain)?.bytes(), bytes);
    let mut retired = signed.projection.bytes();
    assert_eq!(retired[0], 8);
    retired[0] = 7;
    assert!(Projection::from_bytes(&retired).is_err());
    retired[0] = 5;
    assert!(Projection::from_bytes(&retired).is_err());
    let tx = Transaction::from_bytes(&bytes)?;
    assert_eq!(tx.bytes(), bytes);
    assert_eq!(tx.migration(), expected);
    for (i, row) in batch.members.iter().enumerate() {
        let member = &row.member;
        let rebuilt = tx.member(i, dir.id, member.fee(), member.core.stamp);
        assert_eq!(rebuilt.bytes(), member.bytes());
        assert!(rebuilt.core.inputs[0].pseudo == member.core.inputs[0].pseudo);
    }
    chain.parent[1] ^= 1;
    assert!(tx.verify(&chain).is_err());
    chain.parent[1] ^= 1;
    chain.difficulty += 1;
    assert!(tx.verify(&chain).is_err());
    chain.difficulty -= 1;
    chain.seats.remove(&required);
    assert_eq!(
        tx.verify(&chain).err(),
        Some(Error("unconfirmed or redeemed ferry seat"))
    );
    chain.seats.insert(required, FerryState::Redeemed);
    assert!(tx.verify(&chain).is_err());
    chain.seats.insert(required, FerryState::Registered);
    assert_eq!(tx.work_level().level(), 0);
    let mut weak_close = tx.clone();
    if let Projection::Batch(seal) = &mut weak_close.projection {
        let statement = closing_statement(&chain, dir.id, batch.prefix, construction)?;
        seal.closing_nonce = (0..=u32::MAX)
            .find(|&n| FerryWork::Close.check(&statement, n).is_err())
            .unwrap();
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
    let mut underpaid = tx.clone();
    if let Projection::Batch(seal) = &mut underpaid.projection {
        seal.fees[0] += 1;
        seal.fees[1] -= 1;
    }
    // Keep the header and total intact. One member still paid only one atom.
    assert!(Transaction::from_bytes(&underpaid.bytes()).is_err());
    assert_eq!(
        underpaid.verify(&chain).err(),
        Some(Error("payment fee outside monetary bounds"))
    );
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
    let mut packing = match &replay {
        Some(parent) => Packing::for_chain(parent, standard),
        None => Packing::for_test(height, chain.next_scale(), standard),
    };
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
    let block = Block::assemble(solution, height * 120, miner.address(), packing, &mut OsRng)?;
    let block = Block::from_bytes(&block.bytes())?;
    assert_eq!(block.master().spend_ages(), chain.ages);
    block
        .master()
        .verify(chain.parent, chain.difficulty, &mut Work)?;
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
    crate::ledger::check_pruned_batch(&block, replay.as_ref())?;
    assert_eq!(block.master().images().count(), BATCH_SIZE);
    assert_eq!(block.master().signed_payment_count(), BATCH_SIZE);
    assert_eq!(block.master().renewal_batches(), 1);
    assert_eq!(block.reward(), subsidy(height) + fees);
    assert_eq!(block.slave(0).unwrap().transactions()[0].id(), tx.id());
    let pool = block.master().pool();
    let pool = MasterPool::from_bytes(&pool.bytes())?;
    pool.check_migrations(height, std::iter::once(&tx))?;
    let burned = replay.as_ref().map_or(0, |parent| parent.supply().burned);
    let carry = (height - previous_period(height) - 1) * subsidy(height) - burned;
    assert_eq!(
        pool.deductions().collect::<Vec<_>>(),
        vec![(previous_period(height), expected), (height - 1, carry)]
    );
    assert_eq!(pool.created(), carry + expected + subsidy(height));
    assert_eq!(pool.fees(), fees);
    assert_eq!(pool.burned(), 0);
    assert_eq!(pool.miner_fees(), fees);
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
        let mut node = node_on_branch(replay.clone())?;
        node.connect(1, crate::relay::Direction::Outgoing)?;
        let stem = node.submit(tx.clone(), 0)?.expect("one outgoing stem");
        let txid = tx.id();
        use crate::node::FerryReputation;
        let roster = replay.matched_ferry(required)?.unwrap();
        let round = replay.ferry_round()?.unwrap().id();
        let proposal = node.propose_ferry(round, &roster)?;
        let mut history = FerryReputation::default();
        history.observe(&node, &proposal, round, &roster, required, true)?;
        history.submitted(strand, roster.directory(), height, txid);
        history.observe_public(
            strand,
            &FerryReputation::shared_public(&node, &node, strand),
        );
        assert_eq!(history.service(&replay).published, 0);
        assert_eq!(node.public_ferries(strand).count(), 0);
        let quiet = node.assemble(test_solution(node.tips()), height * 120, miner.address())?;
        assert_eq!(quiet.transactions().count(), 0);
        assert_eq!(quiet.coinbase().outputs().len(), 16);
        quiet.verify_payments(&replay)?;
        node.receive(1, stem.packet, 1)?;
        assert_eq!(
            node.public_ferries(strand).collect::<Vec<_>>(),
            vec![(txid, commitment)]
        );
        let visible = FerryReputation::shared_public(&node, &node, strand);
        assert_eq!(visible.len(), 1);
        assert!(
            FerryReputation::shared_public(&crate::node::Node::new(), &node, strand).is_empty()
        );
        history.observe_public(strand, &visible);
        let service = history.service(&replay);
        assert_eq!((service.published, service.settled), (BATCH_SIZE, 0));
        assert_eq!(history.signature_limit(&service, visible.len()), 1);
        assert!(!replay.ferry_confirmed_at(height, &txid));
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
        let earlier = replay.pool_balance(MAX_HEIGHT).unwrap();
        let rank = replay.rank(replay.height()).unwrap() + 1;
        let work = replay.work() + u128::from(replay.difficulty()?);
        assert!(replay.ferry_registered(required));
        replay.append(block, &mut Work, height * 120)?;
        assert_eq!(replay.ferry_state(required), Some(FerryState::Redeemed));
        assert_eq!(replay.ferry_seats().count(), 0);
        assert!(!batch.refresh(&replay));
        for window in [RETAIN, 0] {
            replay.set_slave_window(window)?;
            assert_eq!(replay.ferry_certificates_at(height)?, [construction]);
            assert_eq!(replay.supply().burned, BATCH_SIZE as u64);
            let service = history.service(&replay);
            assert_eq!(service.settled, BATCH_SIZE);
            assert_eq!(history.signature_limit(&service, 0), 1);
            assert_eq!(history.signature_limit(&service, 1), 2);
            assert!(replay.ferry_confirmed_at(height, &txid));
            assert!(!replay.ferry_confirmed_at(height, &commitment));
            assert!(!replay.ferry_confirmed_at(height - 1, &txid));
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
            // Count every coinbase, change output and passenger payout,
            // including the external payment. Mining both transactions
            // recovers every fee except one atom per registered seat.
            let subsidies = (height - previous_period(height)) * subsidy(height);
            let all_returns = miner.balance(&replay)?.total + u128::from(net);
            assert_eq!(
                all_returns + BATCH_SIZE as u128,
                u128::from(expected + subsidies)
            );
        }
        assert_eq!(replay.period_anchor(), chain.anchor);
        assert_eq!(replay.rank(MAX_HEIGHT), Some(0));
        assert_eq!(replay.rank(height), Some(rank));
        assert_eq!(replay.resolve_number(RETAIN + rank), Some(height));
        assert_eq!(replay.supply().remaining, before + subsidy(height));
        assert_eq!(replay.pool_balance(MAX_HEIGHT), Some(earlier - expected));
        assert_eq!(
            replay.pool_balance(height),
            Some(carry + expected + subsidy(height))
        );
        assert_eq!(replay.work(), work);
        let mut rewound = replay.clone();
        rewound.begin_branch(height - 1, height)?;
        assert!(batch.refresh(&rewound));
        let mut rival = rewound.clone();
        rival.begin_branch(height - 2, height)?;
        assert!(!batch.refresh(&rival));
        let mut fork = node_on_branch(rival)?;
        let now = (height - 1) * 120;
        let seed = fork.assemble(test_solution(fork.tips()), now, miner.address())?;
        fork.accept_with(seed, &mut Work, now)?;
        let replaced = fork.ledger(strand);
        assert_eq!(replaced.ferry_seats().count(), BATCH_SIZE);
        assert_ne!(replaced.tip(), rewound.tip());
        assert!(!batch.refresh(replaced));
        assert!(batch.close(replaced).is_err());
        assert_eq!(history.service(&rewound).settled, 0);
        assert!(!rewound.ferry_confirmed_at(height, &txid));
        assert_eq!(rewound.ferry_seats().count(), BATCH_SIZE);
        // After the next seed, the original round must still reconstruct
        // from the retained registrations. A new closure binds the new tip.
        let mut delayed = node_on_branch(rewound)?;
        for _ in 0..crate::ledger::FERRY_ROUND_BLOCKS {
            let now = delayed.ledger(strand).next_height() * 120;
            let empty = delayed.assemble(test_solution(delayed.tips()), now, miner.address())?;
            delayed.accept_with(empty, &mut Work, now)?;
        }
        let later = delayed.ledger(strand);
        assert_ne!(later.ferry_round()?.unwrap().id(), construction.plan);
        assert!(batch.refresh(later));
        assert!(batch.commitment().is_err());
        batch.close(later)?;
        assert_ne!(batch.commitment()?, commitment);
        let retargeted = batch.settle(later)?;
        assert_eq!(retargeted.ferry_certificate(), Some(construction));
        assert_ne!(retargeted.id(), txid);
        // Only a prefix of the retained period was supplied.
        assert!(replay.finish_branch(height).is_err());
        crate::node::maturity::tests::respend_renewal(replay, &receiver, net)?;
    }
    chain.height = 2 * RETAIN + 1;
    assert!(tx.verify(&chain).is_err());
    Ok(())
}

#[test]
fn public_renewal_of_a_private_receipt_can_confirm_at_the_last_height() -> Result<()> {
    let (mut chain, directory, mut people) = parents(RETAIN, true)?;
    chain.seats.clear();
    let (spend, _) = people.pop().unwrap();
    let recipient = Account::generate(&mut OsRng);
    chain.height = crate::protocol::expiry(spend.id.height)?;
    let gross = spend.units(chain.next_scale())?;
    assert_eq!(gross + 1, spend.opening.amount);
    let tx = renew_public(
        &chain,
        spend,
        directory.rings[LANES - 1],
        recipient.address(),
        5,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    assert!(tx.verify(&chain)?.seats.is_empty());
    assert_eq!(tx.public_renewal_amount(), Some(gross));
    assert_eq!(
        tx.outputs()[0]
            .open(&recipient, chain.strand(), Role::Ordinary)
            .unwrap()
            .amount,
        gross - 5
    );
    assert!(tx.core.inputs[0].conversion.is_some());
    let proof = tx.core.proofs[0].funding.as_bytes();
    let truncated = FundingProof::from_bytes(&proof[..proof.len() - 1])?;
    assert!(compact::verify(&chain, &tx, &truncated).is_err());
    chain.height = next_height(chain.height);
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
        SPARSE_PLAN,
    )?;
    let tx = RenewalSubmission::from_bytes(&sub.bytes())?.member;
    assert_eq!(tx.work_level().level(), 0);
    assert_eq!(tx.core.stamp.bits(), 0);
    let mut batch = RenewalBatch::new(dir.id);
    let mut underpaid = sub.clone();
    underpaid.member.core.fee = 1;
    assert!(RenewalSubmission::from_bytes(&underpaid.bytes()).is_err());
    assert_eq!(
        batch.push(&chain, underpaid),
        Err(Error("payment fee outside monetary bounds"))
    );
    assert_eq!(batch.count(), 0);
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
    let raw = compact::packed::unpack(&tx)?;
    let without_prior = compact::packed::pack(&raw[96..])?;
    assert!(compact::verify(&chain, &tx, &without_prior).is_err());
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
fn two_public_renewals_share_one_pool_debit_on_an_ordinary_randomx_ticket() -> Result<()> {
    use crate::ticket::{Candidate, RandomX};
    let (chain, directory, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = chain.strand();
    let mut node = renewal_node(&chain)?;
    let receiver = Wallet::new();
    let miner = Wallet::new();
    let mut gross = 0;
    let mut fees = 0;
    // Both independent owners happen to use the same set of passive decoys.
    for ((spend, _), fee) in people.into_iter().zip([2, 5]) {
        let tx = renew_public(
            node.ledger(strand),
            spend,
            directory.rings[0],
            receiver.address(),
            fee,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        gross += tx.migration();
        fees += tx.fee();
        node.submit(tx, 0)?;
    }
    node.tick(600_000);
    let view = node.ledger(strand);
    assert_eq!(view.ferry_seats().count(), 0);
    let mut engine = RandomX::new()?;
    let solution = win_ticket(Candidate::new(node.tips(), &mut OsRng), view, &mut engine)?;
    assert!(solution.ticket().renewals().is_empty());
    let now = view.next_height() * 120;
    let block = node.assemble(solution, now, &miner)?;
    assert_eq!(block.master().public_renewals(), 2);
    assert_eq!(block.master().renewal_batches(), 0);
    assert_eq!(
        block.master().pool().deductions().collect::<Vec<_>>(),
        [(LOOP_START, gross)]
    );
    assert_eq!(block.reward(), subsidy(block.height()) + fees);
    crate::ledger::check_pruned_solo(&block, view, &mut engine)?;
    node.accept(Block::from_bytes(&block.bytes())?, &mut engine, now)?;
    assert_eq!(
        receiver.balance(node.ledger(strand))?.total,
        u128::from(gross - fees)
    );
    Ok(())
}

#[test]
fn real_randomx_ticket_binds_closure_before_mining() -> Result<()> {
    use crate::ticket::{Candidate, RandomX};
    let node = crate::node::Node::new();
    let view = node.ledger(Strand::new(0)?);
    let mut engine = RandomX::new()?;
    let statement = closing_statement(view, [42; 32], [43; 32], SPARSE_PLAN)?;
    let (_, commitment) = FerryWork::Close.solve(&statement)?;
    let mut candidate = Candidate::new(node.tips(), &mut OsRng);
    candidate.bind_renewals(vec![commitment])?;
    let solution = win_ticket(candidate, view, &mut engine)?;
    assert_eq!(solution.ticket().renewals(), &[commitment]);
    let block = node.assemble(solution, 120, Account::generate(&mut OsRng).address())?;
    block
        .master()
        .verify(view.tip(), view.difficulty()?, &mut engine)?;
    Ok(())
}

#[test]
fn ferry_signatures_for_two_rosters_conflict_on_the_same_receipt() -> Result<()> {
    let (mut chain, directory, _) = parents(RETAIN, false)?;
    let owner = Account::generate(&mut OsRng);
    let beneficiary = Account::generate(&mut OsRng);
    let last = directory.rings[LANES - 1][0];
    let id = OutputId {
        index: last.index + 2,
        ..last
    };
    let (mut output, _) = Payment::ordinary(owner.address(), 123).seal(
        chain.strand(),
        DecimalScale::at_height(id.height),
        &mut OsRng,
    )?;
    output.first_split = chain.outputs[&last].first_split;
    chain.outputs.insert(id, output);
    chain.seats.insert(id, FerryState::Registered);

    // One extra registered source in month one. Both independently valid
    // rings contain the same owner's old output and differ by one decoy.
    let mut rings = directory.rings.clone();
    rings[LANES - 1][0] = id;
    let first = Directory::checked(&chain, rings.clone(), SPARSE_PLAN.plan)?;
    rings[LANES - 2][0] = last;
    let second = Directory::checked(&chain, rings, SPARSE_PLAN.plan)?;
    assert_ne!(first.id, second.id);
    let submit = |group: &Directory| {
        RenewalSubmission::make(
            &chain,
            group,
            chain.spend(&owner, id, Action::Ordinary, Role::Ordinary),
            beneficiary.address(),
            RENEWAL_FEE,
            WorkLevel::default(),
            SPARSE_PLAN,
        )
    };
    let a = submit(&first)?;
    let b = submit(&second)?;
    assert_ne!(a.id(), b.id());
    assert!(a.member.images().eq(b.member.images()));
    assert!(a.member.public_renewal_amount().is_none());
    // Choosing solo after registration still consumes the very same receipt.
    // Neither the disclosed amount nor the ring authorizes a second spend.
    let solo = renew_public(
        &chain,
        chain.spend(&owner, id, Action::Ordinary, Role::Ordinary),
        first.rings[LANES - 1],
        beneficiary.address(),
        RENEWAL_FEE,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    assert!(a.member.images().eq(solo.images()));
    assert!(
        a.member
            .serials()
            .map(|s| s.marker())
            .eq(solo.serials().map(|s| s.marker()))
    );
    let mut solo_effects = solo.verify(&chain)?;
    assert!(solo_effects.seats.is_empty());
    let mut one = RenewalBatch::new(first.id);
    let mut two = RenewalBatch::new(second.id);
    one.push(&chain, a)?;
    two.push(&chain, b)?;
    assert_eq!(
        solo_effects.merge(one.effects.clone()),
        Err(Error("duplicate key image"))
    );
    let mut combined = one.effects.clone();
    assert_eq!(
        combined.merge(two.effects),
        Err(Error("duplicate key image"))
    );
    Ok(())
}

fn check_ferry_cooperation(
    network: &mut crate::network::Network,
    mut advanced: crate::node::Node,
    view: &Ledger,
    seat: OutputId,
) -> Result<()> {
    use crate::network::FerryInvitation;
    let partition = view.ferry_round()?.unwrap().id();
    let roster = view.matched_ferry(seat)?.unwrap();
    let strand = view.strand();
    let invitation = network.invite_ferry(0, partition, &roster)?;
    let wire = invitation.bytes();
    let header = invitation.proposal().bytes().len();
    let receipt = 8 + 4 + 104;
    assert_eq!(wire.len(), header + 1 + 3 * receipt);
    let decoded = FerryInvitation::from_bytes(&wire)?;
    assert_eq!(decoded.bytes(), wire);
    for _ in 0..2 {
        assert_eq!(network.verify_ferry_invitation(1, 0, &decoded)?, 3);
    }
    assert!(network.verify_ferry_invitation(0, 1, &decoded).is_err());
    let mut extra = wire.clone();
    extra.push(0);
    assert!(FerryInvitation::from_bytes(&extra).is_err());
    assert!(FerryInvitation::from_bytes(&wire[1..]).is_err());
    let mut invalid = wire.clone();
    invalid[header] = u8::MAX;
    assert!(FerryInvitation::from_bytes(&invalid).is_err());
    let start = header + 1;
    invalid = wire.clone();
    invalid.copy_within(start..start + receipt, start + receipt);
    assert!(FerryInvitation::from_bytes(&invalid).is_err());

    // Wrong recipient, altered work, wrong signature, and a genuine receipt
    // for a different signed delivery of the very same assignment.
    let reject = |bytes: &[u8]| {
        assert!(
            FerryInvitation::from_bytes(bytes)
                .and_then(|packet| network.verify_ferry_invitation(0, 0, &packet))
                .is_err()
        );
    };
    for pos in [start, start + 8, start + 12, wire.len() - 1] {
        let mut changed = wire.clone();
        changed[pos] ^= 1;
        reject(&changed);
    }
    let fresh = network.invite_ferry(0, partition, &roster)?;
    let mut swapped = fresh.bytes();
    swapped[start..start + receipt].copy_from_slice(&wire[start..start + receipt]);
    reject(&swapped);
    let mut wrong_peer = wire.clone();
    wrong_peer.copy_within(start + 8..start + receipt, start + receipt + 8);
    reject(&wrong_peer);

    network.disconnect(0, 3)?;
    assert!(network.verify_ferry_invitation(1, 0, &decoded).is_err());
    let alone = network.invite_ferry(3, partition, &roster)?;
    assert_eq!(network.verify_ferry_invitation(3, 3, &alone)?, 0);
    assert!(network.verify_ferry_invitation(1, 3, &alone).is_err());
    network.connect(0, 3)?;

    // A new tip invalidates receipts even when the partition is unchanged.
    let now = view.next_height() * 120;
    let block = advanced.assemble(
        test_solution(advanced.tips()),
        now,
        crate::wallet::Wallet::new().address(),
    )?;
    advanced.accept_with(block, &mut Work, now)?;
    let next = advanced.ledger(strand);
    assert_eq!(next.ferry_round()?.unwrap().id(), partition);
    *network.node_mut(3)?.history.ledger_mut(strand) = next.clone();
    assert!(network.verify_ferry_invitation(1, 0, &decoded).is_err());
    let reduced = network.invite_ferry(0, partition, &roster)?;
    assert_eq!(network.verify_ferry_invitation(1, 0, &reduced)?, 2);
    assert!(network.verify_ferry_invitation(3, 0, &reduced).is_err());
    *network.node_mut(0)?.history.ledger_mut(strand) = next.clone();
    assert!(network.verify_ferry_invitation(0, 0, &decoded).is_err());
    for peer in [0, 3] {
        *network.node_mut(peer)?.history.ledger_mut(strand) = view.clone();
    }
    Ok(())
}

#[test]
fn ferry_wallet_builds_an_almost_full_roster_across_miners() -> Result<()> {
    use crate::network::Network;
    use crate::node::Node;
    use crate::wallet::{FerryCandidate, FerryReadiness, READINESS_TTL_MS};
    let (parent, _, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let original = paid_node(&parent, &people, &Wallet::new(), 0)?;
    let view = original.ledger(parent.strand()).clone();
    let mut network = Network::default();
    let strand = view.strand();
    let partition = view.ferry_round()?.unwrap().id();
    for peer in 0..=3 {
        let mut node = Node::new();
        *node.history.ledger_mut(strand) = view.clone();
        network.add(peer, node)?;
        if peer != 0 {
            network.connect(0, peer)?;
        }
    }
    let seat = people[63].0.id;
    check_ferry_cooperation(&mut network, original, &view, seat)?;
    let discover = |net: &Network| -> Result<FerryCandidate> {
        let mut candidates = FerryCandidate::discover(net, 0, strand, seat)?;
        assert_eq!(candidates.len(), 1);
        Ok(candidates.remove(0))
    };
    let signals = people
        .iter()
        .map(|(spend, _)| FerryReadiness::for_spend(&view, spend, partition, 0))
        .collect::<Result<Vec<_>>>()?;
    let empty = discover(&network)?;
    assert_eq!((empty.ready(), empty.observers()), (0, 0));
    assert!(
        network
            .ferry_proposal(1, strand, partition, signals[0].output())
            .is_none()
    );
    // Reports split between two miners do not constitute a ready collector.
    for (i, signal) in signals[..63].iter().enumerate() {
        let miner = 1 + (i % 2) as u64;
        assert_eq!(network.signal_ferry(0, Some(miner), signal)?, vec![miner]);
    }
    let split = discover(&network)?;
    let early = network
        .ferry_proposal(1, strand, partition, signals[0].output())
        .unwrap();
    network.node(1)?.verify_ferry_proposal(early)?;
    early.check_view(&view)?;
    let same = network
        .ferry_proposal(1, strand, partition, signals[2].output())
        .unwrap();
    assert_eq!(same.bytes(), early.bytes());
    assert_eq!(
        (split.unique_ready(), split.ready(), split.observers()),
        (63, 32, 2)
    );
    assert!(!split.missing_only_me());
    assert_eq!(split.best_receipts(), None);
    // Each miner receives the same authenticated seat. Duplicates count once.
    for signal in &signals[..63] {
        assert_eq!(network.signal_ferry(0, None, signal)?.len(), 4);
    }
    network.signal_ferry(0, None, &signals[0])?;
    let almost = discover(&network)?;
    assert_eq!(
        (almost.ready(), almost.unique_ready(), almost.observers()),
        (63, 63, 4)
    );
    assert!(almost.missing_only_me());
    assert_eq!(
        (almost.best_collector(), almost.best_receipts()),
        (Some(0), Some(3))
    );
    assert_eq!(almost.receipts_at(1), Some(1));
    // Three extra witnesses know no passenger notices. Their worked
    // receipts break the readiness tie, without increasing the seat count.
    for peer in 4..=6 {
        let mut node = Node::new();
        *node.history.ledger_mut(strand) = view.clone();
        network.add(peer, node)?;
        network.connect(1, peer)?;
    }
    let relayed = discover(&network)?;
    assert_eq!(
        (relayed.best_collector(), relayed.best_receipts()),
        (Some(1), Some(4))
    );
    assert_eq!((relayed.ready(), relayed.unique_ready()), (63, 63));
    let other = FerryCandidate::discover(&network, 0, strand, people[0].0.id)?;
    assert_eq!(other[0].other_ready(), 62);
    assert!(!other[0].missing_only_me());
    network.signal_ferry(0, None, &signals[63])?;
    // A wallet can narrow the recipients without changing the registered seat.
    network.signal_ferry(0, Some(2), &signals[63])?;
    let full = discover(&network)?;
    assert_eq!((full.ready(), full.best_collector()), (64, Some(2)));
    assert_eq!(full.ready_at(1), 63);
    assert_eq!(
        (full.best_receipts(), full.receipts_at(1)),
        (Some(1), Some(4))
    );
    assert!(!full.missing_only_me());
    assert_eq!(network.node(2)?.public_ferries(strand).count(), 0);
    network.disconnect(0, 2)?;
    assert_eq!(discover(&network)?.ready(), 63);
    network.connect(0, 2)?;
    assert_eq!(discover(&network)?.ready_at(2), 0);
    network.withdraw_ferry(0, strand, partition, people[1].0.id);
    assert_eq!(discover(&network)?.ready(), 62);
    network.tick(READINESS_TTL_MS / 2)?;
    let refresh = FerryReadiness::for_spend(&view, &people[0].0, partition, network.elapsed_ms())?;
    network.signal_ferry(0, None, &refresh)?;
    // Replayed old signals cannot supersede the newer one.
    assert!(network.signal_ferry(0, None, &signals[0])?.is_empty());
    network.tick(READINESS_TTL_MS / 2)?;
    assert_eq!(discover(&network)?.ready(), 1);
    network.tick(READINESS_TTL_MS / 2)?;
    assert_eq!(discover(&network)?.ready(), 0);
    assert!(
        network
            .ferry_proposal(1, strand, partition, signals[0].output())
            .is_none()
    );
    assert!(network.signal_ferry(0, None, &signals[0]).is_err());
    Ok(())
}

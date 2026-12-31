use super::*;
use crate::block::{Block, Packing};
use crate::ledger::Ledger;
use crate::output::Account;
use crate::protocol::RETAIN;
use crate::protocol::{
    BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, next_height, subsidy,
};
use crate::ticket::{VerifyWork, test_solution};
use crate::transaction::tests::Chain;
use crate::wallet::Wallet;
use rand_core::OsRng;

struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

// A sparse parent view with independent receipts, not an assertion that
// all intervening masters or the historical issuance were replayed.
fn parents(start: u64, reduced: bool) -> Result<(Chain, References, Vec<Spend>)> {
    let owner = Account::generate(&mut OsRng);
    let mut chain = Chain::new(61, 0, &owner);
    chain.outputs.clear();
    chain.height = next_height(start + RETAIN);
    chain.scale =
        DecimalScale::at_height(chain.height).with_shortfall(if reduced { 100 } else { 0 });
    let mut participants = vec![];
    // At the first rollover, include a payment from the very last master.
    // It needs the ticket's nine side confirmations even as a decoy.
    if start == 0 {
        chain.ages.payment = 1;
    }
    let ring = std::array::from_fn(|m| OutputId {
        height: if start == 0 && m == RING_SIZE - 1 {
            RETAIN
        } else if start == MAX_HEIGHT - RETAIN {
            // Exercise a complete renewal ring from a single month across label wrap.
            start + 61 + m as u64
        } else {
            start + 61 + m as u64 * BLOCKS_PER_MONTH
        },
        index: FIRST_PAYMENT_INDEX,
    });
    for id in ring {
        let recipient = Account::generate(&mut OsRng);
        let value = 100 + participants.len() as u64;
        let (output, _) = Payment::ordinary(recipient.address(), value).seal(
            chain.strand(),
            DecimalScale::at_height(id.height),
            &mut OsRng,
        )?;
        let record = output.record();
        assert!(RingRecord::from_bytes(&record.bytes())? == record);
        chain.outputs.insert(id, output);
        participants.push(chain.spend(&recipient, id, Action::Ordinary, Role::Ordinary));
    }
    Ok((chain, ring, participants))
}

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
            // The synthetic parent covers all 16 inputs. Their real
            // values are 100 through 115, below this public limit.
            .map(|(&id, out)| (id, (out.record(), 200)))
            .collect(),
    )?;
    Ok(node)
}

// Adjust the inner length as well. A malformed proof must be rejected
// by the statement reader before the node attempts verification.
fn check_renewal_size(tx: &Transaction, expected: usize) -> Result<()> {
    assert_eq!(tx.bytes().len(), expected);
    let proof = tx.core.proof.funding.as_bytes();
    for length in [proof.len() - 1, proof.len() + 1] {
        let mut bytes = proof.to_vec();
        bytes.resize(length, 0);
        let mut invalid = tx.clone();
        invalid.core.proof.funding = FundingProof::from_bytes(&bytes)?;
        assert_eq!(
            Transaction::from_bytes(&invalid.bytes()).err(),
            Some(Error("wrong plain payment size"))
        );
    }
    Ok(())
}

#[test]
fn solo_renewal_of_a_private_receipt_can_confirm_at_the_last_height() -> Result<()> {
    let (mut chain, ring, mut people) = parents(RETAIN, true)?;
    let spend = people.pop().unwrap();
    let recipient = Account::generate(&mut OsRng);
    chain.height = crate::protocol::expiry(spend.id.height)?;
    let gross = spend.units(chain.next_scale())?;
    assert_eq!(gross + 1, spend.opening.amount);
    let tx = renew_solo(
        &chain,
        spend,
        ring,
        recipient.address(),
        5,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    tx.verify(&chain)?;
    assert!(tx.is_renewal());
    assert_eq!(
        tx.outputs()[0]
            .open(&recipient, chain.strand(), Role::Ordinary)
            .unwrap()
            .amount,
        gross - 5
    );
    assert!(tx.core.inputs[0].conversion.is_some());
    let proof = tx.core.proof.funding.as_bytes();
    let truncated = FundingProof::from_bytes(&proof[..proof.len() - 1])?;
    assert!(compact::verify(&chain, &tx, &truncated).is_err());
    check_renewal_size(&tx, 15_306)?;
    chain.height = next_height(chain.height);
    assert!(tx.verify(&chain).is_err());
    Ok(())
}

#[test]
fn reduced_private_receipt_requires_both_remainder_and_credit_proofs() -> Result<()> {
    let (chain, ring, mut people) = parents(RETAIN, true)?;
    let spend = people.pop().unwrap();
    let receiver = Account::generate(&mut OsRng);
    let amount = spend.units(chain.next_scale())?;
    assert_eq!(amount + 1, spend.opening.amount);
    let tx = renew_solo(
        &chain,
        spend,
        ring,
        receiver.address(),
        RENEWAL_FEE,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let tx = Transaction::from_bytes(&tx.bytes())?;
    tx.verify(&chain)?;
    let mut weak = tx.clone();
    for nonce in 0..256 {
        weak.core.stamp = Stamp::from_bits((1 << 28) | nonce)?;
        if weak.check_sender_work().is_err() {
            break;
        }
    }
    assert_eq!(
        weak.verify(&chain).err(),
        Some(Error("invalid sender work"))
    );
    let [output] = tx.outputs() else {
        panic!("expected exactly one renewal output")
    };
    let received = output
        .open(&receiver, chain.strand(), Role::Ordinary)
        .unwrap();
    assert_eq!(received.amount, amount - RENEWAL_FEE);
    let proof = &tx.core.proof.funding;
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
fn two_solo_renewals_share_one_pool_debit_on_an_ordinary_randomx_ticket() -> Result<()> {
    use crate::ticket::{Candidate, RandomX};
    let (chain, ring, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = chain.strand();
    let mut node = renewal_node(&chain)?;
    let receiver = Wallet::new();
    let miner = Wallet::new();
    let mut gross = 0;
    let mut fees = 0;
    // Both independent owners happen to use the same set of passive decoys.
    for (spend, fee) in people.into_iter().zip([2, 5]) {
        gross += spend.units(node.ledger(strand).next_scale())?;
        let tx = renew_solo(
            node.ledger(strand),
            spend,
            ring,
            receiver.address(),
            fee,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        assert!(tx.is_renewal());
        assert_eq!(tx.private_reserve(node.ledger(strand))?, 200);
        let proof = tx.core.proof.funding.as_bytes().len();
        assert_eq!(proof, 7_918);
        assert_eq!(tx.bytes().len(), 10_414);
        println!(
            "solo v{} signed={} funding={proof} policy=1",
            VERSION,
            tx.bytes().len()
        );
        fees += tx.fee();
        node.submit(tx, 0)?;
    }
    node.tick(600_000);
    let view = node.ledger(strand);
    let mut engine = RandomX::new()?;
    let solution = win_ticket(Candidate::new(node.tips(), &mut OsRng), view, &mut engine)?;
    let now = view.next_height() * 120;
    let block = node.assemble(solution, now, &miner)?;
    assert_eq!(block.master().renewal_count(), 2);
    assert_eq!(
        block.master().pool().deductions().collect::<Vec<_>>(),
        [(LOOP_START, 400)]
    );
    assert_eq!(block.reward(), subsidy(block.height()) + fees);
    assert_eq!(gross, 201);
    let pool = block.master().pool();
    assert!(pool.has_reservations());
    let mut bytes = pool.bytes();
    bytes[7] ^= 0x80;
    let stripped = crate::pool::MasterPool::from_bytes(&bytes)?;
    assert!(!stripped.has_reservations());
    assert_eq!(stripped.created(), pool.created());
    assert_eq!(
        stripped.check_migrations(block.height(), 400, block.transactions()),
        Err(Error("incorrect reservation flag"))
    );
    assert!(
        block
            .master()
            .pool()
            .check_migrations(block.height(), gross, block.transactions())
            .is_err()
    );
    crate::ledger::check_pruned_solo(&block, view, &mut engine)?;
    node.accept(Block::from_bytes(&block.bytes())?, &mut engine, now)?;
    assert_eq!(
        receiver.balance(node.ledger(strand))?.total,
        u128::from(gross - fees)
    );
    Ok(())
}

#[test]
fn private_renewal_all_sixteen_positions_share_the_same_public_budget() -> Result<()> {
    let (parent, ring, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = parent.strand();
    let receiver = Wallet::new();
    let other = Wallet::new();
    let miner = Wallet::new();
    let fee = RENEWAL_FEE;
    let mut observation = None;
    let mut receipts = std::collections::BTreeSet::new();
    for (slot, spend) in people.into_iter().enumerate() {
        let mut node = renewal_node(&parent)?;
        let view = node.ledger(strand);
        assert_eq!(spend.id, ring[slot]);
        let gross = spend.units(view.next_scale())?;
        let tx = renew_solo(
            view,
            spend,
            ring,
            receiver.address(),
            fee,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        let wire = tx.bytes();
        let tx = Transaction::from_bytes(&wire)?;
        assert_eq!(tx.policy.bytes(), [10]);
        assert_eq!(tx.possible_sources(0), ring);
        assert_eq!(tx.private_reserve(view)?, 200);
        check_renewal_size(&tx, 10_414)?;
        let now = view.next_height() * 120;
        node.submit(tx, 0)?;
        node.tick(600_000);
        let block = node.assemble(test_solution(node.tips()), now, &miner)?;
        assert_eq!(block.transactions().count(), 1);
        let facts = (
            block.master().parent(),
            block.height(),
            block.reward(),
            block.master().pool().bytes(),
            wire.len(),
            block.bytes().len(),
            block.transactions().next().unwrap().fee(),
        );
        assert_eq!(observation.get_or_insert(facts.clone()), &facts);
        node.accept_with(Block::from_bytes(&block.bytes())?, &mut Work, now)?;
        node.set_slave_window(strand, 0)?;
        let view = node.ledger(strand);
        let received = receiver.balance(view)?.total;
        assert_eq!(received, u128::from(gross - fee));
        assert_eq!(other.balance(view)?.total, 0);
        assert!(receipts.insert(received));
        assert_eq!(view.spend_debit(block.height()).unwrap().previous, fee + 1);
    }
    assert_eq!(receipts, (98..=113).collect());
    Ok(())
}

// A sparse previous period and one other renewal leave 150 atoms
// of mature backing. At the first height the newest rewards are
// still locked. At the last height all old rewards have matured.
fn constrained_parent(
    parent: &Chain,
    earlier: OutputId,
    large: OutputId,
    closing: bool,
) -> Result<(Ledger, u64)> {
    use crate::protocol::REWARD_AGE;

    let imported = 40_000;
    let locked = if closing { 0 } else { REWARD_AGE - 1 };
    let mature = (RETAIN - locked) * subsidy(MAX_HEIGHT) + imported;
    let witnesses = parent.outputs.iter().map(|(&id, out)| {
        let limit = match id {
            x if x == earlier => mature - 150,
            x if x == large => 200,
            _ => 120,
        };
        (id, (out.record(), limit))
    });
    let mut view =
        Ledger::test_parent_at_cut(parent.strand(), MAX_HEIGHT, imported, witnesses.collect())?;
    if closing {
        view.test_before_renewal_cut()?;
    }
    let offset = if closing { RETAIN } else { 1 };
    assert_eq!(view.next_height(), LOOP_START + offset);
    let ages = view.next_spend_ages();
    assert!(view.renewals_fit(mature, ages, 0));
    assert!(!view.renewals_fit(mature + 1, ages, 0));
    Ok((view, mature))
}

// The same 100-atom source can fit or miss the last 150 atoms of
// room in a block. Only one passive decoy changes between the rings.
fn check_renewal_room(closing: bool) -> Result<()> {
    let (mut parent, ring, mut people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = parent.strand();
    let owner = Account::generate(&mut OsRng);
    let receiver = Account::generate(&mut OsRng);
    let extra = |offset| OutputId {
        height: ring[RING_SIZE - 1].height + offset,
        index: FIRST_PAYMENT_INDEX,
    };
    let large = extra(1);
    let earlier = extra(2);
    for (id, address) in [
        (ring[0], owner.address()),
        (large, Account::generate(&mut OsRng).address()),
        (earlier, Account::generate(&mut OsRng).address()),
    ] {
        let (output, _) = Payment::ordinary(address, 100).seal(
            strand,
            DecimalScale::at_height(id.height),
            &mut OsRng,
        )?;
        parent.outputs.insert(id, output);
    }

    let (view, mature) = constrained_parent(&parent, earlier, large, closing)?;
    let sign = |spend, last| -> Result<Transaction> {
        let mut ids = ring;
        ids[RING_SIZE - 1] = last;
        let tx = renew_solo(
            &view,
            spend,
            ids,
            receiver.address(),
            RENEWAL_FEE,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        let tx = Transaction::from_bytes(&tx.bytes())?;
        view.validate_transaction(&tx)?;
        Ok(tx)
    };
    let first = sign(people.remove(1), earlier)?;
    let source = || parent.spend(&owner, ring[0], Action::Ordinary, Role::Ordinary);
    let too_large = sign(source(), large)?;
    let fits = sign(source(), ring[RING_SIZE - 1])?;
    assert!(too_large.images().eq(fits.images()));
    assert_eq!(first.private_reserve(&view)?, mature - 150);
    assert_eq!(too_large.private_reserve(&view)?, 200);
    assert_eq!(fits.private_reserve(&view)?, 120);
    for tx in [&too_large, &fits] {
        let receipt = tx.outputs()[0]
            .open(&receiver, strand, Role::Ordinary)
            .unwrap();
        assert_eq!(receipt.amount, 98);
        assert_eq!(tx.bytes().len(), 10_414);
    }
    assert_eq!(
        view.check_payment_trail([&first, &too_large]),
        Err(Error("insufficient private renewal room"))
    );
    view.check_payment_trail([&first, &fits])?;
    let mut packing = Packing::for_ticket(&view, 0, false);
    assert!(packing.push_public(&first, first.bytes().len()));
    assert!(!packing.push_public(&too_large, too_large.bytes().len()));
    assert!(packing.push_public(&fits, fits.bytes().len()));
    Ok(())
}

#[test]
fn private_renewal_one_large_decoy_can_exhaust_remaining_room() -> Result<()> {
    check_renewal_room(false)?;
    check_renewal_room(true)
}

#[test]
fn private_renewal_backup_before_payment_recovers_after_the_cut() -> Result<()> {
    use crate::protocol::REWARD_AGE;
    let (parent, ring, people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let strand = parent.strand();
    let mut node = renewal_node(&parent)?;
    node.history.ledger_mut(strand).test_before_renewal_cut()?;
    let miner = Wallet::new();
    let receiver = Wallet::new();
    let backup = receiver.encrypt(b"disposable test keys")?;
    let spend = people.into_iter().next().unwrap();
    let original = spend.id;
    let chain = node.ledger(strand);
    let at = chain.next_height();
    assert!(at.is_multiple_of(RETAIN));
    let tx = renew_solo(
        chain,
        spend,
        ring,
        receiver.address(),
        RENEWAL_FEE,
        WorkLevel::default(),
        &mut OsRng,
    )?;
    let size = tx.bytes().len();
    drop(receiver);
    node.submit(tx.clone(), 0)?;
    node.tick(600_000);
    let time = at * 120;
    let block = node.assemble(test_solution(node.tips()), time, &miner)?;
    assert_eq!(block.transactions().count(), 1);
    let chain = node.history.ledger_mut(strand);
    chain.test_close_sparse_period(Block::from_bytes(&block.bytes())?, &mut Work)?;
    chain.set_slave_window(0)?;
    assert!(chain.block(at).is_none());
    assert!(chain.record(original).is_none());
    assert!(chain.validate_transaction(&tx).is_err());
    let restored = Wallet::decrypt(&backup, b"disposable test keys")?;
    let fresh = OutputId {
        height: at,
        index: FIRST_PAYMENT_INDEX,
    };
    assert_eq!(restored.balance(chain)?.total, 98);
    assert_eq!(chain.renewal_limit(fresh), Some(198));
    assert_ne!(chain.renewal_limit(fresh), Some(98));

    // Let the new receipt and all fifteen passive decoys mature, then
    // authorize a second renewal without access to the first sender.
    for i in 1..REWARD_AGE {
        let chain = node.ledger(strand);
        let packing = Packing::for_chain(chain, chain.weight_limit());
        let now = time + i * 120;
        let block = Block::assemble(
            test_solution(node.tips()),
            now,
            miner.address(),
            packing,
            &mut OsRng,
        )?;
        node.history
            .ledger_mut(strand)
            .append(block, &mut Work, now)?;
    }
    let chain = node.ledger(strand);
    let final_owner = Wallet::new();
    let next = restored.renew(chain, fresh, final_owner.address(), RENEWAL_FEE)?;
    chain.validate_transaction(&next)?;
    assert_eq!(next.bytes().len(), size);
    assert!(next.is_renewal());
    assert_ne!(tx.images().next(), next.images().next());
    assert_ne!(
        tx.serials().next().unwrap().marker(),
        next.serials().next().unwrap().marker()
    );
    let mut packing = Packing::for_chain(chain, chain.weight_limit());
    assert!(packing.push_public(&next, size));
    let now = time + REWARD_AGE * 120;
    let block = Block::assemble(
        test_solution(node.tips()),
        now,
        miner.address(),
        packing,
        &mut OsRng,
    )?;
    let chain = node.history.ledger_mut(strand);
    chain.append(block, &mut Work, now)?;
    assert_eq!(restored.balance(chain)?.total, 0);
    assert_eq!(final_owner.balance(chain)?.total, 96);
    Ok(())
}

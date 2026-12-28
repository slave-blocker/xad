// The parent is synthetic, as in the repository's paid registration tests.
// Mine the actual opening and competitors with native RandomX.
use super::*;
use crate::ledger::opening::{Claim, check_cached_slots, qualifies};
use crate::node::Node;
use crate::ticket::{Candidate, RandomX};

fn fixture() -> Result<(Node, Node, Vec<(Spend, Address)>)> {
    let (mut parent, _, mut people) = parents(MAX_HEIGHT - RETAIN, false)?;
    let (mut extra, _, mut more) = parents(MAX_HEIGHT - RETAIN, false)?;
    for (spend, _) in &mut more {
        let output = extra.outputs.remove(&spend.id).unwrap();
        spend.id.index += 16;
        assert!(parent.outputs.insert(spend.id, output).is_none());
    }
    let strand = parent.strand();
    let (mut node, payer) = paid_node_and_payer(&parent, &people)?;
    let view = node.ledger(strand);
    assert!(view.next_opening()?.is_none());
    let bookings = more
        .iter()
        .map(|(spend, _)| FerryReservation::new(view, spend))
        .collect::<Result<Vec<_>>>()?;
    let tx = payer.register_ferry(view, bookings, BATCH_SIZE as u64)?;
    node.submit(tx, 600_000)?;
    node.tick(1_200_000);
    let mut before_draw = Node::new();
    for step in 1..=4 {
        if step == 4 {
            before_draw.history = node.history.clone();
        }
        let now = node.ledger(strand).next_height() * 120;
        let block = node.assemble(test_solution(node.tips()), now, &payer)?;
        node.accept_with(block, &mut Work, now)?;
        assert_eq!(node.ledger(strand).next_opening()?.is_some(), step == 4);
    }
    people.extend(more);
    Ok((node, before_draw, people))
}

fn mine(
    node: &Node,
    view: &Ledger,
    engine: &mut RandomX,
    candidate: Candidate,
    payee: Address,
) -> Result<Block> {
    let solution = win_ticket(candidate, view, engine)?;
    let block = node.assemble(solution, view.next_height() * 120, payee)?;
    Block::from_bytes(&block.bytes())
}

fn reject(chain: &Ledger, block: Block, engine: &mut RandomX, reason: &'static str) {
    let mut fork = chain.clone();
    let before = (fork.tip(), fork.supply());
    assert_eq!(
        fork.append(block, engine, chain.next_height() * 120),
        Err(Error(reason))
    );
    assert_eq!((fork.tip(), fork.supply()), before);
}

// Replacing the draw changes the plan even though the same receipts fill
// slot zero. Recheck the reviewed choice before allowing any signature.
fn replaced_draw(
    mut fork: Node,
    parent: &Ledger,
    reviewed: &MinedChoice,
    id: OutputId,
    engine: &mut RandomX,
    address: Address,
) -> Result<()> {
    let strand = parent.strand();
    assert_eq!(fork.ledger(strand).next_height(), parent.height());
    let time = parent.height() * 120;
    let seed = fork.assemble(test_solution(fork.tips()), time, address)?;
    fork.accept_with(seed, &mut Work, time)?;
    let view = fork.ledger(strand);
    assert_ne!(view.tip(), parent.tip());
    let mut candidate = Candidate::new(fork.tips(), &mut OsRng);
    assert_eq!(candidate.bind_opening(view)?.slot, 0);
    let block = mine(&fork, view, engine, candidate, address)?;
    fork.accept(block, engine, time + 120)?;
    let active = fork.ledger(strand);
    check_cached_slots(active)?;
    assert_eq!(active.supply().ferry_issued, 1);
    assert_eq!(
        reviewed.checked(active, id).err(),
        Some(Error("mined choice changed since review"))
    );
    MinedChoice::review(active, 0, 1, id)?.checked(active, id)?;
    println!("Replacing the seed and mining slot zero again invalidated the old wallet review.");
    Ok(())
}

fn check_plan(
    view: &Ledger,
    plan: Hash,
    mut people: Vec<(Spend, Address)>,
) -> Result<(Transaction, RenewalBatch)> {
    let group = view.mined_opening(0)?;
    assert_eq!(group.plan, plan);
    let (owner, to) = people.pop().unwrap();
    let id = owner.id;
    let mut counts = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    let mut directories = BTreeSet::new();
    let mut choices = Vec::new();
    for a in 1..=127 {
        for side in 0..=1 {
            let roster = group.roster(view, a, side)?;
            let dir = roster.checked_with(view, plan)?;
            dir.check_registered(view)?;
            assert!(directories.insert(dir.id));
            let ids = roster
                .seats()
                .iter()
                .map(FerrySeat::output)
                .collect::<Vec<_>>();
            for (i, &x) in ids.iter().enumerate() {
                *counts.entry(x).or_insert(0) += 1;
                for &y in &ids[i + 1..] {
                    *pairs.entry((x, y)).or_insert(0) += 1;
                }
            }
            if ids.contains(&id) {
                choices.push(dir);
            }
        }
    }
    assert_eq!(counts.len(), 128);
    assert!(counts.values().all(|n| *n == 127));
    assert_eq!(pairs.len(), 8128);
    assert!(pairs.values().all(|n| *n == 63));
    assert_eq!((directories.len(), choices.len()), (254, 127));
    let reviewed = MinedChoice::review(view, 0, 1, id)?;
    assert_eq!(reviewed.roster().directory(), choices[0].id);
    assert!(MinedChoice::review(view, 0, 0, id).is_err());
    assert!(MinedChoice::review(view, 0, 128, id).is_err());
    let row = RenewalSubmission::for_opening(
        view,
        &reviewed,
        owner,
        to,
        RENEWAL_FEE,
        WorkLevel::default(),
    )?;
    for (i, dir) in choices.iter().enumerate() {
        let mut batch = RenewalBatch::new(dir.id);
        assert_eq!(batch.append(view, row.clone()).is_ok(), i == 0);
    }
    println!("Rebuilt 254 distinct directories. 127 per seat. All 8128 pairs occur 63 times.");
    println!("One actual renewal signature fits 1 directory and fails for the other 126.");
    let chosen = &choices[0];
    let mut batch = RenewalBatch::new(chosen.id);
    batch.append(view, row)?;
    for (owner, to) in people {
        if chosen.rings.iter().flatten().any(|id| *id == owner.id) {
            let member = RenewalSubmission::for_opening(
                view,
                &reviewed,
                owner,
                to,
                RENEWAL_FEE,
                WorkLevel::default(),
            )?;
            batch.append(view, member)?;
        }
    }
    assert_eq!(batch.count(), 64);
    batch.close_with(view)?;
    let tx = batch.combine(view)?;
    assert_eq!(tx.renewal_commitment(), Some(batch.commitment()?));
    tx.verify(view)?;
    Ok((Transaction::from_bytes(&tx.bytes())?, batch))
}

// Repeat the closing work on the original parent. The 64 authorizations
// remain bound to the same directory. This competing block attempts to
// redeem the receipts in the very master that would earn the bonus.
fn reject_simultaneous(
    mut alternate: Node,
    mut batch: RenewalBatch,
    engine: &mut RandomX,
    address: Address,
) -> Result<()> {
    let strand = Strand::new(0)?;
    let parent = alternate.ledger(strand);
    assert!(batch.refresh(parent));
    batch.close_with(parent)?;
    let mut candidate = Candidate::new(alternate.tips(), &mut OsRng);
    candidate.prepare_opening(parent)?;
    candidate.bind_renewals(vec![batch.commitment()?])?;
    let tx = batch.combine(parent)?;
    alternate.submit(tx, 1_200_000)?;
    alternate.tick(1_800_000);
    let parent = alternate.ledger(strand);
    let block = mine(&alternate, parent, engine, candidate, address)?;
    assert_eq!(block.master().renewal_batches(), 1);
    assert_eq!(block.master().pool().premium(), 1);
    reject(parent, block, engine, "opening conflicts with redemption");
    println!("Rejected a mined block combining the opening with 64 same-group redemptions.");
    Ok(())
}

fn settle(
    node: &mut Node,
    tx: Transaction,
    engine: &mut RandomX,
    opening_address: Address,
    plan: Hash,
) -> Result<()> {
    let strand = Strand::new(0)?;
    let settlement_miner = Account::generate(&mut OsRng);
    let address = settlement_miner.address();
    assert_ne!(address.bytes(), opening_address.bytes());
    let mut candidate = Candidate::new(node.tips(), &mut OsRng);
    candidate.bind_renewals(vec![tx.renewal_commitment().unwrap()])?;
    let id = tx.id();
    node.submit(tx, 1_200_000)?;
    node.tick(1_800_000);
    let block = mine(node, node.ledger(strand), engine, candidate, address)?;
    let h = block.height();
    assert_eq!(block.master().renewal_batches(), 1);
    assert_eq!(block.fees()?, 128);
    assert_eq!(block.reward(), subsidy(h) + 128);
    assert_eq!(block.master().pool().premium(), 0);
    let received = block
        .coinbase()
        .outputs()
        .iter()
        .map(|out| {
            out.open(&settlement_miner, strand, Role::Ordinary)
                .unwrap()
                .amount
        })
        .sum::<u64>();
    assert_eq!(received, subsidy(h) + 128);
    node.accept(block, engine, h * 120)?;
    let final_view = node.ledger(strand);
    check_cached_slots(final_view)?;
    assert!(final_view.ferry_confirmed_at(h, &id));
    assert_eq!(final_view.ferry_seats().count(), 64);
    assert_eq!(final_view.supply().ferry_issued, 1);
    assert!(final_view.next_opening()?.is_none());
    let group = final_view.mined_opening(0)?;
    assert_eq!(group.plan, plan);
    let mut left = 0;
    for normal in 1..=127 {
        for side in 0..=1 {
            left += usize::from(group.roster(final_view, normal, side).is_ok());
        }
    }
    assert_eq!(left, 1);
    println!("64 signers settled a pinned directory after a round change. 128 atoms in fees.");
    println!("A separate settlement miner opened {received} atoms with no new premium.");
    println!("One complementary roster remains. The cumulative premium is still one atom.");
    Ok(())
}

#[test]
fn mined_opening_premium() -> Result<()> {
    let (mut node, before_draw, people) = fixture()?;
    let mut simultaneous = Node::new();
    simultaneous.history = node.history.clone();
    let strand = Strand::new(0)?;
    let chain = node.ledger(strand).clone();
    assert_eq!(chain.ferry_seats().count(), 128);
    check_cached_slots(&chain)?;
    let plan = chain.next_opening()?.unwrap();
    assert!(chain.mined_opening(0).is_err());
    let first = people[0].0.id;
    assert!(MinedChoice::review(&chain, 0, 1, first).is_err());
    let miner = Account::generate(&mut OsRng);
    let address = miner.address();
    let mut engine = RandomX::new()?;
    let no = mine(
        &node,
        &chain,
        &mut engine,
        Candidate::new(node.tips(), &mut OsRng),
        address,
    )?;
    let mut candidate = Candidate::new(node.tips(), &mut OsRng);
    let claim = candidate.bind_opening(&chain)?;
    assert_eq!(claim.slot, 0);
    let key = candidate.test_key();
    let job = plan.job(&chain, &key);
    assert!(qualifies(job, claim.nonce));
    let conflict = BTreeMap::from([(people[0].0.id, FerryState::Redeemed)]);
    assert_eq!(
        chain.check_ferry_opening(claim, &key, &conflict),
        Err(Error("opening conflicts with redemption"))
    );
    let paid = mine(&node, &chain, &mut engine, candidate, address)?;
    assert_eq!(paid.bytes().len(), no.bytes().len() + 8);
    let base = subsidy(paid.height());
    assert_eq!(no.reward(), base);
    assert_eq!(paid.reward(), base + 1);
    assert_eq!(paid.transactions().count(), 0);
    assert_eq!(paid.fees()?, 0);
    assert_eq!(paid.coinbase().amount(), base + 1);
    let received = paid
        .coinbase()
        .outputs()
        .iter()
        .map(|out| out.open(&miner, strand, Role::Ordinary).unwrap().amount)
        .sum::<u64>();
    assert_eq!(received, base + 1);
    assert_eq!(
        paid.master().pool().created(),
        no.master().pool().created() + 1
    );
    println!(
        "Real RandomX. Ordinary reward {base}, certified reward {received}, fees 0. No user payment."
    );
    println!(
        "Master plus bodies: {} bytes without a claim and {} bytes with one.",
        no.bytes().len(),
        paid.bytes().len()
    );
    let mut bad = Candidate::new(node.tips(), &mut OsRng);
    let bad_job = plan.job(&chain, &bad.test_key());
    let nonce = (0..=u32::MAX).find(|n| !qualifies(bad_job, *n)).unwrap();
    bad.set_test_claim(strand, Claim { slot: 0, nonce });
    reject(
        &chain,
        mine(&node, &chain, &mut engine, bad, address)?,
        &mut engine,
        "bad opening work",
    );
    let mut wrong = Candidate::new(node.tips(), &mut OsRng);
    wrong.set_test_claim(strand, Claim { slot: 1, nonce: 0 });
    reject(
        &chain,
        mine(&node, &chain, &mut engine, wrong, address)?,
        &mut engine,
        "wrong opening slot",
    );
    let mut other = Candidate::new(node.tips(), &mut OsRng);
    other.set_test_claim(Strand::new(1)?, claim);
    let foreign = mine(&node, &chain, &mut engine, other, address)?;
    assert_eq!(foreign.reward(), base);
    assert_eq!(foreign.master().pool().premium(), 0);
    let now = paid.height() * 120;
    let mut second = chain.clone();
    second.set_slave_window(0)?;
    second.append(paid.clone(), &mut engine, now)?;
    node.accept(paid.clone(), &mut engine, now)?;
    let accepted = node.ledger(strand);
    check_cached_slots(accepted)?;
    assert_eq!(accepted.tip(), second.tip());
    assert_eq!(accepted.supply(), second.supply());
    assert_eq!(accepted.supply().issued, chain.supply().issued + base + 1);
    assert_eq!(
        accepted.supply().remaining,
        chain.supply().remaining + base + 1
    );
    assert_eq!(accepted.supply().ferry_issued, 1);
    assert_eq!(accepted.ferry_seats().count(), 128);
    assert_eq!(accepted.mined_opening(0)?.plan, plan.plan);
    assert_eq!(second.mined_opening(0)?.plan, plan.plan);
    assert!(accepted.next_opening()?.is_none());
    let reviewed = MinedChoice::review(accepted, 0, 1, first)?;
    reviewed.checked(&second, first)?;
    replaced_draw(before_draw, &chain, &reviewed, first, &mut engine, address)?;
    let mut duplicate = Candidate::new(node.tips(), &mut OsRng);
    duplicate.set_test_claim(strand, claim);
    reject(
        accepted,
        mine(&node, accepted, &mut engine, duplicate, address)?,
        &mut engine,
        "no new ferry coverage",
    );
    second.begin_branch(chain.height(), paid.height())?;
    assert_eq!(second.supply(), chain.supply());
    check_cached_slots(&second)?;
    assert_eq!(second.next_opening()?.unwrap().plan, plan.plan);
    second.append(no.clone(), &mut engine, now)?;
    assert_eq!(second.supply().issued + 1, accepted.supply().issued);
    assert!(second.mined_opening(0).is_err());
    assert!(reviewed.checked(&second, first).is_err());
    second.begin_branch(chain.height(), paid.height())?;
    second.append(paid, &mut engine, now)?;
    assert_eq!(second.supply(), accepted.supply());
    println!(
        "Rejected invalid work, wrong slot, same-block seat conflict and replay. Other strand paid zero."
    );
    println!(
        "Rewinding a pruned copy removed the premium. Replacing the certified block restored it once."
    );
    for _ in 0..4 {
        let time = node.ledger(strand).next_height() * 120;
        let block = node.assemble(test_solution(node.tips()), time, address)?;
        node.accept_with(block, &mut Work, time)?;
    }
    let advanced = node.ledger(strand);
    assert_eq!(advanced.supply().ferry_issued, 1);
    reviewed.checked(advanced, first)?;
    assert!(advanced.next_opening()?.is_none());
    assert_ne!(
        advanced.ferry_round()?.unwrap().id(),
        chain.ferry_round()?.unwrap().id()
    );
    let (tx, batch) = check_plan(advanced, plan.plan, people)?;
    settle(&mut node, tx, &mut engine, address, plan.plan)?;
    reject_simultaneous(simultaneous, batch, &mut engine, address)
}

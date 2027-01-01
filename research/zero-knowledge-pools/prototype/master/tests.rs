use super::*;
use crate::{
    ledger::Ledger,
    node::Node,
    output::{Account, Payment, Role},
    protocol::{
        BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, MAX_PROVER_REWARD, OutputId, References, STRANDS,
        TAIL_SUBSIDY,
    },
    ticket::{Candidate, RandomX, test_solution_for},
    transaction::{Action, RENEWAL_FEE, Spend, tests::Chain},
    zerosync::{MIN_CHECKPOINT_MASTERS, fixture},
};
use rand_core::OsRng;
use std::time::Instant;

fn solution(state: &PublicState) -> Solution {
    let mut tips = [[9; 32]; STRANDS];
    tips[state.strand.index()] = state.id;
    test_solution_for(tips, state.strand)
}

fn reward(view: &impl View, fees: u64) -> Result<Slave> {
    let height = view.next_height();
    Slave::rewards(
        height,
        view.strand(),
        Account::generate(&mut OsRng).address(),
        subsidy(height) + fees,
        MIN_BLOCK_OUTPUTS,
        view.next_scale(),
        &mut OsRng,
    )
}

fn signed_wire(c: &Certificate) -> Result<Certificate> {
    let wire = c.bytes();
    let decoded = Certificate::from_bytes(&wire)?;
    assert_eq!(decoded.bytes(), wire);
    let mut extra = wire.clone();
    1u64.encode(&mut extra); // attempted third payment
    assert!(Certificate::from_bytes(&extra).is_err());
    assert!(Certificate::from_bytes(&wire[..wire.len() - 1]).is_err());
    Ok(decoded)
}

fn pinned(state: &PublicState) -> Result<PublicState> {
    let snapshot = state.bytes();
    let restored = PublicState::restore(state.digest(), &snapshot)?;
    assert!(restored == *state);
    let mut corrupted = snapshot;
    corrupted[11] ^= 1;
    assert!(PublicState::restore(state.digest(), &corrupted).is_err());
    Ok(restored)
}

// A sparse parent for a signed renewal. The synthetic earlier moving
// total leaves exactly room atoms before the no-reduction limit.
struct Market {
    view: Chain,
    state: PublicState,
    private: Book<Secret>,
    ring: References,
    payer: Account,
}

impl Market {
    fn new(
        height: u64,
        shortfall: u64,
        opening: u64,
        moved: u64,
        nominal: u64,
        constrained: bool,
    ) -> Result<Self> {
        let payer = Account::generate(&mut OsRng);
        let mut view = Chain::new(height, shortfall, &payer);
        view.outputs.clear();
        view.anchor = [45; 32];
        let start = previous_period(height) - RETAIN;
        let ring = std::array::from_fn(|m| OutputId {
            height: start + 61 + m as u64 * BLOCKS_PER_MONTH,
            index: FIRST_PAYMENT_INDEX,
        });
        for (i, id) in ring.iter().enumerate() {
            let address = if i < 2 {
                payer.address()
            } else {
                Account::generate(&mut OsRng).address()
            };
            let (output, _) = Payment::ordinary(address, nominal + i as u64).seal(
                view.strand(),
                DecimalScale::at_height(id.height),
                &mut OsRng,
            )?;
            view.outputs.insert(*id, output);
        }

        let issued = (height - 1 - previous_period(height)) * subsidy(height);
        let mut state = PublicState::genesis(view.strand(), constrained);
        state.id = [21; 32];
        state.anchor = view.anchor;
        state.cal = Calendar {
            tip: height - 1,
            issued,
            active: moved > 0,
            shortfall,
            ages: view.ages,
        };
        if let Some(bounds) = &mut state.limits {
            *bounds = Bounds {
                moved_low: if moved > 0 { 3 } else { 0 },
                moved_high: moved,
                ..Bounds::start(opening)
            };
        }
        let mut private = Book::empty();
        let mask = if moved == 0 {
            Scalar::ZERO
        } else {
            random(&mut OsRng)
        };
        private.prior = Secret {
            atoms: i128::from(opening - moved),
            mask: -mask,
        };
        private.current = Secret {
            atoms: i128::from(issued + moved),
            mask,
        };
        state.book.prior = private.prior.point()?;
        state.book.current = private.current.point()?;
        Ok(Self {
            view,
            state,
            private,
            ring,
            payer,
        })
    }

    fn scarce(room: u64, nominal: u64, constrained: bool) -> Result<Self> {
        let moved = RETAINED_LIMIT - RETAIN * TAIL_SUBSIDY - room;
        Self::new(
            4 * RETAIN - 1,
            0,
            RETAINED_LIMIT,
            moved,
            nominal,
            constrained,
        )
    }

    fn spend(&self, n: usize) -> Spend {
        self.view
            .spend(&self.payer, self.ring[n], Action::Ordinary, Role::Ordinary)
    }
}

#[test]
fn one_send_limit_without_disclosing_opening() -> Result<()> {
    let market = Market::scarce(300, 250, true)?;
    let recipient = Account::generate(&mut OsRng);
    let public = &market.state;
    let start = Instant::now();
    let packet = limits::send(
        public,
        &market.view,
        market.spend(0),
        market.ring,
        recipient.address(),
        RENEWAL_FEE,
        &mut OsRng,
    )?
    .bytes();
    let send_ms = start.elapsed().as_millis();
    // Discard the sender, prior opening and all local proof randomness.
    drop(market.payer);
    drop(market.private);
    let submission = limits::Submission::from_bytes(&packet)?;
    let tx = submission.tx;
    let serialized = tx.bytes();
    let limit = submission.bound.unwrap();
    assert_eq!(packet.len(), serialized.len() + 1049);
    assert!(limits::Submission::from_bytes(&packet[..packet.len() - 1]).is_err());
    assert_eq!(limit.upper, 300);
    assert_eq!(serialized.len(), 10_414);
    assert_eq!(limit.proof.bytes().len(), 1041);
    let bodies = [tx];
    let last = reward(&market.view, RENEWAL_FEE)?;
    let solution = solution(public);
    let ticket = solution.ticket().clone();
    let projection = Prepared::check(public, &market.view, &ticket, &bodies, &last, Award::Empty)?;
    let before = public.limits.unwrap();
    assert_eq!(before.budget(public.cal), 300);
    assert!(before.check(public.cal, &projection, &[None]).is_err());
    let mut wrong = limit.clone();
    wrong.upper -= 1;
    assert!(wrong.verify(&projection.rows[0]).is_err());
    let mut wrong_row = projection.rows[0];
    wrong_row.tx_id[0] ^= 1;
    assert!(limit.verify(&wrong_row).is_err());
    wrong_row = projection.rows[0];
    wrong_row.gross += Point::public(1);
    assert!(limit.verify(&wrong_row).is_err());

    let cert = Certificate::constrained(
        public,
        &projection,
        vec![Some(limit.clone())],
        solution,
        &mut OsRng,
    )?;
    let signed = signed_wire(&cert)?;
    assert_eq!(signed.bytes().len(), 1179);
    let start = Instant::now();
    let (next, universal) = signed.audit(public, &projection)?;
    assert_eq!(universal, Some(true));
    let verify_ms = start.elapsed().as_millis();
    let restored = pinned(&next)?;
    assert!(signed.verify(&restored, &projection).is_err());
    let replay = Prepared::check(public, &market.view, &ticket, &bodies, &last, Award::Empty)?;
    assert!(signed.verify_universal(public, &replay)? == restored);
    // Same payment epoch, independent fork. Neither wallet returns.
    let mut fork = public.clone();
    fork.id[0] ^= 1;
    let alternative = self::solution(&fork);
    let other = Prepared::check(
        &fork,
        &market.view,
        alternative.ticket(),
        &bodies,
        &last,
        Award::Empty,
    )?;
    assert!(signed.verify(&fork, &other).is_err());
    let requeued =
        Certificate::constrained(&fork, &other, vec![Some(limit)], alternative, &mut OsRng)?;
    let branch = requeued.verify(&fork, &other)?;
    assert!(branch.id != restored.id && branch.book == restored.book);
    let result = restored.limits.unwrap();
    assert_eq!(result.moved_high, before.moved_high + 300);
    assert_eq!(result.moved_low, before.moved_low + 3);
    assert_eq!(result.budget(restored.cal), 0);
    assert!(restored.book.prior == public.book.prior - projection.debit);
    assert!(
        restored.book.current
            == public.book.current + projection.debit + Point::public(TAIL_SUBSIDY)
    );
    let received = bodies[0].outputs()[0]
        .open(&recipient, market.view.strand(), Role::Ordinary)
        .unwrap();
    assert_eq!(received.amount, 248);
    let mut extra = signed.clone();
    extra.rewards.miner += 1;
    assert!(extra.verify(public, &replay).is_err());
    let over = reward(&market.view, RENEWAL_FEE + 1)?;
    assert!(Prepared::check(public, &market.view, &ticket, &bodies, &over, Award::Empty).is_err());
    let duplicate = [bodies[0].clone(), bodies[0].clone()];
    assert!(
        Prepared::check(
            public,
            &market.view,
            &ticket,
            &duplicate,
            &last,
            Award::Empty
        )
        .is_err()
    );
    eprintln!(
        "LIMIT single send {send_ms} ms, check {verify_ms} ms, tx {} B, signed section {} B",
        serialized.len(),
        signed.bytes().len()
    );
    Ok(())
}

#[test]
fn no_extra_proof_when_every_possible_debit_fits() -> Result<()> {
    let market = Market::new(4 * RETAIN, 0, RETAIN * TAIL_SUBSIDY, 0, 250, true)?;
    let next = &market.state;
    let packet = limits::send(
        next,
        &market.view,
        market.spend(0),
        market.ring,
        market.payer.address(),
        RENEWAL_FEE,
        &mut OsRng,
    )?;
    assert_eq!(packet.tx.bytes(), packet.bytes());
    let submission = limits::Submission::from_bytes(&packet.bytes())?;
    assert!(submission.bound.is_none());
    let tx = submission.tx;
    assert_eq!(tx.bytes().len(), 10_414);
    let bodies = [Transaction::from_bytes(&tx.bytes())?];
    let last = reward(&market.view, RENEWAL_FEE)?;
    let solution = solution(next);
    let checked = Prepared::check(
        next,
        &market.view,
        solution.ticket(),
        &bodies,
        &last,
        Award::Empty,
    )?;
    assert_eq!(checked.rows[0].ceiling, CAPACITY);
    let cert = Certificate::constrained(next, &checked, vec![None], solution, &mut OsRng)?;
    let end = signed_wire(&cert)?.verify(next, &checked)?;
    assert_eq!(cert.bytes().len(), 130);
    assert_eq!(end.anchor, end.id);
    assert_eq!(end.cal.shortfall, 0);
    assert_eq!(end.cal.issued, 0);
    assert!(end.book.current.is_identity());
    assert!(end.book.prior == Point::public(RETAIN * TAIL_SUBSIDY) + checked.debit);
    let bounds = end.limits.unwrap();
    assert_eq!(bounds.opening_low, RETAIN * TAIL_SUBSIDY + 3);
    assert_eq!(bounds.opening_high, 2 * RETAIN * TAIL_SUBSIDY);
    let mut stale = market.view;
    stale.height += 1;
    stale.scale = end.cal.scale();
    stale.anchor = end.id;
    assert!(bodies[0].verify(&stale).is_err());
    pinned(&end)?;
    eprintln!(
        "LIMIT public cap alone, unchanged solo {} B, signed section {} B",
        bodies[0].bytes().len(),
        cert.bytes().len()
    );
    Ok(())
}

#[test]
fn ordinary_payment_is_identical_and_the_fee_is_not_issuance() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let view = Chain::new(61, 0, &owner);
    let mut parent = PublicState::genesis(view.strand(), true);
    parent.cal.tip = 60;
    parent.cal.issued = 60 * subsidy(1);
    parent.book.current = Point::public(parent.cal.issued);
    parent.anchor = view.anchor;
    let id = *view.outputs.keys().next().unwrap();
    let spend = view.spend(&owner, id, Action::Ordinary, Role::Ordinary);
    let tx = view.pay(&[spend], vec![Payment::ordinary(owner.address(), 999)]);
    let wire = tx.bytes();
    let bodies = [Transaction::from_bytes(&wire)?];
    let last = reward(&view, 1)?;
    let miner = solution(&parent);
    let checked = Prepared::check(&parent, &view, miner.ticket(), &bodies, &last, Award::Empty)?;
    assert!(checked.debit.is_identity() && checked.rows.is_empty());
    assert_eq!(
        checked.entry.rewards,
        Rewards {
            miner: 264_001,
            zerosync: 0
        }
    );
    let cert = Certificate::constrained(&parent, &checked, vec![], miner, &mut OsRng)?;
    let after = signed_wire(&cert)?.verify(&parent, &checked)?;
    assert_eq!(cert.bytes().len(), 129);
    assert_eq!(wire.len(), 10_414);
    assert_eq!(wire, bodies[0].bytes());
    assert_eq!(after.cal.issued, 61 * subsidy(1));
    assert!(after.book.current == Point::public(61 * subsidy(1)));
    assert!(after.book.prior.is_identity());
    assert_eq!(after.limits, parent.limits);
    Ok(())
}

fn paid_work(node: &Node, engine: &mut RandomX, strand: Strand) -> Result<Solution> {
    let difficulty = node.difficulties()?;
    for nonce in 0..512 {
        let mut candidate = Candidate::new(node.tips(), &mut OsRng);
        candidate.bind_checkpoint(node)?;
        if let Ok(work) = candidate.attempt(nonce, &difficulty, engine)
            && work.strand() == strand
        {
            return Ok(work);
        }
    }
    Err(Error("paid fixture ticket search exhausted"))
}

#[test]
fn earned_zerosync_payment_and_no_third_recipient() -> Result<()> {
    let mut node = Node::new();
    let mut engine = RandomX::new()?;
    fixture::replay(&mut node, &mut engine)?;
    node.import_zerosync(fixture::NEXT)?;
    let proof = node.mining_checkpoint()?;
    let strand = proof.paying_strand();
    let chain = node.ledger(strand);
    assert_eq!(chain.height(), 0);
    let parent = PublicState::genesis(strand, true);
    assert_eq!(chain.tip(), parent.id);
    let difficulty = node.difficulties()?;
    let miner = paid_work(&node, &mut engine, strand)?;
    let ticket = miner.ticket().clone();
    ticket.verify(
        strand,
        parent.id,
        difficulty[strand.index()],
        None,
        &mut engine,
    )?;
    let mut last = reward(chain, 0)?;
    last.pay_prover(&ticket, proof, chain.next_scale(), MIN_CHECKPOINT_MASTERS)?;
    let award = Award::FromHistory(&node, proof);
    let public = Prepared::check(&parent, chain, &ticket, &[], &last, award)?;
    assert_eq!(
        public.entry.rewards,
        Rewards {
            miner: 264_000,
            zerosync: 20
        }
    );
    assert_eq!(
        last.coinbase().unwrap().outputs().len(),
        MIN_BLOCK_OUTPUTS + 1
    );
    assert!(Prepared::check(&parent, chain, &ticket, &[], &last, Award::Empty).is_err());
    let mut wrong_ticket = ticket.clone();
    wrong_ticket.covered += 1;
    assert!(Prepared::check(&parent, chain, &wrong_ticket, &[], &last, award).is_err());
    let mut other_bytes = ticket.bytes();
    *other_bytes.last_mut().unwrap() ^= 1;
    let wrong_ticket = Ticket::read(&mut Reader::new(&other_bytes))?;
    let mut diverted = reward(chain, 0)?;
    diverted.pay_prover(
        &wrong_ticket,
        proof,
        chain.next_scale(),
        MIN_CHECKPOINT_MASTERS,
    )?;
    assert!(Prepared::check(&parent, chain, &ticket, &[], &diverted, award).is_err());
    let mut extra = last.clone();
    extra.pay_prover(&ticket, proof, chain.next_scale(), MIN_CHECKPOINT_MASTERS)?;
    assert!(Prepared::check(&parent, chain, &ticket, &[], &extra, award).is_err());
    let cert = Certificate::constrained(&parent, &public, vec![], miner, &mut OsRng)?;
    let mut inflated = signed_wire(&cert)?;
    inflated.rewards.zerosync += 1;
    assert!(inflated.verify(&parent, &public).is_err());
    let after = signed_wire(&cert)?.verify(&parent, &public)?;
    assert_eq!(after.cal.issued, 264_020);
    assert!(after.book.current == Point::public(264_020));
    // Settle the very same receipt on a separate native ticket. A
    // subsequent reference to the settled receipt cannot earn it twice.
    let reference = node.assemble(
        paid_work(&node, &mut engine, strand)?,
        fixture::NOW + 120,
        Account::generate(&mut OsRng).address(),
    )?;
    assert_eq!(reference.master().prover_reward(), 20);
    node.accept(reference, &mut engine, fixture::NOW + 120)?;
    let settled = node.mining_checkpoint()?;
    let chain = node.ledger(strand);
    assert_eq!(chain.claim_amount(settled, 20), 0);
    let repeat = paid_work(&node, &mut engine, strand)?;
    assert_eq!(repeat.ticket().checkpoint, ticket.checkpoint);
    assert_eq!(repeat.ticket().covered, 0);
    // Use the reference chain's native parent ID to ask its coverage
    // verifier. Its monetary transition is the same as the one above.
    let mut native = after;
    native.id = chain.tip();
    let second = reward(chain, 0)?;
    let checked = Prepared::check(
        &native,
        chain,
        repeat.ticket(),
        &[],
        &second,
        Award::FromHistory(&node, settled),
    )?;
    assert_eq!(checked.entry.rewards.zerosync, 0);
    let cert = Certificate::constrained(&native, &checked, vec![], repeat, &mut OsRng)?;
    assert_eq!(cert.verify(&native, &checked)?.cal.issued, 528_020);
    eprintln!("REWARDS fixture paid miner 264000, ZeroSync 20, conservation 0 atoms");
    Ok(())
}

#[test]
fn exact_unpaid_worker_is_optional_and_converted_solos_need_one_send() -> Result<()> {
    // At this previous cut, a one-atom aggregate reduction makes each
    // small nominal amount worth one atom less. Test both 16-way rings.
    let market = Market::new(4 * RETAIN, 1, RETAINED_LIMIT, 0, 250, false)?;
    let parent = &market.state;
    let key = ProverKey::new(&mut OsRng);
    let recipient = Account::generate(&mut OsRng);
    let mut submissions = Vec::new();
    for i in [0, 1] {
        let bundle = delivery::send(
            &market.view,
            market.spend(i),
            market.ring,
            recipient.address(),
            RENEWAL_FEE,
            key.public(),
            &mut OsRng,
        )?;
        let bytes = bundle.bytes();
        assert_eq!(bundle.tx.bytes().len(), 15_306);
        assert_eq!(bytes.len(), 15_306 + 128);
        let mut tampered = bytes.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(delivery::Submission::from_bytes(&tampered).is_err());
        submissions.push(delivery::Submission::from_bytes(&bytes)?);
    }
    drop(market.payer);
    let (bodies, notes): (Vec<Transaction>, Vec<Capsule>) =
        submissions.into_iter().map(|b| (b.tx, b.note)).unzip();
    let wrong_key = ProverKey::new(&mut OsRng);
    assert!(wrong_key.total(&bodies, &notes).is_err());
    assert!(key.total(&bodies, &notes[..1]).is_err());
    assert!(key.total(&bodies[..1], &notes).is_err());
    assert!(key.open(&bodies[0], &notes[1]).is_err());
    let debit = key.total(&bodies, &notes)?;
    assert_eq!(debit.amount()?, 249 + 250);
    let last = reward(&market.view, 4)?;
    let work = solution(parent);
    let ticket = work.ticket().clone();
    let public = Prepared::check(parent, &market.view, &ticket, &bodies, &last, Award::Empty)?;
    assert_eq!(public.entry.rewards.miner, 6004);
    let wrong = debit.clone() + Secret::public(1);
    assert!(Certificate::prove_exact(parent, &public, &market.private, wrong, &mut OsRng).is_err());
    let mut stale = market.private.clone();
    stale.current.mask += Scalar::ONE;
    assert!(Certificate::prove_exact(parent, &public, &stale, debit.clone(), &mut OsRng).is_err());

    let start = Instant::now();
    let (proof, next) =
        Certificate::prove_exact(parent, &public, &market.private, debit, &mut OsRng)?;
    let prove_ms = start.elapsed().as_millis();
    assert_eq!(proof.bytes().len(), 1145);
    // Expire the entire old remainder only after including both debits.
    assert_eq!(next.prior.amount()?, RETAIN * TAIL_SUBSIDY + 499);
    assert_eq!(next.current.amount()?, 0);
    let replayed_proof = RangeProof::from_bytes(&proof.bytes())?;
    let signed = Certificate::sign_exact(&public, proof, work, &mut OsRng)?;
    assert_eq!(signed.bytes().len(), 1270);
    let wire = signed_wire(&signed)?;
    drop(key);
    drop(notes);
    drop(market.private);
    let replay = Prepared::check(parent, &market.view, &ticket, &bodies, &last, Award::Empty)?;
    let start = Instant::now();
    let after = wire.verify(parent, &replay)?;
    let check_ms = start.elapsed().as_millis();
    next.matches(&after.book)?;
    assert_eq!(after.cal.shortfall, 0);
    assert_eq!(after.anchor, after.id);
    let pruned = pinned(&after)?;
    assert!(pruned.book.current.is_identity());
    // A second valid ticket and new signature cannot rescue a proof for
    // the wrong context, even when the aggregate and fee sum agree.
    let work2 = solution(parent);
    let reversed = [bodies[1].clone(), bodies[0].clone()];
    let other = Prepared::check(
        parent,
        &market.view,
        work2.ticket(),
        &reversed,
        &last,
        Award::Empty,
    )?;
    let copied = Certificate::sign_exact(&other, replayed_proof, work2, &mut OsRng)?;
    assert!(copied.verify(parent, &other).is_err());
    for (i, tx) in bodies.iter().enumerate() {
        let output = tx.outputs()[0]
            .open(&recipient, market.view.strand(), Role::Ordinary)
            .unwrap();
        assert_eq!(output.amount, 247 + i as u64);
    }
    eprintln!(
        "EXACT two converted solos, prove {prove_ms} ms, check {check_ms} ms, signed section {} B",
        wire.bytes().len()
    );
    Ok(())
}

#[test]
fn exact_gate_rejects_an_extra_atom_but_cannot_be_substituted_for_limits() -> Result<()> {
    let market = Market::scarce(300, 301, false)?;
    let parent = &market.state;
    let key = ProverKey::new(&mut OsRng);
    let delivery = delivery::send(
        &market.view,
        market.spend(0),
        market.ring,
        market.payer.address(),
        RENEWAL_FEE,
        key.public(),
        &mut OsRng,
    )?;
    let debit = key.open(&delivery.tx, &delivery.note)?;
    assert_eq!(debit.amount()?, 301);
    let last = reward(&market.view, RENEWAL_FEE)?;
    let work = solution(parent);
    let public = Prepared::check(
        parent,
        &market.view,
        work.ticket(),
        &[delivery.tx],
        &last,
        Award::Empty,
    )?;
    let fail = Certificate::prove_exact(parent, &public, &market.private, debit, &mut OsRng);
    assert!(matches!(
        fail,
        Err(Error("negative or oversized master amount"))
    ));
    assert!(Certificate::constrained(parent, &public, vec![None], work, &mut OsRng).is_err());
    Ok(())
}

fn entry(h: u64, award: u64, fees: u64, count: u32) -> Entry {
    Entry {
        height: h,
        ages: SpendAges::default(),
        ordinary_fees: if count == 0 { fees } else { 0 },
        solo_fees: if count == 0 { 0 } else { fees },
        solos: count,
        rewards: Rewards {
            miner: subsidy(h) + fees,
            zerosync: award,
        },
    }
}

fn checks(values: &[Secret; 4]) -> [i128; 4] {
    std::array::from_fn(|i| values[i].atoms)
}

#[test]
fn arithmetic_one_atom_and_rollover() -> Result<()> {
    for h in [RETAIN, 2 * RETAIN, 3 * RETAIN, MAX_HEIGHT] {
        let issued = (RETAIN - 1) * subsidy(h);
        let before = Calendar {
            tip: h - 1,
            issued,
            ..Calendar::start()
        };
        let row = entry(h, 0, 0, 0);
        let plan = before.plan(&row)?;
        assert!(plan.seal);
        assert_eq!(plan.after.issued, 0);
        assert_eq!(plan.after.shortfall, 0);
        assert_eq!(plan.after.scale(), DecimalScale::at_height(next_height(h)));
        let after = Bounds::start(0).advance(before, &row, 0, 0)?;
        assert_eq!(after, Bounds::start(RETAIN * subsidy(h)));
    }
    let before = Calendar {
        tip: MAX_HEIGHT,
        ..Calendar::start()
    };
    let award = entry(3 * RETAIN + 1, MAX_PROVER_REWARD, 0, 0);
    let at_cap = Bounds::start(RETAINED_LIMIT);
    let after = at_cap.advance(before, &award, 0, 0)?;
    let next = before.plan(&award)?.after;
    assert_eq!(
        after.opening_high + next.issued + mining_reserve(next.tip),
        CAPACITY
    );
    assert!(
        after
            .advance(next, &entry(next.tip + 1, 20, 0, 0), 0, 0)
            .is_err()
    );
    for excess in [1, 19, MAX_PROVER_REWARD + 1] {
        assert!(before.plan(&entry(3 * RETAIN + 1, excess, 0, 0)).is_err());
    }
    assert!(before.plan(&entry(3 * RETAIN + 2, 0, 0, 0)).is_err());

    let h = 4 * RETAIN;
    let last = Calendar {
        tip: h - 1,
        issued: RETAINED_LIMIT - subsidy(h) + 1,
        ..Calendar::start()
    };
    let quiet = entry(h, 0, 0, 0);
    assert_eq!(last.plan(&quiet)?.after.shortfall, 1);
    let after = Bounds::start(0).advance(last, &quiet, 0, 0)?;
    assert_eq!(after.opening_high, RETAINED_LIMIT);
    let mut before = Calendar {
        issued: RETAINED_LIMIT - subsidy(h) - 300,
        ..last
    };
    let solo = entry(h, 0, 2, 1);
    let bounds = Bounds::start(8000);
    assert!(bounds.advance(before, &solo, 3, 300).is_ok());
    assert!(bounds.advance(before, &solo, 3, 301).is_err());
    assert!(bounds.advance(before, &solo, 2, 2).is_err());
    before.active = true;
    before.issued += 301;
    assert!(bounds.advance(before, &quiet, 0, 0).is_err());
    Ok(())
}

#[test]
fn rounding_and_separate_maturity_queues() -> Result<()> {
    let h = MAX_HEIGHT;
    let mut book = Book::<Secret>::empty();
    book.current = Secret::public(RETAINED_LIMIT - subsidy(h) - 20 + 1);
    let before = Calendar {
        tip: h - 1,
        issued: book.current.amount()?,
        ..Calendar::start()
    };
    let last = entry(h, 20, 0, 0);
    let at_cut = book.step(before, &last, Secret::public(0))?.after;
    let clock = before.plan(&last)?.after;
    assert_eq!(clock.shortfall, 1);
    assert_eq!(at_cut.prior.amount()?, RETAINED_LIMIT);
    let row = entry(3 * RETAIN + 1, 0, 2, 1);
    // Each of the 16 slots loses one atom, as does the ZeroSync award.
    let locked = 6000 - 16 + 20 - 1;
    let room = RETAINED_LIMIT - locked;
    let allowed = at_cut.step(clock, &row, Secret::public(room))?;
    assert_eq!(checks(&allowed.checks)[0], 0);
    let extra = at_cut.step(clock, &row, Secret::public(room + 1))?;
    assert_eq!(checks(&extra.checks)[0], -1);
    // Check a separate feasible small solo and spend only mature fees.
    let first = at_cut.step(clock, &row, Secret::public(100))?;
    assert!(checks(&first.checks).iter().all(|n| *n >= 0));
    let clock = clock.plan(&row)?.after;
    let mut payment = entry(row.height + 1, 0, 1, 0);
    let step = |row: &Entry| first.after.step(clock, row, Secret::public(0));
    assert_eq!(checks(&step(&payment)?.checks)[1], -1);
    payment.ages.payment = 1;
    assert_eq!(checks(&step(&payment)?.checks)[1], 97);
    payment.ages.reward = 1;
    assert_eq!(checks(&step(&payment)?.checks)[1], 6099);
    let clock = clock.plan(&payment)?.after;
    assert!(clock.plan(&entry(payment.height + 1, 0, 0, 0)).is_err());
    Ok(())
}

#[test]
fn signed_splits_share_a_limit_without_any_owner_coordination() -> Result<()> {
    use crate::{
        output::Output,
        transaction::{WorkLevel, build, renew_solo},
    };
    use std::collections::BTreeMap;
    let miner = Account::generate(&mut OsRng);
    let mut origin = Chain::with_reward(61, 0, &miner, 375);
    origin.height = 2 * RETAIN + 61;
    origin.scale = DecimalScale::at_height(origin.height);
    origin.outputs.clear();
    let height = 2 * RETAIN + 1;
    for index in 0..16 {
        let o = Output::reward(
            miner.address(),
            origin.strand(),
            375,
            DecimalScale::at_height(height),
            &mut OsRng,
        )?;
        o.check_reward(375)?;
        origin.outputs.insert(OutputId { height, index }, o);
    }
    let ids: Vec<_> = origin.outputs.keys().copied().collect();
    let owners: Vec<_> = (0..16).map(|_| Account::generate(&mut OsRng)).collect();
    let mut ordinary = Vec::new();
    for i in 0..8 {
        let spend = origin.spend(&miner, ids[i], Action::Ordinary, Role::Ordinary);
        let mut payments = [
            Payment::ordinary(owners[2 * i].address(), 100),
            Payment::ordinary(owners[2 * i + 1].address(), 274),
        ];
        let tx = build(&origin, &ids, &[spend], &mut payments, 1, &mut OsRng)?;
        ordinary.push(Transaction::from_bytes(&tx.bytes())?);
    }
    let catalog = splits::Catalog::from_master(&origin, &ordinary)?;
    let ring: References = std::array::from_fn(|i| OutputId {
        height: origin.height,
        index: FIRST_PAYMENT_INDEX + i as u32,
    });
    let outputs: Vec<_> = ordinary.iter().flat_map(|tx| tx.outputs()).collect();
    let records = ring
        .iter()
        .zip(&outputs)
        .map(|(&id, o)| (id, (o.record(), 374)))
        .collect::<BTreeMap<_, _>>();
    let mut view = Ledger::test_parent_at_cut(origin.strand(), 3 * RETAIN, 0, records)?;
    view.test_before_renewal_cut()?;
    assert_eq!(view.next_height(), 4 * RETAIN);

    // Independent sends, same passive decoys. The original signed
    // transactions are never co-signed and need no supplementary proof.
    let mut solos = Vec::new();
    let mut gross = 0;
    for (i, owner) in owners.into_iter().take(15).enumerate() {
        let (id, opening) = [2 * (i / 2), 2 * (i / 2) + 1]
            .into_iter()
            .find_map(|j| {
                outputs[j]
                    .open(&owner, view.strand(), Role::Ordinary)
                    .map(|o| (ring[j], o))
            })
            .ok_or(Error("missing shuffled output"))?;
        gross += opening.amount;
        let spend = Spend {
            id,
            action: Action::Ordinary,
            opening,
        };
        let tx = renew_solo(
            &view,
            spend,
            ring,
            owner.address(),
            2,
            WorkLevel::default(),
            &mut OsRng,
        )?;
        assert_eq!(tx.private_reserve(&view)?, 374);
        solos.push(Transaction::from_bytes(&tx.bytes())?);
    }
    drop(ordinary);
    drop(origin);
    assert_eq!(gross, 7 * 374 + 100);
    for n in 1..=15usize {
        let peak = 373 * n.min(8) + n.saturating_sub(8);
        assert_eq!(catalog.upper(&view, &solos[..n])?, peak as u64);
    }
    let separate = splits::Catalog::default().upper(&view, &solos)?;
    assert_eq!(separate, 5610);

    // Use the sparse ledger for retained ring records. Its old reservation
    // pool is not an input. Model previous unknown renewals independently.
    let mut parent = PublicState::genesis(view.strand(), true);
    parent.id = view.tip();
    parent.anchor = view.period_anchor();
    let total = RETAIN * TAIL_SUBSIDY;
    parent.cal = Calendar {
        tip: view.height(),
        issued: total - TAIL_SUBSIDY,
        active: true,
        ..Calendar::start()
    };
    let envelope = Bounds {
        opening_low: total,
        opening_high: RETAINED_LIMIT,
        moved_low: 3,
        moved_high: RETAINED_LIMIT - total - 2992,
    };
    parent.limits = Some(envelope);
    let mask = random(&mut OsRng);
    parent.book.prior = commitment(2992, -mask);
    parent.book.current = commitment(parent.cal.issued + total - 2992, mask);
    assert_eq!(envelope.budget(parent.cal), 2992);
    let work = solution(&parent);
    let last = reward(&view, 30)?;
    let body = Prepared::with_catalog(
        &parent,
        &view,
        work.ticket(),
        &solos,
        &last,
        Award::Empty,
        &catalog,
    )?;
    assert_eq!(body.joint_ceiling, 2991);
    assert_eq!(body.entry.rewards.miner, 6030);
    assert!(
        envelope
            .advance(parent.cal, &body.entry, 45, separate)
            .is_err()
    );
    let cert = Certificate::constrained(&parent, &body, vec![None; 15], work, &mut OsRng)?;
    let (end, universal) = signed_wire(&cert)?.audit(&parent, &body)?;
    assert_eq!(universal, Some(false));
    assert!(cert.verify_universal(&parent, &body).is_err());
    assert_eq!(end.limits.unwrap().opening_high, RETAINED_LIMIT - 1);
    assert!(end.book.prior == parent.book.current + body.debit + Point::public(6000));
    pinned(&end)?;
    eprintln!(
        "GROUP 8 signed splits, 15 solo sends, separate {separate}, joint {}, actual {gross}, no extra BP",
        body.joint_ceiling
    );
    Ok(())
}

#[test]
fn universal_funding_matches_every_small_interpretation() {
    let mut cases = 0;
    for opening_high in 0..=6 {
        for opening_low in 0..=opening_high {
            for moved_high in 0..=opening_high {
                for moved_low in 0..=moved_high {
                    let bounds = Bounds {
                        opening_low,
                        opening_high,
                        moved_low,
                        moved_high,
                    };
                    let cal = Calendar {
                        active: moved_high > 0,
                        ..Calendar::start()
                    };
                    for high in 0..=6 {
                        for low in 0..=high {
                            for fees in 0..=8 {
                                let row = entry(1, 0, fees, 0);
                                let all = (opening_low..=opening_high).all(|a| {
                                    (moved_low..=moved_high.min(a))
                                        .all(|m| (low..=high).all(|d| d <= a - m && fees <= m + d))
                                });
                                assert_eq!(bounds.universal(cal, &row, low, high), all);
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("INTEGER {cases} public boxes compared with exhaustive interpretation");
}

#[test]
fn signed_monetary_replay_from_genesis_and_from_the_maturity_window() -> Result<()> {
    let owner = Account::generate(&mut OsRng);
    let mut view = Chain::with_reward(1, 0, &owner, 16_500);
    view.outputs.clear();
    let mut state = PublicState::genesis(view.strand(), true);
    view.anchor = state.anchor;
    let mut saved = None;
    let mut suffix = Vec::new();
    for h in 1..=61 {
        view.height = h;
        let mut txs = Vec::new();
        if h == 61 {
            let spend = view.spend(
                &owner,
                OutputId {
                    height: 1,
                    index: 4,
                },
                Action::Ordinary,
                Role::Ordinary,
            );
            txs.push(view.pay(&[spend], vec![Payment::ordinary(owner.address(), 16_499)]));
        }
        let last = Slave::rewards(
            h,
            view.strand(),
            owner.address(),
            subsidy(h) + txs.len() as u64,
            MIN_BLOCK_OUTPUTS,
            view.next_scale(),
            &mut OsRng,
        )?;
        let work = solution(&state);
        let checked = Prepared::check(&state, &view, work.ticket(), &txs, &last, Award::Empty)?;
        let cert = Certificate::constrained(&state, &checked, vec![], work, &mut OsRng)?;
        let (after, numeric) = signed_wire(&cert)?.audit(&state, &checked)?;
        assert_eq!(numeric, Some(true));
        state = after;
        if h == 1 {
            for (index, output) in last.coinbase().unwrap().outputs().iter().enumerate() {
                view.outputs.insert(
                    OutputId {
                        height: h,
                        index: index as u32,
                    },
                    output.clone(),
                );
            }
        }
        if h == 59 {
            saved = Some((state.digest(), state.bytes()));
        }
        if h > 59 {
            suffix.push((
                checked.ticket.bytes(),
                txs.iter().map(Encode::bytes).collect::<Vec<_>>(),
                last.bytes(),
                cert.bytes(),
            ));
        }
        assert_eq!(state.book.holds.len() as u64, h.min(59));
    }
    drop(owner);
    let (pin, checkpoint) = saved.unwrap();
    let mut replayed = PublicState::restore(pin, &checkpoint)?;
    for (ticket, txs, reward, signed) in suffix {
        view.height = next_height(replayed.cal.tip);
        let ticket = Ticket::read(&mut Reader::new(&ticket))?;
        let txs = txs
            .iter()
            .map(|bytes| Transaction::from_bytes(bytes))
            .collect::<Result<Vec<_>>>()?;
        let last = Slave::from_bytes(&reward)?;
        let checked = Prepared::check(&replayed, &view, &ticket, &txs, &last, Award::Empty)?;
        replayed = Certificate::from_bytes(&signed)?.verify(&replayed, &checked)?;
    }
    assert!(replayed == state);
    assert_eq!(replayed.cal.issued, 61 * subsidy(1));
    assert!(replayed.book.current == Point::public(replayed.cal.issued));
    eprintln!(
        "REPLAY 61 ticket-signed monetary transitions, pinned height 59 snapshot {} B",
        checkpoint.len()
    );
    Ok(())
}

#[test]
fn optional_precision_can_keep_two_independent_renewals_available() -> Result<()> {
    for (classes, cost) in [(1, 43660), (2, 21756), (16, 2592), (296, 0)] {
        let mut missed = 0;
        for x in 3..=300 {
            let quote = limits::ceiling(300, x, classes)?;
            assert!((x..=300).contains(&quote));
            for y in 3..=300 {
                if quote + y <= 300 {
                    assert!(x + y <= 300);
                } else if x + y <= 300 {
                    missed += 1;
                }
            }
        }
        assert_eq!(missed, cost);
    }
    assert!(limits::ceiling(300, 301, 1).is_err());
    let mut market = Market::scarce(300, 250, true)?;
    let other = Account::generate(&mut OsRng);
    let source = market.ring[1];
    let (output, _) = Payment::ordinary(other.address(), 38).seal(
        market.view.strand(),
        DecimalScale::at_height(source.height),
        &mut OsRng,
    )?;
    market.view.outputs.insert(source, output);
    let first = limits::send_with_classes(
        &market.state,
        &market.view,
        market.spend(0),
        market.ring,
        market.payer.address(),
        2,
        16,
        &mut OsRng,
    )?
    .bytes();
    drop(market.payer);
    drop(market.private);
    let transfer = limits::Submission::from_bytes(&first)?;
    assert_eq!(transfer.bound.as_ref().unwrap().upper, 262);
    let reward1 = reward(&market.view, 2)?;
    let work = solution(&market.state);
    let proposal = Prepared::check(
        &market.state,
        &market.view,
        work.ticket(),
        &[transfer.tx],
        &reward1,
        Award::Empty,
    )?;
    let signed = Certificate::constrained(
        &market.state,
        &proposal,
        vec![transfer.bound],
        work,
        &mut OsRng,
    )?;
    let after = signed_wire(&signed)?.verify_universal(&market.state, &proposal)?;
    assert_eq!(after.limits.unwrap().budget(after.cal), 38);
    // The second sender receives only the ordinary public history.
    market.view.height += 1;
    let input = market
        .view
        .spend(&other, source, Action::Ordinary, Role::Ordinary);
    let second = limits::send(
        &after,
        &market.view,
        input,
        market.ring,
        other.address(),
        2,
        &mut OsRng,
    )?
    .bytes();
    drop(other);
    let transfer = limits::Submission::from_bytes(&second)?;
    assert_eq!(transfer.bound.as_ref().unwrap().upper, 38);
    let reward2 = reward(&market.view, 2)?;
    let work = solution(&after);
    let proposal = Prepared::check(
        &after,
        &market.view,
        work.ticket(),
        &[transfer.tx],
        &reward2,
        Award::Empty,
    )?;
    let signed =
        Certificate::constrained(&after, &proposal, vec![transfer.bound], work, &mut OsRng)?;
    let end = signed_wire(&signed)?.verify_universal(&after, &proposal)?;
    assert_eq!(end.limits.unwrap().opening_high, RETAINED_LIMIT);
    assert_eq!(end.cal.shortfall, 0);
    eprintln!("PRECISION 16 public classes, hidden 250 then 38, public upper limits 262 then 38");
    Ok(())
}

#[test]
fn masked_and_integer_paths_agree_across_wrapped_heights() -> Result<()> {
    // A differential arithmetic fixture. Supply only commitments to the
    // public path. There is no assumption of 96 mined or funded bodies.
    let mut public = PublicState::genesis(Strand::new(0)?, true);
    let initial = RETAIN * TAIL_SUBSIDY;
    public.cal.tip = MAX_HEIGHT - 30;
    public.cal.issued = (RETAIN - 30) * TAIL_SUBSIDY;
    public.limits = Some(Bounds::start(initial));
    let mut private = Book::empty();
    private.prior = Secret::public(initial);
    private.current = Secret::public(public.cal.issued);
    public.book.prior = private.prior.point()?;
    public.book.current = private.current.point()?;
    let mut losses = 0u64;
    let mut issued = initial + public.cal.issued;
    let mut max_snapshot = 0;
    for i in 0..96u64 {
        let h = next_height(public.cal.tip);
        let bonus = if i % 7 == 0 { 20 } else { 0 };
        let row = entry(h, bonus, 2, 1);
        let debit = Secret {
            atoms: i128::from(3 + 17 * i % 98),
            mask: random(&mut OsRng),
        };
        let plan = public.cal.plan(&row)?;
        let step = public.book.step(public.cal, &row, debit.point()?)?;
        let actual = private.step(public.cal, &row, debit.clone())?;
        for (opening, point) in actual.checks.iter().zip(step.checks) {
            assert!(opening.point()? == point);
        }
        let limits = public.limits.unwrap().advance(public.cal, &row, 3, 100)?;
        issued += plan.issue;
        if plan.seal {
            assert_eq!(h, MAX_HEIGHT);
            losses += private.prior.amount()? - debit.amount()? + plan.reduction;
            public.anchor = hash(b"research/test/rollover", &[&public.digest()]);
        }
        private = actual.after;
        public.book = step.after;
        public.cal = plan.after;
        public.limits = Some(limits);
        let old = private.prior.amount()?;
        let now = private.current.amount()?;
        let moved = now - public.cal.issued;
        assert_eq!(old + now + losses, issued);
        assert!(old + now + mining_reserve(h) <= CAPACITY);
        assert!((limits.opening_low..=limits.opening_high).contains(&(old + moved)));
        assert!((limits.moved_low..=limits.moved_high).contains(&moved));
        let nets = public.book.holds.iter().filter(|row| row.has_solos).count();
        assert_eq!(nets, (i as usize + 1).min(9));
        max_snapshot = max_snapshot.max(public.bytes().len());
        if [29, 30, 60, 95].contains(&i) {
            public = pinned(&public)?;
            private.matches(&public.book)?;
        }
    }
    assert_eq!(max_snapshot, 2187);
    assert_eq!(public.cal.tip, 3 * RETAIN + 66);
    eprintln!("ROLLOVER 96 masked steps, maximum public accounting snapshot {max_snapshot} B");
    Ok(())
}

use super::*;
use crate::{
    Hash, SafetyProof,
    codec::{Decode, Encode},
    network::Network,
    node::Node,
    protocol::{INITIAL_SUBSIDY, Strand, coinbase_outputs},
    ticket::{VerifyWork, test_solution},
    wallet::{SaleBound, Wallet},
};

struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

#[test]
fn only_a_contradictory_history_accepts_the_wallet_report() {
    let mut node = Node::new();
    let wallet = Wallet::new();
    let strand = Strand::new(0).unwrap();
    let source = OutputId {
        height: 1,
        index: 0,
    };
    let mut marker = None;
    for n in 1..=61 {
        if n == 61 {
            // Explicitly spend the first mature share. The recipient and
            // change affect the miner split only on the legacy network.
            let tx = wallet
                .send(node.ledger(strand), wallet.address(), 500, 1)
                .unwrap();
            assert_eq!(tx.outputs().len(), 2);
            node.submit(tx, 0).unwrap();
        }
        let block = node
            .assemble(test_solution(node.tips()), n * 120, &wallet)
            .unwrap();
        if n == 61 {
            assert_eq!(block.transactions().count(), 1);
            assert_eq!(block.master().reward_outputs(), coinbase_outputs(2));
            assert_eq!(block.master().reward(), INITIAL_SUBSIDY + 1);
            marker = block
                .transactions()
                .next()
                .unwrap()
                .serials()
                .next()
                .map(|s| s.marker());
            assert!(block.transactions().all(|tx| tx.conservation_bytes() > 0));
        }
        node.accept_with(block, &mut Work, n * 120).unwrap();
    }
    assert!(wallet.prove_exclusion(node.ledger(strand), source).is_err());
    let bound = |chain: &Ledger| SaleBound::with_bodies(chain, Some(2), 1, None).unwrap();
    let before = bound(node.ledger(strand));
    let live = node.ledger(strand).audit_live_supply().unwrap();
    assert_eq!(live.current, 61 * crate::protocol::INITIAL_SUBSIDY);
    assert_eq!(live.imported, 0);
    let replay = node.ledger(strand).replay().unwrap();
    assert_eq!(replay.audit_live_supply(61).unwrap(), live);
    assert!(replay.audit_live_supply(62).is_err());
    assert!(replay.verify_with([0; 32], 8000, &mut Work).is_err());
    assert!(
        crate::ledger::LiveSupply::from_masters(
            Strand::new(1).unwrap(),
            61,
            node.ledger(strand).masters()
        )
        .is_err()
    );
    let full = wallet.scan_report(node.ledger(strand)).unwrap();
    assert_eq!(full.warning, None);
    assert_eq!(full.ordinary_spends[&61], 1);
    node.set_slave_window(strand, 0).unwrap();
    assert_eq!(node.ledger(strand).audit_live_supply().unwrap(), live);
    let compact = wallet.scan_report(node.ledger(strand)).unwrap();
    assert_eq!(compact.pruned_masters, 1);
    assert_eq!(compact.ordinary_spends, full.ordinary_spends);
    assert_eq!(compact.warning, full.warning);
    assert_eq!(bound(node.ledger(strand)), before);
    assert!(wallet.prove_exclusion(node.ledger(strand), source).is_err());
    let mut bytes = vec![];
    let pins = node.snapshot(&mut bytes).unwrap();
    let clean = Node::restore_with(&mut bytes.as_slice(), &pins, &mut Work, 8000).unwrap();
    assert_eq!(clean.ledger(strand).audit_live_supply().unwrap(), live);
    assert!(
        wallet
            .prove_exclusion(clean.ledger(strand), source)
            .is_err()
    );

    assert_eq!(
        clean.ledger(strand).spend_height(&marker.unwrap()),
        Some(61)
    );
    assert_eq!(bound(clean.ledger(strand)), before);
    assert_eq!(
        clean.ledger(strand).funding_payments(61).unwrap().count(),
        1
    );
    for chain in [node.ledger(strand), clean.ledger(strand)] {
        let frame = frame_at(&chain.trail.frames, 61).unwrap();
        if cfg!(feature = "paid-checkpoints") {
            assert_eq!(frame.miner(0), Some(16_501));
            assert_eq!(frame.miner(1), Some(16_500));
            assert_eq!(frame.miner(15), Some(16_500));
            assert_eq!(frame.miner(16), None);
        } else {
            assert_eq!(frame.miner(0), Some(18_858));
            assert_eq!(frame.miner(2), Some(18_858));
            assert_eq!(frame.miner(3), Some(18_857));
            assert_eq!(frame.miner(13), Some(18_857));
            assert_eq!(frame.miner(14), None);
        }
    }

    // Simulate an inconsistent accepted input in the test's private copy
    // of the retained facts. No consensus validation rule is bypassed.
    let chain = node.history.ledger_mut(strand);
    let frame = Arc::make_mut(chain.trail.frames.back_mut().unwrap());
    let Bodies::Local(records) = &frame.bodies else {
        panic!("expected pruned body")
    };
    let mut changed: Vec<_> = records
        .iter()
        .map(|r| Transfer::from_bytes(&r.bytes()).unwrap())
        .collect();
    changed[0].rows[0].retain(|&id| id != source);
    frame.bodies = Bodies::Local(changed.into());
    let proof = wallet.prove_exclusion(chain, source).unwrap();
    let wire = proof.bytes();
    assert_eq!(wire.len(), 202);
    let proof = SafetyProof::from_bytes(&wire).unwrap();
    assert!(proof.verify(&clean).is_err());
    let other = Node::with_history(node.history.clone());
    let mut network = Network::default();
    for (peer, n) in [node, other, clean].into_iter().enumerate() {
        network.add(peer as _, n).unwrap();
    }
    network.connect(0, 1).unwrap();
    network.connect(1, 2).unwrap();
    let mut invalid = wire.clone();
    invalid[14] ^= 1;
    assert!(
        network
            .report(0, SafetyProof::from_bytes(&invalid).unwrap())
            .is_err()
    );
    assert!(network.node(0).unwrap().halt_proof().is_none());
    assert_eq!(network.report(0, proof).unwrap(), 2);
    assert_eq!(network.report(0, proof).unwrap(), 0);
    for peer in [0, 1] {
        let stopped = network.node(peer).unwrap();
        assert!(stopped.difficulties().is_err());
        assert!(
            stopped
                .assemble(test_solution(stopped.tips()), 8000, &wallet)
                .is_err()
        );
        assert_eq!(stopped.halt_proof().unwrap().bytes(), wire);
    }
    assert!(network.node(2).unwrap().halt_proof().is_none());
    network.tick(5000).unwrap();
    // The injected inconsistency is only in the cached frame. The actual
    // snapshot still holds the original, clean row. Never restore a halt
    // without revalidating its evidence against the reconstructed facts.
    let mut snapshot = vec![];
    let pins = network.node(0).unwrap().snapshot(&mut snapshot).unwrap();
    assert_eq!(
        Node::restore_with(&mut snapshot.as_slice(), &pins, &mut Work, 8000).err(),
        Some(Error("source is a possible signer"))
    );
}

#[test]
fn retained_frames_follow_chain_order_across_wrap() {
    use crate::protocol::{LOOP_START, MAX_HEIGHT};
    let mut trail = Trail::default();
    for h in [MAX_HEIGHT - 1, MAX_HEIGHT, LOOP_START + 1, LOOP_START + 2] {
        trail.frames.push_back(Arc::new(reward(h, 1)));
        assert_eq!(frame_at(&trail.frames, h).unwrap().height, h);
    }
    assert!(frame_at(&trail.frames, LOOP_START).is_none());
    trail.expire(LOOP_START);
    assert!(frame_at(&trail.frames, MAX_HEIGHT).is_none());
    assert_eq!(
        frame_at(&trail.frames, LOOP_START + 1).unwrap().height,
        LOOP_START + 1
    );
}

// Exercise only the integer verifier. Assign this synthetic value to
// each share so the aggregate budget and feasible assignments differ.
fn reward(height: u64, share: u64) -> Frame {
    Frame {
        ages: crate::protocol::SpendAges::default(),
        height,
        prover: 0,
        reward: share * coinbase_outputs(0) as u64,
        bodies: Bodies::Local(Arc::new([])),
        groups: vec![],
        debit: Spend::default(),
    }
}

fn payment_frame(height: u64, payments: Vec<Transfer>) -> Frame {
    let mut end = FIRST_PAYMENT_INDEX;
    let groups = payments
        .iter()
        .map(|tx| {
            end += u32::from(tx.outputs);
            records::Group {
                end,
                ..Default::default()
            }
        })
        .collect();
    Frame {
        groups,
        bodies: Bodies::Local(payments.into()),
        ..reward(height, 0)
    }
}

#[test]
fn immature_reward_slots_round_individually_across_wrap() -> Result<()> {
    use crate::amount::RETAINED_LIMIT;
    use crate::protocol::{LOOP_START, MAX_HEIGHT, TAIL_SUBSIDY};

    // At a one-atom shortfall every positive share here loses one atom.
    let prover = u64::from(cfg!(feature = "paid-checkpoints"));
    let pools = crate::ledger::PoolLedger::test_snapshot(MAX_HEIGHT, RETAINED_LIMIT, 0, 1, prover)?;
    let payments = [1, 2, 2].map(|outputs| Transfer {
        fee: 1,
        moved: 0,
        outputs,
        rows: vec![],
    });
    let mut frame = payment_frame(MAX_HEIGHT, payments.into());
    frame.reward = TAIL_SUBSIDY + 3;
    let slots = if cfg!(feature = "paid-checkpoints") {
        16
    } else {
        11
    };
    assert_eq!(frame.reward_outputs(), slots);
    if cfg!(feature = "paid-checkpoints") {
        frame.prover = 1;
    }
    let adjusted_prover = frame.prover.saturating_sub(1);
    let mut trail = Trail::default();
    trail.frames.push_back(Arc::new(frame));
    let pool = trail.spend_pool(
        LOOP_START + 1,
        crate::protocol::SpendAges::default(),
        &pools,
    )?;
    assert_eq!(
        pool.locked_rewards,
        TAIL_SUBSIDY + 3 - slots as u64 + adjusted_prover
    );
    assert_eq!(pool.previous_ceiling, RETAINED_LIMIT - pool.locked_rewards);
    assert_eq!(pool.current_ceiling, 0);
    Ok(())
}

#[test]
fn fees_need_distinct_sources_that_can_actually_pay_them() {
    let mut trail = Trail::default();
    for (height, amount) in [(61, 12), (62, 9)] {
        trail.frames.push_back(Arc::new(reward(height, amount)));
    }
    let ring = vec![
        OutputId {
            height: 61,
            index: 0,
        },
        OutputId {
            height: 62,
            index: 0,
        },
    ];
    let transfer = |fee| Transfer {
        fee,
        moved: 0,
        outputs: 1,
        rows: vec![ring.clone()],
    };
    let check = |second| {
        trail.stage(
            payment_frame(122, vec![transfer(10), transfer(second)]),
            DecimalScale::default(),
            &BTreeMap::new(),
        )
    };
    assert!(check(9).is_ok());
    // 21 atoms in total, but only one output can pay a fee of 10.
    assert_eq!(
        check(10).err(),
        Some(Error("more inputs than distinct possible sources"))
    );
}

#[test]
fn separate_receipts_can_exceed_backing_without_a_public_contradiction() {
    // All 16 alternatives have exactly 100 atoms. Compare the same public
    // payment with no receipts, either receipt alone, and both together.
    let mut trail = Trail::default();
    let mut ring = Vec::new();
    for height in 61..=76 {
        trail.frames.push_back(Arc::new(reward(height, 100)));
        ring.push(OutputId { height, index: 0 });
    }
    let check = |claims: &[(u32, u64)]| {
        let receipts: BTreeMap<_, _> = claims
            .iter()
            .map(|&(slot, amount)| {
                (
                    OutputId {
                        height: 136,
                        index: FIRST_PAYMENT_INDEX + slot,
                    },
                    amount,
                )
            })
            .collect();
        let payment = Transfer {
            fee: 0,
            moved: 0,
            outputs: 2,
            rows: vec![ring.clone()],
        };
        let frame = payment_frame(136, vec![payment]);
        trail.stage_observed(frame, DecimalScale::default(), &receipts, &receipts)
    };
    assert!(check(&[]).is_ok());
    assert!(check(&[(0, 100)]).is_ok());
    assert!(check(&[(1, 100)]).is_ok());
    assert!(check(&[(0, 101)]).is_err());
    assert!(check(&[(0, 100), (1, 0)]).is_ok());
    assert!(check(&[(0, 100), (1, 100)]).is_err());
}

#[test]
fn a_migration_can_require_more_than_one_old_source() {
    let boundary = crate::protocol::RETAIN;
    let height = boundary + 90;
    let id = |height| OutputId { height, index: 0 };
    let previous = [10, 20, 2, 3, 90]
        .into_iter()
        .enumerate()
        .map(|(i, v)| Arc::new(reward(boundary - 3 + i as u64, v)))
        .collect();
    let candidate = payment_frame(
        height,
        vec![Transfer {
            fee: 0,
            moved: 23,
            outputs: 1,
            rows: vec![
                vec![id(boundary - 3), id(boundary - 2), id(boundary + 1)],
                vec![id(boundary - 1), id(boundary), id(boundary + 1)],
            ],
        }],
    );
    let graph = Graph {
        previous: &previous,
        candidate: &candidate,
        scale: DecimalScale::at_height(height),
        held: &BTreeMap::new(),
        receipts: &BTreeMap::new(),
    };
    let choices = |index| {
        graph
            .funding_choices(Input {
                payment: Origin::payment(height, 0),
                index,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(choices(0), [id(boundary - 2)]);
    assert_eq!(choices(1), [id(boundary)]);
}

#[test]
fn full_batch_needs_64_distinct_sources_and_exact_backing() -> Result<()> {
    use crate::{
        RING_SIZE,
        protocol::RETAIN,
        transaction::{BATCH_SIZE, MIN_BATCH_FEE},
    };
    let mut trail = Trail::default();
    let mut rows = Vec::new();
    for lane in 0..BATCH_SIZE / RING_SIZE {
        let mut ring = Vec::new();
        for j in 0..RING_SIZE {
            let height = RETAIN + 1 - BATCH_SIZE as u64 + (lane * RING_SIZE + j) as u64;
            trail.frames.push_back(Arc::new(reward(height, 100)));
            ring.push(OutputId { height, index: 0 });
        }
        rows.extend(std::iter::repeat_n(ring, RING_SIZE));
    }
    let transfer = Transfer {
        fee: MIN_BATCH_FEE,
        moved: 100 * BATCH_SIZE as u64,
        outputs: BATCH_SIZE as u8,
        rows,
    };
    let check = |tx: &Transfer| -> Result<()> {
        let tx = Transfer::from_bytes(&tx.bytes())?;
        let frame = payment_frame(RETAIN + 61, vec![tx]);
        trail.stage(frame, DecimalScale::default(), &BTreeMap::new())?;
        Ok(())
    };
    check(&transfer)?;
    let mut invalid = Transfer::from_bytes(&transfer.bytes())?;
    invalid.fee -= 1;
    assert!(Transfer::from_bytes(&invalid.bytes()).is_err());
    invalid.fee += 1;
    invalid.moved += 1;
    assert!(check(&invalid).is_err());
    invalid.moved -= 1;
    invalid.rows[0] = invalid.rows[BATCH_SIZE - 1].clone();
    assert!(check(&invalid).is_err());
    invalid.rows.truncate(1);
    assert!(Transfer::from_bytes(&invalid.bytes()).is_err());
    // A one-input, one-output record now has the shape of a solo renewal.
    // Its single source still cannot fund the original 64-receipt debit.
    invalid.outputs = 1;
    assert!(check(&invalid).is_err());
    invalid.fee = crate::transaction::RENEWAL_FEE;
    invalid.moved = 100;
    check(&invalid)?;
    invalid.moved += 1;
    assert!(check(&invalid).is_err());
    invalid.moved -= 1;
    invalid.fee -= 1;
    assert!(Transfer::from_bytes(&invalid.bytes()).is_err());
    invalid.fee = invalid.moved;
    assert!(Transfer::from_bytes(&invalid.bytes()).is_err());
    invalid.fee = crate::transaction::RENEWAL_FEE;
    invalid.rows[0].truncate(1);
    assert!(Transfer::from_bytes(&invalid.bytes()).is_err());
    Ok(())
}

// Compiled by run-rust.sh inside a test-only copy of ledger::trail::tests.
mod serial_trial {
    use super::*;
    use crate::ledger::PoolLedger;
    use crate::output::{Account, Payment, Role};
    use crate::transaction::{self, Action, WorkLevel};
    use rand::{SeedableRng, rngs::StdRng};

    const SHARE: u64 = 16_500;

    fn prefix(through: u64) -> Result<(Trail, PoolLedger)> {
        let mut trail = Trail::default();
        let mut pools = PoolLedger::default();
        for height in 1..=through {
            let prev = height - 1;
            pools.apply_amounts(
                height,
                height * INITIAL_SUBSIDY,
                0,
                (prev > 0).then_some((prev, prev * INITIAL_SUBSIDY)),
            )?;
            trail.frames.push_back(Arc::new(reward(height, SHARE)));
        }
        Ok((trail, pools))
    }

    fn ring(height: u64) -> Vec<OutputId> {
        (0..16).map(|index| OutputId { height, index }).collect()
    }

    fn payment(row: Vec<OutputId>, fee: u64) -> Transfer {
        let t = Transfer {
            fee,
            moved: 0,
            outputs: if row.len() == 1 { 1 } else { 2 },
            rows: vec![row],
        };
        let bytes = t.bytes();
        assert_eq!(bytes.len(), 18 + 4 + 12 * t.rows[0].len());
        Transfer::from_bytes(&bytes).unwrap()
    }

    fn ordinary(height: u64, origins: &[u64]) -> Frame {
        let transfers = origins.iter().map(|&h| payment(ring(h), 1)).collect();
        let mut frame = payment_frame(height, transfers);
        frame.reward = INITIAL_SUBSIDY + origins.len() as u64;
        frame
    }

    #[test]
    fn one_atom_rejected_atomically_then_continue() -> Result<()> {
        let (_, mut pools) = prefix(60)?;
        let prior = pools.supply();
        let next = 61 * INITIAL_SUBSIDY;
        let carry = [(60, 60 * INITIAL_SUBSIDY)];
        for bad in [next + 1, next - 1, u64::MAX] {
            assert_eq!(
                pools.apply_amounts(61, bad, 16, carry).err(),
                Some(Error("incorrect master pool balance"))
            );
            assert_eq!(pools.supply(), prior);
        }
        assert!(
            pools
                .apply_amounts(61, next, 16, [(60, carry[0].1 + 1)])
                .is_err()
        );
        assert_eq!(pools.supply(), prior);
        pools.apply_amounts(61, next, 16, carry)?;
        pools.apply_amounts(62, next + INITIAL_SUBSIDY, 0, [(61, next)])?;
        assert_eq!(pools.supply().remaining, 62 * INITIAL_SUBSIDY);
        Ok(())
    }

    #[test]
    fn fresh_names_do_not_replace_distinct_funding() -> Result<()> {
        let (trail, mut pools) = prefix(61)?;
        let mut two = payment(ring(1), 1);
        two.rows.push(ring(2));
        assert_eq!(Transfer::from_bytes(&two.bytes())?.bytes().len(), 410);
        let room = trail.spend_pool(62, crate::protocol::SpendAges::default(), &pools)?;
        assert_eq!(room.current_ceiling, 32 * SHARE);
        for n in 1..=32 {
            let mut origins = vec![1; n];
            let stage = trail.check_frame(ordinary(62, &origins), &pools);
            if n <= 16 {
                assert_eq!(stage?.assigned.len(), n);
            } else {
                assert_eq!(
                    stage.err(),
                    Some(Error("more inputs than distinct possible sources"))
                );
                origins[16..].fill(2);
                assert_eq!(
                    trail
                        .check_frame(ordinary(62, &origins), &pools)?
                        .assigned
                        .len(),
                    n
                );
            }
        }
        // Public master arithmetic in isolation admits the 17 one-atom fees.
        pools.apply_amounts(62, 62 * INITIAL_SUBSIDY, 17, [(61, 61 * INITIAL_SUBSIDY)])?;
        assert_eq!(pools.supply().remaining, 62 * INITIAL_SUBSIDY);
        Ok(())
    }

    #[test]
    fn retained_rows_still_constrain_the_next_block() -> Result<()> {
        for first in 1..=16 {
            let (mut trail, mut pools) = prefix(60)?;
            let changes = trail.check_frame(ordinary(61, &vec![1; first]), &pools)?;
            trail.commit(changes);
            pools.apply_amounts(
                61,
                61 * INITIAL_SUBSIDY,
                first as u64,
                [(60, 60 * INITIAL_SUBSIDY)],
            )?;
            let mut rows = vec![1; 17 - first];
            let failed = trail.check_frame(ordinary(62, &rows), &pools);
            assert_eq!(
                failed.err(),
                Some(Error("more inputs than distinct possible sources"))
            );
            assert_eq!(trail.assigned.len(), first);
            *rows.last_mut().unwrap() = 2;
            let good = trail.check_frame(ordinary(62, &rows), &pools)?;
            trail.commit(good);
            assert_eq!(trail.assigned.len(), 17);
        }
        Ok(())
    }

    #[test]
    fn separate_and_joint_receipts() -> Result<()> {
        let (trail, pools) = prefix(60)?;
        let changes = trail.check_frame(ordinary(61, &[1; 16]), &pools)?;
        assert_eq!(changes.assigned.len(), 16);
        let inspect = |claims: &[(u32, u64)]| {
            let receipts = claims
                .iter()
                .map(|&(i, v)| {
                    (
                        OutputId {
                            height: 61,
                            index: FIRST_PAYMENT_INDEX + i,
                        },
                        v,
                    )
                })
                .collect::<BTreeMap<_, _>>();
            trail.stage_observed(
                ordinary(61, &[1; 16]),
                DecimalScale::default(),
                &receipts,
                &receipts,
            )
        };
        inspect(&[])?;
        inspect(&[(0, 8250)])?;
        inspect(&[(1, 8250)])?;
        inspect(&[(0, 8250), (1, 8249)])?;
        inspect(&[(0, 8249), (1, 8250)])?;
        assert!(inspect(&[(0, 8250), (1, 8250)]).is_err());
        Ok(())
    }

    #[test]
    fn different_slots_can_still_share_a_budget() -> Result<()> {
        let (mut trail, pools) = prefix(60)?;
        let changes = trail.check_frame(ordinary(61, &[1; 16]), &pools)?;
        trail.commit(changes);
        for height in 62..=70 {
            trail.frames.push_back(Arc::new(reward(height, SHARE)));
        }
        let check = |second: u64| {
            let transfers = [8249, second]
                .into_iter()
                .enumerate()
                .map(|(i, fee)| {
                    payment(
                        vec![OutputId {
                            height: 61,
                            index: FIRST_PAYMENT_INDEX + i as u32,
                        }],
                        fee,
                    )
                })
                .collect();
            trail.stage(
                payment_frame(71, transfers),
                DecimalScale::default(),
                &BTreeMap::new(),
            )
        };
        assert_eq!(check(8248)?.assigned.len(), 2);
        let error = check(8251)
            .err()
            .expect("two fees over the common source limit");
        assert_eq!(error, Error("payment trail cannot fund public withdrawals"));
        println!("shared budget rejected by {:?}", error);
        Ok(())
    }

    #[test]
    fn signed_full_overlap_and_pruning() -> Result<()> {
        // Test-only deterministic miner key. All transactions are honestly generated.
        // As in XAD's node tests, only ticket work is stubbed.
        let mut node = Node::new();
        let strand = Strand::new(0)?;
        let mut rng = StdRng::seed_from_u64(731);
        let miner = Wallet::generate(&mut StdRng::seed_from_u64(91));
        let account = Account::generate(&mut StdRng::seed_from_u64(91));
        let a = Wallet::generate(&mut rng);
        let b = Wallet::generate(&mut rng);
        for height in 1..=60 {
            let block = node.assemble(test_solution(node.tips()), height * 120, &miner)?;
            node.accept_with(block, &mut Work, height * 120)?;
        }
        let mut markers = std::collections::BTreeSet::new();
        let mut sizes = std::collections::BTreeSet::new();
        for id in ring(1) {
            let chain = node.ledger(strand);
            let opening = chain
                .output(id)
                .unwrap()
                .open(&account, strand, Role::Ordinary)
                .unwrap();
            assert_eq!(opening.amount, SHARE);
            let spend = transaction::Spend {
                id,
                action: Action::Ordinary,
                opening,
            };
            let tx = transaction::build_with_work(
                chain,
                &chain.decoys(),
                &[spend],
                &mut [
                    Payment::ordinary(a.address(), 8250),
                    Payment::ordinary(b.address(), 8249),
                ],
                1,
                WorkLevel::default(),
                &mut rng,
            )?;
            assert_eq!(tx.possible_sources(0), ring(1));
            assert!(markers.insert(tx.serials().next().unwrap().marker()));
            sizes.insert((tx.bytes().len(), tx.conservation_bytes()));
            node.submit(tx, 0)?;
        }
        let block = node.assemble(test_solution(node.tips()), 61 * 120, &miner)?;
        assert_eq!(block.transactions().count(), 16);
        assert_eq!(block.master().reward(), INITIAL_SUBSIDY + 16);
        node.accept_with(block, &mut Work, 61 * 120)?;
        let live = node.ledger(strand).audit_live_supply()?;
        assert_eq!(live.current, 61 * INITIAL_SUBSIDY);
        for tag in &markers {
            assert_eq!(node.ledger(strand).spend_height(tag), Some(61));
        }
        assert_eq!(a.balance(node.ledger(strand))?.total, 16 * 8250);
        assert_eq!(b.balance(node.ledger(strand))?.total, 16 * 8249);
        node.set_slave_window(strand, 0)?;
        assert_eq!(node.ledger(strand).audit_live_supply()?, live);
        assert_eq!(a.balance(node.ledger(strand))?.total, 16 * 8250);
        assert_eq!(b.balance(node.ledger(strand))?.total, 16 * 8249);
        let mut bytes = vec![];
        let pins = node.snapshot(&mut bytes)?;
        let restored = Node::restore_with(&mut bytes.as_slice(), &pins, &mut Work, 8000)?;
        assert_eq!(restored.ledger(strand).audit_live_supply()?, live);
        assert_eq!(a.balance(restored.ledger(strand))?.total, 16 * 8250);
        assert_eq!(b.balance(restored.ledger(strand))?.total, 16 * 8249);
        for tag in &markers {
            assert_eq!(restored.ledger(strand).spend_height(tag), Some(61));
        }
        println!(
            "signed overlap = 16. (encoded, conservation) byte sizes = {:?}",
            sizes
        );
        Ok(())
    }
}

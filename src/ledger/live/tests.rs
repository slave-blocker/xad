use super::*;
use crate::codec::{Decode, Encode, Reader};
use crate::ledger::PoolLedger;
use crate::protocol::{LOOP_START, REWARD_AGE, SPEND_AGE, TAIL_SUBSIDY};
use crate::transaction::{BATCH_SIZE, MIN_BATCH_FEE as BATCH_FEES};

const INITIAL: u64 = RETAIN * INITIAL_SUBSIDY;
// These fixtures omit checkpoint rewards. The reserve also budgets for
// potential future prover issuance on the paid network.
const MINER_TAIL: u64 = RETAIN * TAIL_SUBSIDY;
const EARLY: u64 = BATCH_FEES + BATCH_SIZE as u64;

// Generate public integer statements only. No private amounts or claims
// about the existence of wallet transactions for these extremes are needed.
fn pool(h: u64, slots: &[(u64, u64)], fees: u64) -> MasterPool {
    registered_pool(h, slots, fees, 0)
}

fn registered_pool(h: u64, slots: &[(u64, u64)], fees: u64, burned: u64) -> MasterPool {
    let mut bytes = vec![];
    let credit = subsidy(h) + slots.iter().map(|&(_, v)| v).sum::<u64>() - burned;
    credit.encode(&mut bytes);
    ((1u32 << 31) | ((burned as u32) << 2) | slots.len() as u32).encode(&mut bytes);
    fees.encode(&mut bytes);
    #[cfg(feature = "paid-checkpoints")]
    0u64.encode(&mut bytes);
    for (height, amount) in slots {
        height.encode(&mut bytes);
        amount.encode(&mut bytes);
    }
    MasterPool::from_bytes(&bytes).unwrap()
}

#[test]
fn a_mixed_master_cannot_count_a_registration_burn_as_settlement_fees() -> Result<()> {
    let ages = SpendAges::default();
    let mut full = PoolLedger::test_snapshot(RETAIN, INITIAL, 0, 0, 0)?;
    let mut window = Window::new(HISTORY_LIMIT)?;
    let mut carry = 0;
    for offset in 1..=REWARD_AGE + 2 {
        let height = RETAIN + offset;
        let burn = if offset == REWARD_AGE + 1 {
            BATCH_SIZE as u64
        } else {
            0
        };
        let slots = [(height - 1, carry)];
        let master = registered_pool(height, &slots[..usize::from(carry > 0)], burn, burn);
        window.push(height, subsidy(height), &master, 0, 0, ages)?;
        full.apply_master(height, &master, ages)?;
        carry = master.created();
    }

    // Settle the previous 64 seats and register two others on the same master.
    let height = RETAIN + REWARD_AGE + 3;
    let slots = [(RETAIN, EARLY), (height - 1, carry)];
    let short = registered_pool(height, &slots, BATCH_FEES, 2);
    assert!(
        window
            .push(
                height,
                subsidy(height) + short.miner_fees(),
                &short,
                1,
                0,
                ages
            )
            .is_err()
    );
    let miner_fees = BATCH_FEES + 3;
    let master = registered_pool(height, &slots, miner_fees + 2, 2);
    window.push(height, subsidy(height) + miner_fees, &master, 1, 0, ages)?;
    full.apply_master(height, &master, ages)?;
    assert_eq!(window.live.burned, BATCH_SIZE as u64 + 2);
    assert_eq!(window.live.current, carry + EARLY + subsidy(height) - 2);
    assert_eq!(full.pool_balance(height), Some(window.live.current));
    assert_eq!(full.pool_balance(RETAIN), Some(INITIAL - EARLY));
    assert_eq!(
        full.supply().remaining + window.live.burned,
        full.supply().issued
    );
    Ok(())
}

#[test]
fn registration_burn_survives_cuts_without_becoming_issuance_or_expiry() -> Result<()> {
    let mut full = PoolLedger::default();
    let ages = SpendAges::default();
    for (period, burn) in [0u64, 64, 1, 0].into_iter().enumerate() {
        let start = period as u64 * RETAIN;
        let end = start + RETAIN;
        let mut window = Window::new(end)?;
        let before = full.supply();
        let mut carry = 0;
        for height in start + 1..=end {
            let burned = if height == start + REWARD_AGE + 1 {
                burn
            } else {
                0
            };
            let tip = u64::from(burned != 0) * 3;
            let slots = [(height - 1, carry)];
            let m = registered_pool(
                height,
                &slots[..usize::from(carry > 0)],
                burned + tip,
                burned,
            );
            assert_eq!(m.miner_fees(), tip);
            assert_eq!(m.burned(), burned);
            if burned > 0 {
                let mut refunded = m.bytes();
                refunded[..8].copy_from_slice(&(m.created() + burned).to_le_bytes());
                assert!(MasterPool::from_bytes(&refunded).is_err());
                let wrong = full.supply();
                assert!(
                    full.apply_amounts(height, m.created(), m.fees(), m.deductions())
                        .is_err()
                );
                assert_eq!(full.supply(), wrong);
                assert!(
                    window
                        .push(height, subsidy(height) + m.fees(), &m, 0, 0, ages)
                        .is_err()
                );
            }
            window.push(height, subsidy(height) + tip, &m, 0, 0, ages)?;
            full.apply_master(height, &m, ages)?;
            carry = m.created();
        }
        let live = window.finish()?;
        full.check_live(end, live)?;
        let closing = full.supply();
        assert_eq!(closing.issued, RETAIN * subsidy(end));
        assert_eq!(closing.burned, burn);
        assert_eq!(closing.remaining + burn, closing.issued);
        assert_eq!(closing.expired, before.remaining);
        if period > 0 {
            live.check_cut(before, closing)?;
            assert!(
                live.check_cut(
                    before,
                    Supply {
                        burned: burn + 1,
                        ..closing
                    }
                )
                .is_err()
            );
        }
        let mut bytes = Vec::new();
        full.encode(&mut bytes);
        let restored = PoolLedger::read(end, &mut Reader::new(&bytes))?;
        assert_eq!(restored, full);
        full = restored;
    }
    Ok(())
}

// Independent closed form for a period with optional early renewals.
// Renew the rest on the last eligible master, before expiry.
fn statement(height: u64, total: u64) -> MasterPool {
    let boundary = previous_period(height);
    let offset = height - boundary;
    let gross = |n: u64| match n {
        RETAIN => total,
        _ if boundary == 0 || total == 0 => 0,
        _ => n.min(SPEND_AGE) * EARLY,
    };
    let moved = gross(offset) - gross(offset - 1);
    let carry = gross(offset - 1) + (offset - 1) * subsidy(height);
    let mut slots = Vec::new();
    if moved > 0 {
        slots.push((boundary, moved));
    }
    if carry > 0 {
        slots.push((height - 1, carry));
    }
    pool(height, &slots, if moved == 0 { 0 } else { BATCH_FEES })
}

fn feed(window: &mut Window, height: u64, pool: &MasterPool) -> Result<()> {
    let batches = usize::from(pool.fees() > 0);
    window.push(
        height,
        subsidy(height) + pool.fees(),
        pool,
        batches,
        0,
        SpendAges::default(),
    )
}

fn imports(boundary: u64) -> u64 {
    match boundary {
        0 => 0,
        RETAIN => INITIAL,
        HISTORY_LIMIT => RETAINED_LIMIT,
        _ => 40_000,
    }
}

fn reconstruct(tip: u64) -> LiveSupply {
    let mut window = Window::new(tip).unwrap();
    for h in first_retained(tip)..=tip {
        let master = statement(h, imports(previous_period(h)));
        feed(&mut window, h, &master).unwrap();
    }
    window.finish().unwrap()
}

#[test]
fn live_state_repeats_without_carrying_a_lifetime_counter() {
    let early = Window::new(4 * RETAIN + 11).unwrap();
    let late = Window::new(MAX_HEIGHT - RETAIN + 11).unwrap();
    assert_eq!(early.length, RETAIN + 11);
    assert_eq!(late.length, early.length);
    assert_eq!(late.seen, 0);
    assert_eq!(early.live, late.live);
    assert!(Window::new(MAX_HEIGHT + 1).is_err());

    let live = LiveSupply {
        subsidies: MINER_TAIL,
        burned: 0,
        imported: RETAINED_LIMIT,
        required_opening: RETAINED_LIMIT,
        opening_floor: MINER_TAIL,
        reduction: MINER_TAIL,
        previous: RETAINED_LIMIT,
        current: 0,
    };
    let mut balance = RETAINED_LIMIT;
    for _ in 0..1000 {
        live.check_transition(balance, 0, live.remaining(), 0, MINER_TAIL)
            .unwrap();
        balance = live.remaining();
    }
    assert_eq!(balance, RETAINED_LIMIT);
    assert!(
        live.check_transition(balance, 0, balance + 1, 0, MINER_TAIL)
            .is_err()
    );
}

#[test]
fn surviving_masters_agree_with_genesis_replay_through_successive_cuts() {
    let mut full = PoolLedger::default();
    let mut opening = Supply::default();
    for h in 1..=4 * RETAIN + 11 {
        let master = statement(h, imports(previous_period(h)));
        full.apply_amounts(h, master.created(), master.fees(), master.deductions())
            .unwrap();
        if ![
            RETAIN,
            HISTORY_LIMIT - 1,
            HISTORY_LIMIT,
            3 * RETAIN,
            4 * RETAIN,
            4 * RETAIN + 11,
        ]
        .contains(&h)
        {
            continue;
        }
        let live = reconstruct(h);
        full.check_live(h, live).unwrap();
        assert_eq!(live.remaining(), full.supply().remaining);
        if h.is_multiple_of(RETAIN) {
            if h >= HISTORY_LIMIT {
                live.check_cut(opening, full.supply()).unwrap();
                let mut wrong = full.supply();
                wrong.expired += 1;
                assert!(live.check_cut(opening, wrong).is_err());
                wrong.expired -= 1;
                wrong.reduced += 1;
                assert!(live.check_cut(opening, wrong).is_err());
            }
            opening = full.supply();
        }
        match h {
            RETAIN => assert_eq!(live.previous, INITIAL),
            HISTORY_LIMIT => {
                assert_eq!(live.imported, INITIAL);
                assert_eq!(live.reduction, 2 * INITIAL - RETAINED_LIMIT);
            }
            _ if h == 3 * RETAIN => assert_eq!(live.reduction, MINER_TAIL),
            _ if h == 4 * RETAIN => assert_eq!(live.previous, MINER_TAIL + 40_000),
            _ if h < HISTORY_LIMIT => assert_eq!(live.imported, 0),
            _ => {
                assert_eq!(live.imported, 40_000);
                assert!(live.required_opening < live.opening_floor);
                assert_eq!(live.reduction, 0);
                assert_eq!(live.current, 11 * TAIL_SUBSIDY + EARLY * SPEND_AGE);
                let mut wrong = live;
                wrong.previous -= 1;
                wrong.current += 1;
                assert_eq!(wrong.remaining(), live.remaining());
                assert!(full.check_live(h, wrong).is_err());
                assert_eq!(live, reconstruct(MAX_HEIGHT - RETAIN + 11));
            }
        }
    }
}

fn opening(height: u64, remaining: u64) -> Result<PoolLedger> {
    let imported = remaining - RETAIN * subsidy(height);
    let expired = opening_floor(height - RETAIN).saturating_sub(imported);
    snapshot(height, remaining, expired, 0)
}

fn snapshot(height: u64, remaining: u64, expired: u64, reduced: u64) -> Result<PoolLedger> {
    PoolLedger::test_snapshot(height, remaining, expired, reduced, 0)
}

#[test]
fn snapshots_require_an_admissible_prior_opening() {
    let h = HISTORY_LIMIT;
    let kept = INITIAL;
    let expired = INITIAL;
    snapshot(h, kept, expired, 0).unwrap();
    for wrong in [
        expired - 1,
        expired + crate::amount::INITIAL_PROVER_ROOM + 1,
        u64::MAX,
    ] {
        assert!(snapshot(h, kept, wrong, 0).is_err());
    }
    assert!(snapshot(h, kept, expired - 1, 1).is_err());
    assert!(snapshot(h, RETAINED_LIMIT, 0, maximum_reduction(h) + 1).is_err());
    // At 3N the preceding period paid initial rewards. At 7N it paid tail rewards.
    let tail = MINER_TAIL;
    assert!(snapshot(LOOP_START, tail, MINER_TAIL, 0).is_err());
    snapshot(MAX_HEIGHT, tail, MINER_TAIL, 0).unwrap();
    assert!(snapshot(MAX_HEIGHT, tail, RETAINED_LIMIT + 1, 0).is_err());
    assert!(snapshot(MAX_HEIGHT + RETAIN, tail, MINER_TAIL, 0).is_err());
}

#[test]
fn rollover_preserves_old_backing_until_the_next_cut() {
    let initial = MINER_TAIL + 40_000;
    let mut full = opening(MAX_HEIGHT - RETAIN, initial).unwrap();
    let mut window = Window::new(LOOP_START + 11).unwrap();
    let apply = |p: &mut PoolLedger, h, m: &MasterPool| {
        p.apply_amounts(h, m.created(), m.fees(), m.deductions())
    };
    for h in MAX_HEIGHT - RETAIN + 1..=MAX_HEIGHT {
        let master = statement(h, 40_000);
        feed(&mut window, h, &master).unwrap();
        apply(&mut full, h, &master).unwrap();
    }
    assert_eq!(full.pool_balance(LOOP_START), Some(initial));
    assert_eq!(full.pool_balance(MAX_HEIGHT), Some(initial));
    let sealed = full.clone();
    let mut bytes = Vec::new();
    sealed.encode(&mut bytes);
    let revived = PoolLedger::read(MAX_HEIGHT, &mut Reader::new(&bytes)).unwrap();
    assert_eq!(revived, sealed);
    for h in [1, LOOP_START + 2, MAX_HEIGHT + 1] {
        let master = statement(LOOP_START + 1, 40_000);
        assert!(feed(&mut window, h, &master).is_err());
        assert!(apply(&mut full, h, &master).is_err());
        assert_eq!(full, sealed);
    }
    // The old physical label must not become a second source of funds.
    let duplicate = pool(
        LOOP_START + 1,
        &[(LOOP_START, EARLY), (MAX_HEIGHT, EARLY)],
        BATCH_FEES,
    );
    assert!(apply(&mut full, LOOP_START + 1, &duplicate).is_err());
    assert_eq!(full, sealed);
    for h in LOOP_START + 1..=LOOP_START + 11 {
        let master = statement(h, 40_000);
        feed(&mut window, h, &master).unwrap();
        apply(&mut full, h, &master).unwrap();
    }
    let live = window.finish().unwrap();
    full.check_live(LOOP_START + 11, live).unwrap();
    assert_eq!(live.opening_floor, MINER_TAIL);
    assert_eq!(live, reconstruct(4 * RETAIN + 11));
    assert_eq!(full.pool_balance(MAX_HEIGHT), Some(live.previous));
    assert_eq!(full.pool_balance(LOOP_START), Some(live.previous));
    assert_eq!(full.supply().issued, MINER_TAIL + 11 * TAIL_SUBSIDY);
    for h in LOOP_START + 12..=MAX_HEIGHT {
        apply(&mut full, h, &statement(h, 40_000)).unwrap();
        if h == LOOP_START + RETAIN {
            assert_eq!(full.pool_balance(MAX_HEIGHT), None);
            assert_eq!(full.pool_balance(LOOP_START), None);
            assert_eq!(full.supply().expired, MINER_TAIL);
            assert_eq!(full.supply().issued, MINER_TAIL);
        }
    }
    assert_eq!(full, sealed);
}

#[test]
fn a_quiet_boundary_needs_only_its_retained_subsidies() {
    assert_eq!(
        snapshot(3 * RETAIN, MINER_TAIL - 1, INITIAL, 0),
        Err(Error("boundary omits retained subsidies"))
    );
    opening(3 * RETAIN, MINER_TAIL).unwrap();
}

#[test]
fn periods_without_payments_expire_only_the_previous_issuance() -> Result<()> {
    let mut full = PoolLedger::default();
    for period in 0..4 {
        let last = (period + 1) * RETAIN;
        let mut window = Window::new(last)?;
        let before = full.supply();
        for height in period * RETAIN + 1..=last {
            let master = statement(height, 0);
            feed(&mut window, height, &master)?;
            full.apply_amounts(height, master.created(), master.fees(), master.deductions())?;
        }
        let live = window.finish()?;
        full.check_live(last, live)?;
        assert_eq!(live.imported, 0);
        assert_eq!(live.remaining(), RETAIN * subsidy(last));
        if last >= HISTORY_LIMIT {
            live.check_cut(before, full.supply())?;
            assert_eq!(full.supply().expired, before.remaining);
        }
    }
    Ok(())
}

#[test]
fn old_residual_cancels_but_the_origin_of_imports_still_matters() {
    let boundary = 3 * RETAIN;
    let gross = MINER_TAIL + 100_000;
    let mut insufficient = opening(boundary, gross - 1).unwrap();
    let mut exact = opening(boundary, gross).unwrap();
    let mut surplus = opening(boundary, gross + 1).unwrap();
    let low = insufficient.supply();
    let enough = exact.supply();
    let extra = surplus.supply();
    let mut window = Window::new(boundary + RETAIN).unwrap();
    for h in boundary + 1..=boundary + RETAIN {
        let master = statement(h, gross);
        feed(&mut window, h, &master).unwrap();
        let apply = |p: &mut PoolLedger| {
            p.apply_amounts(h, master.created(), master.fees(), master.deductions())
        };
        apply(&mut exact).unwrap();
        apply(&mut surplus).unwrap();
        if h == boundary + RETAIN {
            let before = insufficient.clone();
            assert_eq!(
                apply(&mut insufficient),
                Err(Error("overdrawn source pool"))
            );
            assert_eq!(insufficient, before);
        } else {
            apply(&mut insufficient).unwrap();
        }
    }
    let live = window.finish().unwrap();
    assert_eq!(live.required_opening, gross);
    assert!(live.required_opening > live.opening_floor);
    assert_eq!(live.remaining(), MINER_TAIL + gross);
    assert_eq!(
        live.check_cut(low, exact.supply()),
        Err(Error("insufficient opening balance"))
    );
    live.check_cut(enough, exact.supply()).unwrap();
    live.check_cut(extra, surplus.supply()).unwrap();
    exact.check_live(boundary + RETAIN, live).unwrap();
    surplus.check_live(boundary + RETAIN, live).unwrap();
}

#[test]
fn missing_headers_allow_the_smallest_separately_rounded_split() {
    for boundary in [HISTORY_LIMIT, LOOP_START] {
        let reward = subsidy(boundary);
        for reduction in [0, 1, maximum_reduction(boundary)] {
            let ratio = Ratio {
                kept: RETAINED_LIMIT,
                before: RETAINED_LIMIT + reduction,
            };
            let minimum = (1..=MIN_BLOCK_OUTPUTS)
                .map(|count| {
                    (0..count as u32)
                        .map(|slot| {
                            let amount =
                                crate::protocol::reward_share(reward, count, slot).unwrap();
                            ratio.divide(amount).0
                        })
                        .sum::<u64>()
                })
                .min()
                .unwrap();
            if reduction == 1 {
                assert_eq!(minimum, reward - MIN_BLOCK_OUTPUTS as u64);
            }
            assert_eq!(
                locked_subsidies(boundary, boundary + 1, reduction, REWARD_AGE),
                (REWARD_AGE - 1) * minimum
            );
            assert_eq!(
                locked_subsidies(boundary, boundary + REWARD_AGE, reduction, REWARD_AGE),
                0
            );
        }
    }
}

#[test]
fn only_a_full_opening_can_have_reduced_locked_rewards() {
    let b = HISTORY_LIMIT;
    let locked = locked_subsidies(b, b + 1, maximum_reduction(b), REWARD_AGE);
    let full = (REWARD_AGE - 1) * INITIAL_SUBSIDY;
    assert!(locked < full);
    let mut window = Window::new(b + RETAIN).unwrap();
    window
        .renew(b, b + 1, RETAINED_LIMIT - locked, REWARD_AGE)
        .unwrap();
    assert_eq!(window.live.required_opening, RETAINED_LIMIT);
    let mut window = Window::new(b + RETAIN).unwrap();
    window.renew(b, b + 1, EARLY, REWARD_AGE).unwrap();
    assert_eq!(window.live.required_opening, EARLY + full);
    assert!(window.renew(b, b + 2, RETAINED_LIMIT, REWARD_AGE).is_err());
}

#[test]
fn internal_renewals_cannot_count_the_same_backing_twice() {
    let mut window = Window::new(RETAIN + REWARD_AGE + 1).unwrap();
    window.seen = RETAIN + REWARD_AGE - 1;
    window.live.previous = INITIAL;
    window
        .renew(RETAIN, RETAIN + REWARD_AGE, INITIAL - 1, REWARD_AGE)
        .unwrap();
    assert_eq!(
        window.renew(RETAIN, RETAIN + REWARD_AGE + 1, 2, REWARD_AGE),
        Err(Error("excess internal renewal")),
    );
}

#[test]
fn a_renewal_must_leave_locked_subsidies_even_without_old_bodies() {
    let h = RETAIN + 1;
    let max = INITIAL - (REWARD_AGE - 1) * INITIAL_SUBSIDY;
    let mut window = Window::new(HISTORY_LIMIT).unwrap();
    let above_limit = pool(
        h,
        &[(RETAIN, max + crate::amount::INITIAL_PROVER_ROOM + 1)],
        BATCH_FEES,
    );
    let too_much = pool(h, &[(RETAIN, max + 1)], BATCH_FEES);
    assert_eq!(
        feed(&mut window, h, &above_limit),
        Err(Error("impossible opening balance"))
    );
    let mut pinned = opening(RETAIN, INITIAL).unwrap();
    assert_eq!(
        pinned.apply_amounts(
            h,
            too_much.created(),
            too_much.fees(),
            too_much.deductions()
        ),
        Err(Error("renewal consumes immature rewards")),
    );
    let valid = pool(h, &[(RETAIN, max)], BATCH_FEES);
    feed(&mut Window::new(HISTORY_LIMIT).unwrap(), h, &valid).unwrap();
    pinned
        .apply_amounts(h, valid.created(), valid.fees(), valid.deductions())
        .unwrap();
}

#[test]
fn early_blocks_allow_zero_renewals_but_no_unfunded_fees() {
    for boundary in [RETAIN, HISTORY_LIMIT, LOOP_START, MAX_HEIGHT - RETAIN] {
        for age in 1..=SPEND_AGE {
            for offset in 1..=age {
                let h = boundary + offset;
                check_renewals(h, boundary, 0, 0, 0, 0, age).unwrap();
                assert!(check_renewals(h, boundary, 0, 1, 0, 0, age).is_err());
                for (batches, solos) in [(1, 0), (2, 0), (SPEND_AGE, 0), (0, 1), (0, 2), (1, 3)] {
                    let fees = batches * BATCH_FEES + solos * RENEWAL_FEE;
                    let gross = fees + batches + solos;
                    let check =
                        |moved, bid| check_renewals(h, boundary, moved, bid, batches, solos, age);
                    check(gross, fees).unwrap();
                    check(gross + 9, fees + 9).unwrap();
                    assert!(check(gross - 1, fees).is_err());
                    assert!(check(gross, fees - 1).is_err());
                    assert!(check(gross, fees + 1).is_err());
                }
            }
            let next = boundary + age + 1;
            check_renewals(next, boundary, 0, 1, 0, 0, age).unwrap();
        }
    }
}

#[test]
fn early_release_moves_only_the_payment_hold_and_cannot_relock_it() -> Result<()> {
    let first = RETAIN + 1;
    let mut ledger = opening(RETAIN, INITIAL)?;
    let mut window = Window::new(HISTORY_LIMIT)?;
    let renewal = pool(first, &[(RETAIN, EARLY)], BATCH_FEES);
    feed(&mut window, first, &renewal)?;
    ledger.apply_amounts(first, renewal.created(), BATCH_FEES, renewal.deductions())?;

    // At offset two the net renewal is the only possible current funding.
    let h = first + 1;
    let payment = pool(h, &[(first, renewal.created())], 1);
    let before = ledger.clone();
    assert!(
        ledger
            .apply_amounts(h, payment.created(), 1, payment.deductions())
            .is_err()
    );
    assert!(
        window
            .push(h, subsidy(h) + 1, &payment, 0, 0, SpendAges::default())
            .is_err()
    );
    for bad_age in [0, SPEND_AGE + 1] {
        assert!(
            ledger
                .apply_amounts_with_age(h, payment.created(), 1, payment.deductions(), bad_age)
                .is_err()
        );
    }
    let net = EARLY - BATCH_FEES;
    assert!(
        ledger
            .apply_amounts_with_age(h, payment.created(), net + 1, payment.deductions(), 1)
            .is_err()
    );
    assert_eq!(ledger, before);
    ledger.apply_amounts_with_age(h, payment.created(), 1, payment.deductions(), 1)?;
    window.push(
        h,
        subsidy(h) + 1,
        &payment,
        0,
        0,
        SpendAges {
            payment: 1,
            ..SpendAges::default()
        },
    )?;
    assert_eq!(window.live.current, payment.created());
    assert_eq!(ledger.pool_balance(h), Some(window.live.current));
    let next = pool(h + 1, &[(h, payment.created())], net - 1);
    assert!(
        ledger
            .apply_amounts_with_age(h + 1, next.created(), net - 1, next.deductions(), 3)
            .is_err()
    );
    ledger.apply_amounts_with_age(h + 1, next.created(), net - 1, next.deductions(), 2)?;
    window.push(
        h + 1,
        subsidy(h + 1) + net - 1,
        &next,
        0,
        0,
        SpendAges {
            payment: 2,
            ..SpendAges::default()
        },
    )?;
    assert_eq!(ledger.pool_balance(h + 1), Some(window.live.current));
    Ok(())
}

#[test]
fn payment_queue_releases_multiple_holds_once_and_resets_at_a_cut() -> Result<()> {
    let mut holds = Immature::default();
    let ages = [10, 10, 10, 2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 1];
    let first = HISTORY_LIMIT + 1 - ages.len() as u64;
    for (i, age) in ages.into_iter().enumerate() {
        let height = first + i as u64;
        let moved = EARLY + i as u64;
        let rewards = (i as u64 + 1) * (INITIAL_SUBSIDY + BATCH_FEES);
        let locked = (0..=i as u64)
            .rev()
            .take(age as usize)
            .map(|j| EARLY + j - BATCH_FEES)
            .sum::<u64>();
        let minimum = rewards + locked;
        assert!(
            holds
                .advance(
                    height,
                    minimum - 1,
                    moved,
                    BATCH_FEES,
                    SpendAges {
                        payment: age,
                        ..SpendAges::default()
                    }
                )
                .is_err()
        );
        holds = holds.advance(
            height,
            minimum,
            moved,
            BATCH_FEES,
            SpendAges {
                payment: age,
                ..SpendAges::default()
            },
        )?;
    }
    let closing = SpendAges {
        payment: 1,
        ..SpendAges::default()
    };
    assert_eq!(holds.ages, closing);
    let first = HISTORY_LIMIT + 1;
    assert!(
        holds
            .advance(first, TAIL_SUBSIDY, 0, 0, SpendAges::default())
            .is_err()
    );
    holds.advance(first, TAIL_SUBSIDY, 0, 0, closing.later(1))?;
    Ok(())
}

#[test]
fn accelerated_payment_ages_leave_all_sixty_rewards_locked_until_due() -> Result<()> {
    let mut ledger = PoolLedger::default();
    ledger.apply_amounts(1, INITIAL_SUBSIDY, 0, [])?;
    for h in 2..=REWARD_AGE + 1 {
        let carry = (h - 1) * INITIAL_SUBSIDY;
        let advance = |ledger: &mut PoolLedger, fees| {
            ledger.apply_amounts_with_age(h, carry + INITIAL_SUBSIDY, fees, [(h - 1, carry)], 1)
        };
        if h <= REWARD_AGE {
            assert!(advance(&mut ledger, 1).is_err());
            advance(&mut ledger, 0)?;
        } else {
            assert!(advance(&mut ledger, INITIAL_SUBSIDY + 1).is_err());
            advance(&mut ledger, INITIAL_SUBSIDY)?;
        }
    }
    assert_eq!(
        ledger.supply().remaining,
        (REWARD_AGE + 1) * INITIAL_SUBSIDY
    );
    Ok(())
}

#[test]
fn require_complete_ordered_history_exact_carry_rewards_and_batches() {
    let strand = Strand::new(0).unwrap();
    let ledger = Ledger::new(strand);
    assert_eq!(ledger.audit_live_supply().unwrap(), LiveSupply::default());
    assert!(LiveSupply::from_masters(strand, 1, ledger.masters()).is_err());
    assert!(Window::new(u64::MAX).is_err());
    let mut window = Window::new(2).unwrap();
    let first = pool(1, &[], 0);
    assert!(
        window
            .push(1, INITIAL_SUBSIDY + 1, &first, 0, 0, SpendAges::default())
            .is_err()
    );
    feed(&mut window, 1, &first).unwrap();
    let fee = pool(2, &[(1, INITIAL_SUBSIDY)], 1);
    assert_eq!(
        window.push(2, INITIAL_SUBSIDY + 1, &fee, 0, 0, SpendAges::default()),
        Err(Error("immature claims exceed pool credit")),
    );
    let mut window = Window::new(2).unwrap();
    feed(&mut window, 1, &first).unwrap();
    assert!(feed(&mut window, 1, &first).is_err());
    assert!(feed(&mut window, 2, &pool(2, &[(1, INITIAL_SUBSIDY - 1)], 0)).is_err());
    let h = RETAIN + 1;
    let mut window = Window::new(HISTORY_LIMIT).unwrap();
    feed(
        &mut Window::new(HISTORY_LIMIT).unwrap(),
        h,
        &pool(h, &[], 0),
    )
    .unwrap();
    assert!(feed(&mut window, h, &pool(h, &[(1, EARLY)], BATCH_FEES)).is_err());
    let batch = pool(h, &[(RETAIN, EARLY)], BATCH_FEES);
    assert!(
        window
            .push(
                h,
                subsidy(h) + BATCH_FEES,
                &batch,
                0,
                0,
                SpendAges::default()
            )
            .is_err()
    );
    assert!(
        feed(
            &mut window,
            h,
            &pool(h, &[(RETAIN, BATCH_FEES)], BATCH_FEES)
        )
        .is_err()
    );
}

#[test]
fn reward_release_can_fund_fees_but_cannot_relock_or_exceed_the_credit() -> Result<()> {
    let h = RETAIN + 1;
    let mut ledger = opening(RETAIN, INITIAL)?;
    let mut window = Window::new(HISTORY_LIMIT)?;
    let empty = pool(h, &[], 0);
    feed(&mut window, h, &empty)?;
    ledger.apply_amounts(h, empty.created(), 0, [])?;
    let ages = SpendAges {
        reward: 1,
        ..SpendAges::default()
    };
    let credit = 2 * INITIAL_SUBSIDY;
    let before = ledger.clone();
    for invalid in [0, REWARD_AGE + 1, REWARD_AGE] {
        assert!(
            ledger
                .apply_amounts_with_ages(
                    h + 1,
                    credit,
                    1,
                    [(h, INITIAL_SUBSIDY)],
                    SpendAges {
                        reward: invalid,
                        ..ages
                    }
                )
                .is_err()
        );
    }
    assert!(
        ledger
            .apply_amounts_with_ages(
                h + 1,
                credit,
                INITIAL_SUBSIDY + 1,
                [(h, INITIAL_SUBSIDY)],
                ages
            )
            .is_err()
    );
    assert_eq!(ledger, before);
    let funded = pool(h + 1, &[(h, INITIAL_SUBSIDY)], INITIAL_SUBSIDY);
    ledger.apply_amounts_with_ages(h + 1, credit, funded.fees(), funded.deductions(), ages)?;
    window.push(h + 1, credit, &funded, 0, 0, ages)?;
    assert_eq!(window.live.current, credit);
    let before = ledger.clone();
    assert!(
        ledger
            .apply_amounts(h + 2, credit + INITIAL_SUBSIDY, 0, [(h + 1, credit)])
            .is_err()
    );
    assert_eq!(ledger, before);
    ledger.apply_amounts_with_ages(
        h + 2,
        credit + INITIAL_SUBSIDY,
        0,
        [(h + 1, credit)],
        ages.later(1),
    )?;
    Ok(())
}

#[test]
fn old_reward_reserve_uses_the_unreleased_suffix_at_the_seal() -> Result<()> {
    let mut ledger = opening(RETAIN, INITIAL)?;
    let closing = SpendAges {
        reward: 3,
        ..SpendAges::default()
    };
    ledger.immature.ages = closing;
    let limit = INITIAL - 3 * INITIAL_SUBSIDY;
    for offset in 1..=REWARD_AGE {
        assert_eq!(
            locked_subsidies(RETAIN, RETAIN + offset, 0, closing.later(offset).reward),
            3.min(REWARD_AGE - offset) * INITIAL_SUBSIDY
        );
    }
    let h = RETAIN + 1;
    let too_much = pool(h, &[(RETAIN, limit + 1)], BATCH_FEES);
    let invalid = SpendAges {
        reward: u64::MAX,
        ..closing
    };
    assert!(
        ledger
            .apply_amounts_with_ages(
                h,
                too_much.created(),
                BATCH_FEES,
                too_much.deductions(),
                invalid
            )
            .is_err()
    );
    assert_eq!(
        ledger.apply_amounts_with_ages(
            h,
            too_much.created(),
            BATCH_FEES,
            too_much.deductions(),
            closing.later(1)
        ),
        Err(Error("renewal consumes immature rewards"))
    );
    // A ticket releasing one more reward raises both replay ceilings equally.
    let max = pool(h, &[(RETAIN, limit + INITIAL_SUBSIDY)], BATCH_FEES);
    ledger.apply_amounts_with_ages(h, max.created(), BATCH_FEES, max.deductions(), closing)?;
    assert_eq!(ledger.pool_balance(RETAIN), Some(2 * INITIAL_SUBSIDY));
    let mut window = Window::new(HISTORY_LIMIT)?;
    window.push(h, subsidy(h) + BATCH_FEES, &max, 1, 0, closing)?;
    assert_eq!(window.live.required_opening, INITIAL);
    Ok(())
}

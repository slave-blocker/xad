use super::protocol::{MAX_HEIGHT, PERIOD, Record, State, advance, label, meets_target, sha256d};
use super::{Statement, genesis};
use crate::protocol::{LOOP_START, STANDARD_MONTH, next_height};

// One synthetic strand advances one month per record. These tests run
// the guest's transition directly, with cheap work only in the test state.
fn month(state: &State, seconds: u64) -> Record {
    let mut view = state.last.view.clone();
    view.heights[0] += STANDARD_MONTH;
    let height = view.heights[0];
    view.tips[0] = sha256d(&height.to_le_bytes());
    if height.is_multiple_of(PERIOD) {
        view.anchors[0] = view.tips[0];
    }
    let mut header = state
        .template(&view, state.last.timestamp() + seconds)
        .unwrap();
    for nonce in 0..=u32::MAX {
        header[80..].copy_from_slice(&nonce.to_le_bytes());
        if meets_target(&sha256d(&header), state.next_bits()) {
            return Record { header, view };
        }
    }
    unreachable!()
}

fn initial() -> State {
    let mut state = genesis();
    assert_eq!(state.next_bits(), 20);
    state.count = 1;
    state.last.header[76..80].copy_from_slice(&4u32.to_le_bytes());
    state.work[39] = 16;
    state
}

#[test]
fn retarget_respects_exact_time_and_difficulty_limits() {
    let mut state = initial();
    state.epoch_start = 1_800_000_000;
    for (seconds, bits, expected) in [
        (2_249, 20u32, 21),
        (2_250, 20, 20),
        (9_000, 20, 20),
        (9_001, 20, 19),
        (2_249, 255, 255),
        (9_001, 1, 1),
    ] {
        let end = state.epoch_start + seconds;
        state.last.header[68..76].copy_from_slice(&end.to_le_bytes());
        state.last.header[76..80].copy_from_slice(&bits.to_le_bytes());
        state.count = 15;
        assert_eq!(state.next_bits(), bits);
        state.count = 16;
        assert_eq!(state.next_bits(), expected, "{seconds}s at {bits} bits");
    }
}

#[test]
fn work_and_retarget_survive_cuts_and_rotating_heights() {
    let mut state = initial();
    let mut total = 16u64;
    for m in 1..=180 {
        let seconds = match m {
            1..=15 => 100,
            16..=31 => 700,
            _ => 300,
        };
        let row = month(&state, seconds);
        let bits = if (16..=31).contains(&m) { 5 } else { 4 };
        assert_eq!(row.bits(), bits);
        assert_eq!(row.header[4..36], state.id());
        total += 1 << bits;
        state.append(row).unwrap();
        // Keep only the public journal for the next checkpoint.
        let (_, recovered) = State::read(&state.journal([1; 32])).unwrap();
        assert_eq!(state, recovered);
        state = recovered;
        assert_eq!(state.work[..32], [0; 32]);
        assert_eq!(state.work[32..], total.to_be_bytes());
        assert_eq!(state.last.view.heights[0], m * STANDARD_MONTH);
        if m.is_multiple_of(16) {
            assert_eq!(state.last.view.anchors[0], state.last.view.tips[0]);
        }
    }
    assert_eq!(label(MAX_HEIGHT + 1), LOOP_START + 1);
    for h in [MAX_HEIGHT, MAX_HEIGHT + 4 * PERIOD] {
        assert_eq!(advance(h, next_height(label(h))), Some(h + 1));
    }
}

#[test]
fn rejects_an_easier_target_bad_parent_and_wrong_boundary() {
    let mut state = initial();
    for _ in 1..16 {
        let row = month(&state, 100);
        state.append(row).unwrap();
    }
    let row = month(&state, 100);
    assert_eq!(row.bits(), 5);
    for offset in [4, 36, 76] {
        let mut bad = row.clone();
        bad.header[offset] ^= 1;
        assert!(state.append(bad).is_err());
    }
    let mut bad = row.view.clone();
    bad.anchors[0] = [9; 32];
    assert!(state.template(&bad, row.timestamp()).is_err());
    state.append(row).unwrap();
    let mut next = month(&state, 300);
    assert!(state.template(&next.view, 0).is_err());
    next.view.anchors[0] = [8; 32];
    assert!(state.template(&next.view, next.timestamp()).is_err());
}

#[test]
fn exact_target_and_checked_work() {
    let mut hash = [0; 32];
    hash[29] = 15;
    assert!(meets_target(&hash, 20));
    hash[29] = 16;
    assert!(!meets_target(&hash, 20));
    assert!(!meets_target(&hash, 0));
    assert!(!meets_target(&hash, 256));
    let mut state = initial();
    state.work = [255; 40];
    let row = month(&state, 300);
    let before = state.clone();
    assert!(state.append(row).is_err());
    assert_eq!(state, before);
}

#[test]
fn work_outranks_count() {
    fn candidate(count: u64, work: u8) -> Statement {
        let mut state = initial();
        state.count = count;
        state.work[39] = work;
        Statement {
            state,
            #[cfg(feature = "paid-checkpoints")]
            payee: [0; super::protocol::paid::ADDRESS],
        }
    }
    let short = candidate(2, 64);
    let long = candidate(3, 48);
    assert!(short.preferred_to(&long));
    assert!(!long.preferred_to(&short));
}

#[cfg(feature = "paid-checkpoints")]
#[test]
fn paid_siblings_rank_by_total_coverage_before_id() {
    // Use synthetic statements to make the ID tie-break disagree with
    // coverage and to exercise sums beyond u64. No receipt is imported.
    let mut a = Statement {
        state: initial(),
        #[cfg(feature = "paid-checkpoints")]
        payee: [0; super::protocol::paid::ADDRESS],
    };
    a.state.count = 2;
    let mut b = a.clone();
    b.state.last.header[80] ^= 1;
    if b.id() < a.id() {
        std::mem::swap(&mut a, &mut b);
    }
    a.state.last.view.heights = [u64::MAX - 1000; 8];
    b.state.last.view.heights = a.state.last.view.heights;
    a.state.last.view.heights[0] += 100;
    b.state.last.view.heights[1] += 100;
    assert!(a.preferred_offer_to(&b));
    assert!(!b.preferred_offer_to(&a));
    b.state.last.view.heights[7] += 400;
    assert!(b.preferred_offer_to(&a));
    assert!(!a.preferred_offer_to(&b));
    // Settled history and unrelated parents retain the work/ID rule.
    assert!(a.preferred_to(&b));
    b.state.last.header[4] ^= 1;
    assert_eq!(b.preferred_offer_to(&a), b.preferred_to(&a));
    b.state.last.header[4] ^= 1;
    b.state.work[39] -= 1;
    assert!(a.preferred_offer_to(&b));
}

#[cfg(feature = "paid-checkpoints")]
#[test]
fn paid_cut_drops_pending_offer_without_forgetting_settlement() -> crate::Result<()> {
    use super::fixture;
    use crate::{ledger::Ledger, node::Node, protocol::Strand, ticket::RandomX};
    let mut node = Node::new();
    fixture::replay(&mut node, &mut RandomX::new()?)?;
    let root = node.settled_checkpoint().unwrap().id();
    assert!(node.import_zerosync(fixture::NEXT)?);
    assert_eq!(node.paid_terms()?, (20, 20));
    // Advance a side strand to a synthetic cut. The pending proof names
    // its original genesis tip, which is now outside the retained view.
    let side = Strand::new(1)?;
    *node.history.ledger_mut(side) =
        Ledger::test_parent_at_cut(side, crate::protocol::HISTORY_LIMIT, 0, Default::default())?;
    node.retain_zerosync();
    assert!(node.checkpoint.is_some());
    assert_eq!(node.zerosync().unwrap().id(), root);
    Ok(())
}

#[cfg(feature = "paid-checkpoints")]
#[test]
fn paid_guest_requires_twenty_combined_masters_on_every_successor() {
    let mut prior = initial();
    let payee = [0; super::protocol::paid::ADDRESS];
    let root = genesis();
    assert!(root.paid_template(&root.last.view, 0, &payee).is_ok());
    for count in [1, 2, 17] {
        prior.count = count;
        // A nonzero baseline and a logical rollover on one strand.
        prior.last.view.heights = [100; 8];
        prior.last.view.heights[0] = MAX_HEIGHT;
        for (deltas, eligible) in [
            ([0, 0, 0], false),
            ([1, 0, 0], false),
            ([9, 6, 4], false),
            ([9, 6, 5], true),
            ([20, 0, 0], true),
            ([0, 20, 0], true),
            ([9, 7, 5], true),
        ] {
            let mut view = prior.last.view.clone();
            for (i, delta) in deltas.into_iter().enumerate() {
                if delta > 0 {
                    view.heights[i] += delta;
                    view.tips[i] = [i as u8 + 1; 32];
                }
            }
            assert_eq!(prior.paid_template(&view, 100, &payee).is_ok(), eligible);
        }
    }
}

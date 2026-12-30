use super::*;

pub(super) static PARAMETERS: Schedule = Schedule {
    degree: 14,
    rows: ROWS,
    columns: 1,
    symmetric: true,
    alphabet,
    plan,
    bytes: parameters::SINGLE,
    keys: OnceLock::new(),
};

const ROWS: usize = 12;
const TWENTY_SEVEN: [u64; 7] = [0, 6, 8, 9, 10, 12, 18];
const NINE: [u64; 5] = [0, 2, 3, 4, 6];

fn alphabet(slot: usize) -> &'static Alphabet {
    static A: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&TWENTY_SEVEN, 27));
    static B: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&NINE, 9));
    static BIT: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1], 2));
    match slot {
        0..7 => &A,
        7 => &B,
        8..ROWS => &BIT,
        _ => unreachable!("invalid ternary slot"),
    }
}

fn plan(max: u64) -> Result<Vec<(usize, u64)>> {
    require(max <= CAPACITY, "invalid split bound")?;
    let n = max + 1;
    let mut places = Vec::new();
    let mut covered = 1;
    for slot in 0..7 {
        if covered > n / 27 {
            break;
        }
        places.push((slot, covered));
        covered *= 27;
    }
    if covered <= n / 9 {
        places.push((7, covered));
        covered *= 9;
    }
    for slot in 8..ROWS {
        if covered == n {
            break;
        }
        let step = (n - covered).min(covered);
        places.push((slot, step));
        covered += step;
    }
    require(covered == n, "incomplete radix expansion")?;
    Ok(places)
}

#[test]
fn ternary_factors_cover_exactly_the_public_digits() {
    for (raw, slot) in [(&TWENTY_SEVEN[..], 0), (&NINE[..], 7), (&[0, 1][..], 8)] {
        check_alphabet(raw, alphabet(slot), true);
    }
}

#[test]
fn ternary_interval_endpoints() -> Result<()> {
    let mut bounds = vec![0, CAPACITY - 2, CAPACITY - 1, CAPACITY];
    for digit in 0..=7 {
        for multiple in 1..=27 {
            let end = multiple * 27u64.pow(digit);
            bounds.extend([end.saturating_sub(2), end - 1, end]);
        }
    }
    for max in bounds.into_iter().filter(|&v| v <= CAPACITY) {
        let mut covered = 1;
        let mut used = BTreeSet::new();
        for (slot, weight) in plan(max)? {
            assert!(used.insert(slot));
            assert!((1..=covered).contains(&weight));
            covered += weight * (alphabet(slot).sides.len() as u64 - 1);
        }
        assert_eq!(covered, max + 1);
    }
    let places = plan(CREDIT_MAX_OFFSET)?;
    assert_eq!(places.len(), 9);
    assert_eq!(places[8], (8, 90_324_261_910));
    assert!(plan(CAPACITY + 1).is_err());
    Ok(())
}

#[test]
fn ternary_single_credit_binds_both_endpoints() -> Result<()> {
    let mut rng = rand_core::OsRng;
    let mut layout = packed::Layout::default();
    super::layout(&mut layout, 1, CREDIT_MAX_OFFSET)?;
    for offset in [0, 1, 3u64.pow(23) - 1, CREDIT_MAX_OFFSET] {
        let mask = nonzero(&mut rng);
        let credit = Binding::public(offset) + Binding::hidden([mask; 2]);
        let mut bytes = vec![];
        keys(1)?.prove(&mut bytes, &[(offset, mask)], CREDIT_MAX_OFFSET, &mut rng)?;
        assert_eq!(bytes.len(), 4_512);
        let restored = layout.unpack(&packed::pack(&bytes)?)?;
        assert_eq!(restored, bytes);
        let mut reader = Reader::new(&restored);
        keys(1)?.verify(&mut reader, &[credit], CREDIT_MAX_OFFSET)?;
        assert_eq!(reader.remaining(), 0);
        let changed = credit + Binding::public(1);
        assert!(
            keys(1)?
                .verify(&mut Reader::new(&restored), &[changed], CREDIT_MAX_OFFSET)
                .is_err()
        );
    }
    Ok(())
}

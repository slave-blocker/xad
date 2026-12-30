// Earlier trial for one output. Two-output trials use the node's split schedule.
use super::*;

pub(super) static PARAMETERS: Schedule = Schedule {
    degree: 12,
    rows: ROWS,
    columns: 1,
    symmetric: false,
    alphabet,
    plan,
    bytes: &[0; 29_520],
    keys: OnceLock::new(),
};

const ROWS: usize = 12;
const TWENTY: [u64; 6] = [0, 3, 5, 6, 7, 14];

fn alphabet(slot: usize) -> &'static Alphabet {
    static A: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&TWENTY, 20));
    static B: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1, 2, 4], 6));
    static BIT: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1], 2));
    match slot {
        0..8 => &A,
        8 => &B,
        9..ROWS => &BIT,
        _ => unreachable!("invalid radix slot"),
    }
}

// At every step the lower positions cover exactly 0..covered.
fn plan(max: u64) -> Result<Places> {
    require(max <= CAPACITY, "invalid split bound")?;
    let n = max + 1;
    let mut places = Vec::new();
    let mut covered = 1;
    while covered <= n / 20 {
        require(places.len() < 8, "radix slot exhausted")?;
        places.push((places.len(), covered));
        covered *= 20;
    }
    if covered <= n / 6 {
        places.push((8, covered));
        covered *= 6;
    }
    for slot in 9..ROWS {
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
fn trial_alphabets_have_no_gaps_or_outliers() {
    check_alphabet(&TWENTY, alphabet(0), false);
    check_alphabet(&[0, 1, 2, 4], alphabet(8), false);
    check_alphabet(&[0, 1], alphabet(9), false);
}

#[test]
fn trial_weights_preserve_interval_endpoints() -> Result<()> {
    let mut bounds = vec![0, CAPACITY - 2, CREDIT_MAX_OFFSET, CAPACITY];
    for digit in 0..=8 {
        for multiple in 1..=20 {
            let end = multiple * 20u64.pow(digit);
            bounds.extend([end.saturating_sub(2), end - 1, end]);
        }
    }
    for max in bounds.into_iter().filter(|&v| v <= CAPACITY) {
        let places = plan(max)?;
        let mut covered = 1;
        let mut used = BTreeSet::new();
        for &(slot, weight) in &places {
            assert!(used.insert(slot));
            assert!((1..=covered).contains(&weight));
            covered += weight * (alphabet(slot).sides.len() as u64 - 1);
        }
        assert_eq!(covered, max + 1);
        if max == CREDIT_MAX_OFFSET {
            assert_eq!(places.len(), 10);
        }
    }
    assert!(plan(CAPACITY + 1).is_err());
    Ok(())
}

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
    // Three bits can cover up to 8 times the current interval. Just
    // above that point a shortened nine-way digit and one bit cost
    // less than four bits. Full capacity keeps its original weights.
    if n > 8 * covered {
        let weight = covered.min((n - covered) / 8);
        places.push((7, weight));
        covered += 8 * weight;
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

#[cfg(all(test, xad_local_tests))]
include!("../../../../../../tests/unit/transaction/fail_stop/funding/compact/digits/single.rs");

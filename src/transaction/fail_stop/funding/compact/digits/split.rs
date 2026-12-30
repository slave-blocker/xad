use super::*;

pub(super) static PARAMETERS: Schedule = Schedule {
    degree: 24,
    rows: 4,
    columns: 2,
    symmetric: false,
    alphabet,
    plan,
    bytes: parameters::SPLIT,
    keys: OnceLock::new(),
};

const WIDE: [u64; 12] = [0, 239, 265, 286, 289, 290, 291, 292, 298, 307, 374, 462];
const LAST: [u64; 12] = [0, 240, 265, 286, 289, 290, 291, 292, 298, 307, 374, 462];

fn alphabet(slot: usize) -> &'static Alphabet {
    static A: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&WIDE, 656));
    static B: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&LAST, 655));
    match slot {
        0..3 => &A,
        3 => &B,
        _ => unreachable!("invalid split position"),
    }
}

fn plan(max: u64) -> Result<Places> {
    require(max == CREDIT_MAX_OFFSET, "unexpected split interval")?;
    let n = max + 1;
    let mut places = Vec::new();
    let mut covered = 1;
    for i in 0..2 {
        places.push((i, covered));
        covered *= 656;
    }
    // Trim the third weight so 654 steps reach the exact endpoint.
    let weight = covered - 49;
    places.push((2, weight));
    covered += 655 * weight;
    let last = (n - covered) / 654;
    require((1..=covered).contains(&last), "bad final digit")?;
    places.push((3, last));
    covered += 654 * last;
    require(covered == n, "incomplete radix expansion")?;
    Ok(places)
}

#[test]
fn split_weights_cover_the_full_credit_interval() -> Result<()> {
    assert!(plan(CREDIT_MAX_OFFSET - 1).is_err());
    let mut covered = 1;
    for (slot, weight) in plan(CREDIT_MAX_OFFSET)? {
        assert!((1..=covered).contains(&weight));
        covered += weight * (alphabet(slot).sides.len() as u64 - 1);
    }
    assert_eq!(covered, CAPACITY);
    Ok(())
}

#[test]
fn split_factors_cover_exactly_the_public_digits() {
    check_alphabet(&WIDE, alphabet(0), false);
    check_alphabet(&LAST, alphabet(3), false);
}

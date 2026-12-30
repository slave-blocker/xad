use super::*;

pub(super) static PARAMETERS: Schedule = Schedule {
    degree: 8,
    rows: ROWS,
    columns: 2,
    symmetric: false,
    alphabet,
    plan,
    bytes: {
        const RAW: &[u8; 66_528] = include_bytes!("../radix.bin");
        RAW
    },
    keys: OnceLock::new(),
};

const ROWS: usize = 22;
static SIX: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1, 2, 4], 6));
static FIVE: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1, 2, 3], 5));
static BIT: LazyLock<Alphabet> = LazyLock::new(|| Alphabet::new(&[0, 1], 2));

fn alphabet(slot: usize) -> &'static Alphabet {
    match slot {
        0..14 => &SIX,
        14..16 => &FIVE,
        16..ROWS => &BIT,
        _ => unreachable!("invalid radix slot"),
    }
}

// Consecutive radix-six positions, then either a radix-five position or
// binary positions with the last weight trimmed to the exact interval.
fn plan(max: u64) -> Result<Vec<(usize, u64)>> {
    require(max <= CAPACITY, "invalid split bound")?;
    let n = max + 1;
    let mut p = 1;
    let mut places = Vec::new();
    while p <= n / 6 {
        require(places.len() < 14, "radix slot exhausted")?;
        places.push((places.len(), p));
        p *= 6;
    }
    let r = n - p;
    if r > p && r <= 4 * p && r.is_multiple_of(4) {
        places.push((14, r / 4));
    } else {
        for slot in 16..ROWS {
            if p == n {
                break;
            }
            let step = (n - p).min(p);
            places.push((slot, step));
            p += step;
        }
        require(p == n, "incomplete radix expansion")?;
    }
    Ok(places)
}

//! A public arrangement of 16 months by 16 old candidates per month.
//! Each slot belongs to 16 different rings. Two different rings have
//! at most one candidate in common. No miner-selected directory order.
use super::*;

pub(super) const SPLITS: usize = 10;
const WIDTH: usize = 16;
const SLOTS: usize = WIDTH * WIDTH;
const MAX_USES: usize = 8;

// Four-bit field labels. Multiplication modulo X^4 + X + 1 gives
// a different permutation of the columns for each nonzero slope.
fn product(mut a: usize, mut b: usize) -> usize {
    let mut result = 0;
    for _ in 0..4 {
        if b & 1 == 1 {
            result ^= a;
        }
        a <<= 1;
        if a & 16 != 0 {
            a ^= 0b10011;
        }
        b >>= 1;
    }
    result
}

fn column(line: usize, month: usize) -> usize {
    product(line / WIDTH, month) ^ (line % WIDTH)
}

pub(super) fn funding_rings(ctx: &Context) -> Result<Vec<References>> {
    let ids = ctx.known.keys().copied().collect::<Vec<_>>();
    require(ids.len() == 2 * SPLITS * WIDTH, "wrong overlap history")?;
    let mut rings = vec![];
    for line in 0..SLOTS {
        let ring =
            std::array::from_fn(|m| ids[m * 2 * SPLITS + credential::SLOTS + column(line, m)]);
        periods::previous_only(ctx.state.view.at, &[ring])?;
        rings.push(ring);
    }
    Ok(rings)
}

pub(super) fn choose(group: &Directory, source: OutputId) -> Result<References> {
    let choices = group
        .funding
        .iter()
        .filter(|r| r.contains(&source))
        .collect::<Vec<_>>();
    require(choices.len() == WIDTH, "expected sixteen possible rings")?;
    let i = (OsRng.next_u32() & 15) as usize;
    Ok(*choices[i])
}

pub(super) fn check_counts(uses: &[usize]) -> Result<()> {
    require(
        uses.len() == SLOTS
            && uses.iter().all(|n| *n <= MAX_USES)
            && uses.iter().sum::<usize>() == 64,
        "excessive repetition or wrong size",
    )
}

pub(super) fn report(group: &Directory, posts: &[Vec<u8>], ctx: &Context) -> Result<()> {
    let mut selected = vec![];
    let mut uses = vec![0; SLOTS];
    let mut union = BTreeSet::new();
    for post in posts {
        let wire = challenge(ctx).screen(None, post)?;
        let payment = wire
            .payment
            .get(SHARE + credential::BYTES..)
            .ok_or(Error("short post"))?;
        let decoded = Record::read(ctx, &[payment, wire.proof].concat())?;
        let ids = wire::decode_member(&decoded.signed)?.body.inputs[0].ids;
        let line = group
            .funding
            .iter()
            .position(|ring| ring == &ids)
            .ok_or(Error("unknown line"))?;
        uses[line] += 1;
        union.extend(ids);
        selected.push(ids);
    }
    check_counts(&uses)?;
    let mut pairs = [0usize; 17];
    for (i, ring) in selected.iter().enumerate() {
        for other in &selected[..i] {
            let common = ring.iter().filter(|id| other.contains(id)).count();
            pairs[common] += 1;
        }
    }
    assert_eq!(pairs[0] + pairs[1] + pairs[16], 2016);
    println!(
        "OVERLAP,{},{},{},{},{}",
        union.len(),
        uses.iter().max().unwrap(),
        pairs[0],
        pairs[1],
        pairs[16]
    );
    Ok(())
}

#[test]
fn public_layout_has_exact_intersections() {
    let mut pairs = [0; 17];
    for row in 0..SLOTS {
        for other in 0..row {
            let hits = (0..WIDTH)
                .filter(|m| column(row, *m) == column(other, *m))
                .count();
            pairs[hits] += 1;
        }
    }
    assert_eq!((pairs[0], pairs[1]), (1920, 30720));
    for month in 0..WIDTH {
        for at in 0..WIDTH {
            let hits = (0..SLOTS).filter(|r| column(*r, month) == at).count();
            assert_eq!(hits, 16);
        }
    }
    let mut counts = vec![0; SLOTS];
    counts[..8].fill(8);
    assert!(check_counts(&counts).is_ok());
    counts[0] += 1;
    counts[1] -= 1;
    assert!(check_counts(&counts).is_err());
}

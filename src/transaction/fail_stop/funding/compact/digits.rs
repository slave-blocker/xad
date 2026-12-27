//! Experimental full-interval proof using two equal-degree factors
//! per digit. The first coefficient of one factor selects a sum of
//! half the roots. The complete product is checked coefficient
//! by coefficient. No evaluation challenge is used. Privacy of these
//! correlated powers has not been established.
use super::*;
use crate::transaction::fail_stop::setup::Element;
use subtle::{ConditionallySelectable, ConstantTimeEq};

const DEG: usize = 8;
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
    if r > p && r <= 4 * p && r % 4 == 0 {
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

// Some exact ceilings need three binary rows after the last radix-six
// place. Widen only the digit proof if a full place saves a row. The
// independently checked total still bounds either credit by net minus one.
pub(super) fn cover(max: u64) -> Result<u64> {
    let mut power = 1u64;
    while power <= max {
        power *= 6;
    }
    let wider = (power - 1).min(CAPACITY - 1);
    let cost =
        |limit| -> Result<usize> { Ok(plan(limit)?.iter().map(|&(i, _)| alphabet(i).n).sum()) };
    Ok(if cost(wider)? < cost(max)? {
        wider
    } else {
        max
    })
}

fn choose(n: usize, k: usize) -> Fr {
    let mut x = 1;
    for i in 1..=k {
        x = x * (n + 1 - i) / i;
    }
    Fr::from(x as u64)
}

fn elementary(roots: &[Fr]) -> Vec<Fr> {
    let mut values = vec![Fr::one()];
    for &w in roots {
        values.push(Fr::zero());
        for i in (1..values.len()).rev() {
            let v = values[i - 1];
            values[i] += w * v;
        }
    }
    values
}

fn center(raw: &[u64]) -> Vec<Fr> {
    let mid = Fr::from(raw.iter().sum::<u64>()) * Fr::from(raw.len() as u64).invert().unwrap();
    raw.iter().map(|&x| Fr::from(x) - mid).collect()
}

// The whole digit table is public. Scan it for both factors so the
// selected subset is absent from the indices of memory accesses.
struct Alphabet {
    n: usize,
    full: Vec<Fr>,
    sides: Vec<(Vec<Fr>, Vec<Fr>)>,
}

impl Alphabet {
    fn new(raw: &[u64], radix: usize) -> Self {
        let n = raw.len();
        let k = n / 2;
        let lo = raw[..k].iter().sum::<u64>();
        let roots = center(raw);
        let full = elementary(&roots);
        let mut table = vec![None; radix];
        for set in 0..1usize << n {
            if set.count_ones() as usize != k {
                continue;
            }
            let mut sum = 0;
            let (mut a, mut b) = (vec![], vec![]);
            for i in 0..n {
                if set >> i & 1 != 0 {
                    sum += raw[i];
                    a.push(roots[i]);
                } else {
                    b.push(roots[i]);
                }
            }
            let at = (sum - lo) as usize;
            assert!(at < radix);
            let (f, g) = (elementary(&a), elementary(&b));
            assert_eq!(f[1] + g[1], Fr::zero());
            assert_eq!(
                f[1] + f[1],
                Fr::from(2 * at as u64) - Fr::from((radix - 1) as u64)
            );
            table[at] = Some((f, g));
        }
        Self {
            n,
            full,
            sides: table.into_iter().map(Option::unwrap).collect(),
        }
    }

    fn factors(&self, v: u8) -> (Vec<Fr>, Vec<Fr>) {
        let mut f = vec![Fr::zero(); self.n / 2 + 1];
        let mut g = f.clone();
        for (i, (a, b)) in self.sides.iter().enumerate() {
            let yes = (i as u8).ct_eq(&v);
            for j in 0..a.len() {
                f[j].conditional_assign(&a[j], yes);
                g[j].conditional_assign(&b[j], yes);
            }
        }
        (f, g)
    }
}
fn powers(t: Fr) -> [Fr; DEG + 1] {
    let mut v = [Fr::one(); DEG + 1];
    for i in 1..=DEG {
        v[i] = v[i - 1] * t;
    }
    v
}

fn basis() -> [G1; 2] {
    Binding::hidden([Fr::one(); 2]).0
}

struct KeyRow {
    left: Vec<G1>,
    right: Vec<G2>,
    coeff: Vec<Vec<(usize, G2)>>,
    u: G2,
    v: G1,
    d: G2,
    z: G1,
    projection: G1,
}

fn targets(abc: &Alphabet, d: usize) -> impl Iterator<Item = (usize, usize, Fr)> + '_ {
    (0..=d).filter_map(move |i| {
        let c = abc.full[i] * choose(abc.n - i, d - i);
        (c != Fr::zero()).then_some((2 * d - i, d - i, c))
    })
}

impl KeyRow {
    #[cfg(test)]
    fn generate(out: &mut Vec<u8>, abc: &Alphabet, h: &[Fr], w: Fr, rng: &mut impl CryptoRngCore) {
        let (g, q) = (G1::generator(), G2::generator());
        let k = abc.n / 2;
        let (l, m, a, u, d) = (
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
        );
        let v = (l * u - Fr::one()) * m.invert().unwrap();
        let t = powers(a);
        for &p in &t[..=k] {
            (g * (l * p)).encode(out);
            (q * (m * p)).encode(out);
        }
        for degree in 1..=abc.n {
            for (p, j, c) in targets(abc, degree) {
                (q * (l * m * t[j] * c * h[p].invert().unwrap())).encode(out);
            }
        }
        let [b0, b1] = basis();
        let inv = w.invert().unwrap();
        (q * u).encode(out);
        (g * v).encode(out);
        (q * d).encode(out);
        (b0 * (d * inv)).encode(out);
        let offset = Fr::from(k as u64) * a * (l * u + m * v);
        (b1 * (d * inv) + g * (offset * inv)).encode(out);
    }

    fn import(input: &mut Reader<'_>, abc: &Alphabet, h: &[G1], w: G2) -> Result<Self> {
        let (g, q) = (G1::generator(), G2::generator());
        let k = abc.n / 2;
        let (mut left, mut right) = (vec![], vec![]);
        for _ in 0..=k {
            left.push(G1::decode(input)?);
            right.push(G2::decode(input)?);
        }
        require(
            left[0] != G1::identity() && right[0] != G2::identity() && left[1] != G1::identity(),
            "empty factor basis",
        )?;
        for i in 1..=k {
            check(&[(left[i], right[0]), (-left[i - 1], right[1])])?;
            if i >= 2 {
                check(&[(left[0], right[i]), (-left[1], right[i - 1])])?;
            }
        }
        let mut coeff = vec![];
        for degree in 1..=abc.n {
            let mut cells = vec![];
            for (p, j, c) in targets(abc, degree) {
                let b = G2::decode(input)?;
                let a = j.min(k);
                check(&[(h[p], b), (-left[a] * c, right[j - a])])?;
                cells.push((p, b));
            }
            coeff.push(cells);
        }
        let (u, v, d) = (G2::decode(input)?, G1::decode(input)?, G2::decode(input)?);
        let (z, projection) = (G1::decode(input)?, G1::decode(input)?);
        let [b0, b1] = basis();
        let k = Fr::from(k as u64);
        check(&[(left[0], u), (-v, right[0]), (-g, q)])?;
        require(d != G2::identity(), "empty projection mask")?;
        check(&[(z, w), (-b0, d)])?;
        check(&[
            (projection, w),
            (-b1, d),
            (-left[1] * k, u),
            (-v * k, right[1]),
        ])?;
        Ok(Self {
            left,
            right,
            coeff,
            u,
            v,
            d,
            z,
            projection,
        })
    }

    fn encode_factor<P: Element>(out: &mut Vec<u8>, bases: &[P], f: &[Fr], t: &[Fr]) {
        let k = f.len() - 1;
        for j in 1..=k {
            let value = (0..=j)
                .map(|i| bases[j - i] * (f[i] * choose(k - i, j - i) * t[2 * j - i]))
                .sum::<P>();
            value.encode(out);
        }
    }

    fn prove(&self, out: &mut Vec<u8>, abc: &Alphabet, val: u8, t: &[Fr]) {
        let (f, g) = abc.factors(val);
        Self::encode_factor(out, &self.left, &f, t);
        Self::encode_factor(out, &self.right, &g, t);
    }

    fn verify(&self, b: &mut Reader<'_>, powers: &[G1]) -> Result<(G1, G2)> {
        let k = self.left.len() - 1;
        let mut a = vec![self.left[0]];
        let mut c = vec![self.right[0]];
        for _ in 0..k {
            a.push(G1::decode(b)?);
        }
        for _ in 0..k {
            c.push(G2::decode(b)?);
        }
        for j in 1..=2 * k {
            let mut eq = (j.saturating_sub(k)..=k.min(j))
                .map(|i| (a[i], c[j - i]))
                .collect::<Vec<_>>();
            eq.extend(self.coeff[j - 1].iter().map(|&(p, v)| (-powers[p], v)));
            check(&eq)?;
        }
        Ok((a[1], c[1]))
    }
}

fn includes(i: usize) -> bool {
    !matches!(i, 1 | 7)
}
fn relation(i: usize) -> (usize, usize, bool) {
    match i {
        2 => (4, 2, true),
        8 => (8, 6, true),
        _ => (i, i - 1, false),
    }
}
fn check_powers(h: &[G1], ratio: &[G2], multiplier: G2, square: G2) -> Result<()> {
    // With no P1, the equations for P2 alone also allow zero.
    // Cancellation in the two-step relation requires this check.
    require(h[2] != G1::identity(), "empty second power")?;
    for i in 1..=DEG {
        if includes(i) {
            let (left, right, jump) = relation(i);
            let r = if jump { square } else { multiplier };
            check(&[(h[left], ratio[i]), (-h[right], r)])?;
        }
    }
    Ok(())
}

pub(super) struct Keys {
    h: Vec<G1>,
    ratio: Vec<G2>,
    w: G2,
    w2: G2,
    columns: Vec<Vec<KeyRow>>,
}

impl Keys {
    #[cfg(test)]
    fn setup(rng: &mut impl CryptoRngCore) -> Vec<u8> {
        let (g, q) = (G1::generator(), G2::generator());
        let mut h = vec![Fr::one()];
        let mut out = vec![];
        for _ in 1..=DEG {
            h.push(nonzero(rng));
        }
        let w = nonzero(rng);
        for i in 1..=DEG {
            if includes(i) {
                let (left, right, jump) = relation(i);
                let scale = if jump { w } else { Fr::one() };
                (g * h[i]).encode(&mut out);
                (q * (h[right] * scale * h[left].invert().unwrap())).encode(&mut out);
            }
        }
        (q * w).encode(&mut out);
        (q * (w * h[2].invert().unwrap())).encode(&mut out);
        for _ in 0..2 {
            for i in 0..ROWS {
                KeyRow::generate(&mut out, alphabet(i), &h, w, rng);
            }
        }
        out
    }

    pub(super) fn read_setup(raw: &[u8]) -> Result<Self> {
        let mut b = Reader::new(raw);
        let (g, q) = (G1::generator(), G2::generator());
        let mut h = vec![g];
        let mut ratio = vec![q];
        for i in 1..=DEG {
            if includes(i) {
                h.push(G1::decode(&mut b)?);
                ratio.push(G2::decode(&mut b)?);
            } else {
                h.push(G1::identity());
                ratio.push(G2::identity());
            }
        }
        let w = G2::decode(&mut b)?;
        let w2 = G2::decode(&mut b)?;
        require(w != G2::identity(), "empty factor pad scale")?;
        check_powers(&h, &ratio, q, w)?;
        check(&[(h[2], w2), (-g, w)])?;
        let mut columns = vec![];
        let mut seen = BTreeSet::new();
        for _ in 0..2 {
            let mut rows = vec![];
            for i in 0..ROWS {
                let row = KeyRow::import(&mut b, alphabet(i), &h, w)?;
                require(
                    row.coeff.iter().flatten().all(|&(p, _)| includes(p)),
                    "digit uses a missing power",
                )?;
                require(seen.insert(row.left[0].bytes()), "repeated factor basis")?;
                rows.push(row);
            }
            columns.push(rows);
        }
        require(b.remaining() == 0, "extra digit setup bytes")?;
        Ok(Self {
            h,
            ratio,
            w,
            w2,
            columns,
        })
    }

    // Return the public nonzero multiplier for the swap balance equations.
    pub(super) fn prove(
        &self,
        out: &mut Vec<u8>,
        amounts: &[(u64, Fr)],
        max: u64,
        rng: &mut impl CryptoRngCore,
    ) -> Result<G2> {
        require((1..=2).contains(&amounts.len()), "invalid split amounts")?;
        let places = plan(max)?;
        let t = Zeroizing::new(powers(nonzero(rng)));
        let multiplier = G2::generator() * t[1];
        multiplier.encode(out);
        (self.w * t[2]).encode(out);
        for i in 1..=DEG {
            if includes(i) {
                (self.h[i] * t[i]).encode(out);
            }
        }
        for (&(value, mask), rows) in amounts.iter().zip(&self.columns) {
            require(value <= max, "split credit outside bounds")?;
            let mut digits = Zeroizing::new(vec![0u8; places.len()]);
            let mut rest = value;
            for (i, &(slot, weight)) in places.iter().enumerate().rev() {
                let v = (rest / weight).min(alphabet(slot).sides.len() as u64 - 1);
                digits[i] = v as u8;
                rest -= v * weight;
            }
            require(rest == 0, "bad digit expansion")?;
            let mut d = G2::identity();
            for (&digit, &(slot, weight)) in digits.iter().zip(&places) {
                rows[slot].prove(out, alphabet(slot), digit, &t[..]);
                d += rows[slot].d * Fr::from(weight);
            }
            // Normalized masks have no transverse component.
            (G2::generator() * (t[1] * mask) + d * t[2]).encode(out);
        }
        Ok(multiplier)
    }

    pub(super) fn verify(&self, b: &mut Reader<'_>, credits: &[Binding], max: u64) -> Result<G2> {
        require((1..=2).contains(&credits.len()), "invalid split credits")?;
        let places = plan(max)?;
        let g = G1::generator();
        let t = G2::decode(b)?;
        let e = G2::decode(b)?;
        require(t != G2::identity(), "zero digit multiplier")?;
        let mut powers = vec![g];
        for i in 1..=DEG {
            powers.push(if includes(i) {
                G1::decode(b)?
            } else {
                G1::identity()
            });
        }
        check_powers(&powers, &self.ratio, t, e)?;
        check(&[(powers[2], self.w2), (-g, e)])?;
        let [b0, b1] = basis();
        require(b0 != G1::identity(), "zero amount direction")?;

        for (original, rows) in credits.iter().zip(&self.columns) {
            let mut eq = vec![];
            let (mut z, mut p) = (G1::identity(), G1::identity());
            for &(slot, weight) in &places {
                let row = &rows[slot];
                let (x, y) = row.verify(b, &powers)?;
                let a = Fr::from(weight);
                eq.extend([(x * a, row.u), (row.v * a, y)]);
                z += row.z * a;
                p += row.projection * a;
            }
            let link = G2::decode(b)?;
            let [c0, c1] = original.0;
            check(&[(c0, t), (-b0, link), (z, e)])?;
            let mid = Fr::from(max) * Fr::from(2u64).invert().unwrap();
            eq.extend([(g * mid - c1, t), (b1, link), (-p, e)]);
            check(&eq)?;
        }
        Ok(t)
    }
}

#[test]
#[ignore = "generate a local candidate parameter file for review"]
fn generate_radix_parameters() -> Result<()> {
    let raw = Keys::setup(&mut rand_core::OsRng);
    assert_eq!(raw.len(), 66528);
    Keys::read_setup(&raw)?;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/radix-candidate.bin");
    std::fs::write(file, raw).map_err(|_| Error("cannot write candidate setup"))
}

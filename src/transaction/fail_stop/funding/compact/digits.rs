//! Experimental full-interval proof using two complementary factors per
//! digit. Check every coefficient of their product. The output count and
//! build determine the public parameters. No amount or ring selects them.
use super::*;
use crate::transaction::fail_stop::setup::Element;
use std::sync::OnceLock;
use subtle::{ConditionallySelectable, ConstantTimeEq};

#[cfg(not(feature = "experimental-v15"))]
mod classic;
#[cfg(feature = "experimental-v15")]
mod single;
#[cfg(feature = "experimental-v15")]
mod split;

type Places = Vec<(usize, u64)>;

struct Schedule {
    degree: usize,
    rows: usize,
    columns: usize,
    symmetric: bool,
    alphabet: fn(usize) -> &'static Alphabet,
    plan: fn(u64) -> Result<Places>,
    bytes: &'static [u8],
    keys: OnceLock<Keys>,
}

fn schedule(columns: usize) -> Result<&'static Schedule> {
    match columns {
        #[cfg(not(feature = "experimental-v15"))]
        1 | 2 => Ok(&classic::PARAMETERS),
        #[cfg(feature = "experimental-v15")]
        1 => Ok(&single::PARAMETERS),
        #[cfg(feature = "experimental-v15")]
        2 => Ok(&split::PARAMETERS),
        _ => Err(Error("invalid credit count")),
    }
}

pub(super) fn keys(columns: usize) -> Result<&'static Keys> {
    let spec = schedule(columns)?;
    Ok(spec.keys.get_or_init(|| {
        Keys::read_setup(spec, spec.bytes).expect("checked credit proof parameters")
    }))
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
        let k = n.div_ceil(2);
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

    fn factors(&self, v: u16) -> (Vec<Fr>, Vec<Fr>) {
        let mut f = vec![Fr::zero(); self.n.div_ceil(2) + 1];
        let mut g = vec![Fr::zero(); self.n / 2 + 1];
        for (i, (a, b)) in self.sides.iter().enumerate() {
            let yes = (i as u16).ct_eq(&v);
            for j in 0..a.len() {
                f[j].conditional_assign(&a[j], yes);
            }
            for j in 0..b.len() {
                g[j].conditional_assign(&b[j], yes);
            }
        }
        (f, g)
    }
}

fn powers(t: Fr, degree: usize) -> Vec<Fr> {
    let mut v = vec![Fr::one(); degree + 1];
    for i in 1..=degree {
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
        let (k, r) = (abc.n.div_ceil(2), abc.n / 2);
        let (l, m, a, u, d) = (
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
            nonzero(rng),
        );
        let v = (l * u - Fr::one()) * m.invert().unwrap();
        let t = Zeroizing::new(powers(a, abc.n));
        for (i, &p) in t[..=k].iter().enumerate() {
            (g * (l * p)).encode(out);
            if i <= r {
                (q * (m * p)).encode(out);
            }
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
        let offset = a * (Fr::from(k as u64) * l * u + Fr::from(r as u64) * m * v);
        (b1 * (d * inv) + g * (offset * inv)).encode(out);
    }

    fn import(input: &mut Reader<'_>, abc: &Alphabet, h: &[G1], w: G2) -> Result<Self> {
        let (g, q) = (G1::generator(), G2::generator());
        let (k, r) = (abc.n.div_ceil(2), abc.n / 2);
        let (mut left, mut right) = (vec![], vec![]);
        for i in 0..=k {
            left.push(G1::decode(input)?);
            if i <= r {
                right.push(G2::decode(input)?);
            }
        }
        require(
            left[0] != G1::identity() && right[0] != G2::identity() && left[1] != G1::identity(),
            "empty factor basis",
        )?;
        for i in 1..=k {
            check(&[(left[i], right[0]), (-left[i - 1], right[1])])?;
            if (2..=r).contains(&i) {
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
            (-v * Fr::from(r as u64), right[1]),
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

    fn prove(&self, out: &mut Vec<u8>, abc: &Alphabet, val: u16, t: &[Fr]) {
        let (f, g) = abc.factors(val);
        Self::encode_factor(out, &self.left, &f, t);
        Self::encode_factor(out, &self.right, &g, t);
    }

    fn verify(&self, b: &mut Reader<'_>, powers: &[G1]) -> Result<(G1, G2)> {
        let (k, r) = (self.left.len() - 1, self.right.len() - 1);
        let mut a = vec![self.left[0]];
        let mut c = vec![self.right[0]];
        for _ in 0..k {
            a.push(G1::decode(b)?);
        }
        for _ in 0..r {
            c.push(G2::decode(b)?);
        }
        for j in 1..=k + r {
            let mut eq = (j.saturating_sub(r)..=k.min(j))
                .map(|i| (a[i], c[j - i]))
                .collect::<Vec<_>>();
            eq.extend(self.coeff[j - 1].iter().map(|&(p, v)| (-powers[p], v)));
            check(&eq)?;
        }
        Ok((a[1], c[1]))
    }
}

impl Schedule {
    // The projected digits must cover exactly [0, max]. Check this in
    // integers for every schedule, including cut-dependent remainders.
    fn places(&self, max: u64) -> Result<Places> {
        let places = (self.plan)(max)?;
        let mut covered = 1u128;
        for &(slot, weight) in &places {
            let weight = u128::from(weight);
            require(
                slot < self.rows && (1..=covered).contains(&weight),
                "invalid digit weight",
            )?;
            let radix = (self.alphabet)(slot).sides.len() as u128;
            covered += (radix - 1) * weight;
        }
        require(covered == u128::from(max) + 1, "wrong credit interval")?;
        Ok(places)
    }

    fn includes(&self, i: usize) -> bool {
        if self.symmetric {
            // Odd elementary coefficients vanish. Keep power 3 so
            // power 4 is still checked through two independent paths.
            i == 3 || i.is_multiple_of(2)
        } else {
            i != 1 && i != self.degree - 1
        }
    }

    fn relation(&self, i: usize) -> (usize, usize, bool) {
        if i == 2 {
            (4, 2, true)
        } else if i == self.degree || (self.symmetric && i >= 6) {
            (i, i - 2, true)
        } else {
            (i, i - 1, false)
        }
    }

    fn check_powers(&self, h: &[G1], ratio: &[G2], multiplier: G2, square: G2) -> Result<()> {
        // Cancellation in the two-step relation requires a nonzero P2.
        require(h[2] != G1::identity(), "empty second power")?;
        for (i, &point) in ratio.iter().enumerate().skip(1) {
            if self.includes(i) {
                let (left, right, jump) = self.relation(i);
                let r = if jump { square } else { multiplier };
                check(&[(h[left], point), (-h[right], r)])?;
            }
        }
        Ok(())
    }
}

// Use the exact same public digit plan for framing, proving and verifying.
pub(super) fn layout(out: &mut packed::Layout, columns: usize, max: u64) -> Result<()> {
    let spec = schedule(columns)?;
    let places = spec.places(max)?;
    out.g2(2);
    out.g1((1..=spec.degree).filter(|&i| spec.includes(i)).count());
    for _ in 0..columns {
        for &(slot, _) in &places {
            let n = (spec.alphabet)(slot).n;
            out.g1(n.div_ceil(2));
            out.g2(n / 2);
        }
        out.g2(1);
    }
    Ok(())
}

pub(super) struct Keys {
    spec: &'static Schedule,
    h: Vec<G1>,
    ratio: Vec<G2>,
    w: G2,
    w2: G2,
    columns: Vec<Vec<KeyRow>>,
}

impl Keys {
    #[cfg(test)]
    fn setup(spec: &Schedule, rng: &mut impl CryptoRngCore) -> Vec<u8> {
        let (g, q) = (G1::generator(), G2::generator());
        let mut h = Zeroizing::new(vec![Fr::one()]);
        let mut out = vec![];
        for _ in 1..=spec.degree {
            h.push(nonzero(rng));
        }
        let w = nonzero(rng);
        for i in 1..=spec.degree {
            if spec.includes(i) {
                let (left, right, jump) = spec.relation(i);
                let scale = if jump { w } else { Fr::one() };
                (g * h[i]).encode(&mut out);
                (q * (h[right] * scale * h[left].invert().unwrap())).encode(&mut out);
            }
        }
        (q * w).encode(&mut out);
        (q * (w * h[2].invert().unwrap())).encode(&mut out);
        for _ in 0..spec.columns {
            for i in 0..spec.rows {
                KeyRow::generate(&mut out, (spec.alphabet)(i), &h, w, rng);
            }
        }
        out
    }

    fn read_setup(spec: &'static Schedule, raw: &[u8]) -> Result<Self> {
        require(raw.len() == spec.bytes.len(), "wrong digit setup length")?;
        let mut b = Reader::new(raw);
        let (g, q) = (G1::generator(), G2::generator());
        let mut h = vec![g];
        let mut ratio = vec![q];
        for i in 1..=spec.degree {
            if spec.includes(i) {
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
        spec.check_powers(&h, &ratio, q, w)?;
        check(&[(h[2], w2), (-g, w)])?;
        let mut columns = vec![];
        let mut seen = BTreeSet::new();
        for _ in 0..spec.columns {
            let mut rows = vec![];
            for i in 0..spec.rows {
                let row = KeyRow::import(&mut b, (spec.alphabet)(i), &h, w)?;
                require(
                    row.coeff.iter().flatten().all(|&(p, _)| spec.includes(p)),
                    "digit uses a missing power",
                )?;
                require(seen.insert(row.left[0].bytes()), "repeated factor basis")?;
                rows.push(row);
            }
            columns.push(rows);
        }
        require(b.remaining() == 0, "extra digit setup bytes")?;
        Ok(Self {
            spec,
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
        require(
            std::ptr::eq(schedule(amounts.len())?, self.spec),
            "invalid split amounts",
        )?;
        let spec = self.spec;
        let places = spec.places(max)?;
        let t = Zeroizing::new(powers(nonzero(rng), spec.degree));
        let multiplier = G2::generator() * t[1];
        multiplier.encode(out);
        (self.w * t[2]).encode(out);
        for i in 1..=spec.degree {
            if spec.includes(i) {
                (self.h[i] * t[i]).encode(out);
            }
        }
        for (&(value, mask), rows) in amounts.iter().zip(&self.columns) {
            require(value <= max, "split credit outside bounds")?;
            let mut digits = Zeroizing::new(vec![0u16; places.len()]);
            let mut rest = value;
            for (i, &(slot, weight)) in places.iter().enumerate().rev() {
                let v = (rest / weight).min((spec.alphabet)(slot).sides.len() as u64 - 1);
                digits[i] = v as u16;
                rest -= v * weight;
            }
            require(rest == 0, "bad digit expansion")?;
            let mut d = G2::identity();
            for (&digit, &(slot, weight)) in digits.iter().zip(&places) {
                rows[slot].prove(out, (spec.alphabet)(slot), digit, &t[..]);
                d += rows[slot].d * Fr::from(weight);
            }
            // Normalized masks have no transverse component.
            (G2::generator() * (t[1] * mask) + d * t[2]).encode(out);
        }
        Ok(multiplier)
    }

    pub(super) fn verify(&self, b: &mut Reader<'_>, credits: &[Binding], max: u64) -> Result<G2> {
        require(
            std::ptr::eq(schedule(credits.len())?, self.spec),
            "invalid split credits",
        )?;
        let spec = self.spec;
        let places = spec.places(max)?;
        let g = G1::generator();
        let t = G2::decode(b)?;
        let e = G2::decode(b)?;
        require(t != G2::identity(), "zero digit multiplier")?;
        let mut powers = vec![g];
        for i in 1..=spec.degree {
            powers.push(if spec.includes(i) {
                G1::decode(b)?
            } else {
                G1::identity()
            });
        }
        spec.check_powers(&powers, &self.ratio, t, e)?;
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

#[cfg(test)]
fn check_alphabet(raw: &[u64], table: &Alphabet, symmetric: bool) {
    let k = raw.len().div_ceil(2);
    let minimum = raw[..k].iter().sum::<u64>();
    let mut sums = BTreeSet::new();
    for set in 0..1u32 << raw.len() {
        if set.count_ones() as usize == k {
            let sum: u64 = raw
                .iter()
                .enumerate()
                .filter(|(i, _)| set >> i & 1 != 0)
                .map(|(_, v)| v)
                .sum();
            sums.insert(sum - minimum);
        }
    }
    assert!(sums.into_iter().eq(0..table.sides.len() as u64));
    for value in 0..table.sides.len() {
        let (f, g) = table.factors(value as u16);
        assert_eq!((f.len(), g.len()), (k + 1, raw.len() - k + 1));
        let mut product = vec![Fr::zero(); raw.len() + 1];
        for (i, a) in f.iter().enumerate() {
            for (j, b) in g.iter().enumerate() {
                product[i + j] += a * b;
            }
        }
        assert_eq!(product, table.full);
        if symmetric {
            assert!(product.iter().skip(1).step_by(2).all(|x| *x == Fr::zero()));
        }
    }
}

#[test]
fn digit_tables_require_the_exact_format_and_consistent_points() -> Result<()> {
    for columns in 1..=2 {
        let spec = schedule(columns)?;
        // v14 uses the same public table for both shapes.
        if columns == 2 && std::ptr::eq(spec, schedule(1)?) {
            continue;
        }
        let raw = spec.bytes;
        assert!(Keys::read_setup(spec, &raw[..raw.len() - 1]).is_err());
        let mut wrong = raw.to_vec();
        wrong.push(0);
        assert!(Keys::read_setup(spec, &wrong).is_err());
        // Validly encoded points, with the wrong relation to the other entries.
        for start in [0, raw.len() - 48] {
            let mut changed = raw.to_vec();
            let point = G1::from_bytes(&raw[start..start + 48])?;
            changed[start..start + 48].copy_from_slice(&(point + G1::generator()).bytes());
            assert!(Keys::read_setup(spec, &changed).is_err());
        }
    }
    assert!(schedule(0).is_err());
    assert!(schedule(3).is_err());
    Ok(())
}

#[cfg(test)]
fn write_candidate(name: &str, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(name);
    std::fs::File::create_new(file)
        .and_then(|mut file| file.write_all(data))
        .map_err(|_| Error("cannot create new candidate parameters"))
}

#[test]
#[ignore = "generate local candidate public parameters for review"]
fn generate_radix_parameters() -> Result<()> {
    #[cfg(not(feature = "experimental-v15"))]
    let candidates = [(1, "radix-candidate.bin")];
    #[cfg(feature = "experimental-v15")]
    let candidates = [(1, "single-candidate.bin"), (2, "split-candidate.bin")];
    for (columns, file) in candidates {
        let spec = schedule(columns)?;
        let raw = Keys::setup(spec, &mut rand_core::OsRng);
        assert_eq!(raw.len(), spec.bytes.len());
        Keys::read_setup(spec, &raw)?;
        write_candidate(file, &raw)?;
    }
    Ok(())
}

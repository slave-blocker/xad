//! Two independent selections share one projection basis. The key
//! and serial must hold in each ring. Only the sum of the two targets
//! is checked against the sum of selected amounts. A zero first target
//! therefore does not imply a zero first input.
use super::*;

type Matrix = [Equations<4, 2>; 2];

// Rows 0..4 select the two keys and force their individual inverse
// serials. Rows 4 and 5 use the common normalized mask column once.
fn rows(eq: &Matrix) -> Result<[[G1; 3]; 6]> {
    let mut m = [[G1::identity(); 3]; 6];
    for j in 0..2 {
        m[j][0] = eq[0].matrix[j][0];
        m[2 + j][1] = eq[1].matrix[j][0];
        require(
            eq[0].matrix[2 + j] == eq[1].matrix[2 + j],
            "wrong projection basis",
        )?;
        m[4 + j][2] = eq[0].matrix[2 + j][1];
    }
    Ok(m)
}

fn targets(j: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..2)
        .filter(move |&k| j >= 4 || k == j / 2)
        .map(move |k| (k, if j < 4 { j % 2 } else { j - 2 }))
}

fn write_local(
    keys: &[Fr; 5],
    ring: usize,
    slot: usize,
    out: &mut Vec<u8>,
    rng: &mut impl CryptoRngCore,
) -> Result<Zeroizing<[Fr; RING_SIZE]>> {
    let [a, b, h, k, n] = *keys;
    let [r, w, rho] = *Zeroizing::new(std::array::from_fn::<_, 3, _>(|_| nonzero(rng)));
    let t = fr(slot);
    write(
        &[r, t + a * r, w, b * t + a * w].map(|v| G1::generator() * v),
        out,
    );
    write(&[b * r - w, rho].map(|v| G2::generator() * v), out);
    slots(slot, ring * RING_SIZE, [b, h, k, n, r, w, rho], out)
}

fn read_local(header: Header, ring: usize, input: &mut Reader<'_>) -> Result<Weights> {
    let left = read_array(input)?;
    let right = read_array(input)?;
    read_slots(input, header, ring * RING_SIZE, left, right)
}

fn prove(
    eq: &Matrix,
    slots: [usize; 2],
    witness: &[Fr; 3],
    out: &mut Vec<u8>,
    rng: &mut impl CryptoRngCore,
) -> Result<()> {
    require(slots.iter().all(|&i| i < RING_SIZE), "wrong total slot")?;
    let m = rows(eq)?;
    for (j, row) in m.iter().enumerate() {
        let target: G1 = targets(j).map(|(k, r)| eq[k].rows[slots[k]][r]).sum();
        require(linear::dot(row, witness) == target, "bad total opening")?;
    }
    let base = Zeroizing::new(std::array::from_fn::<_, 5, _>(|_| nonzero(rng)));
    let [a, b, h, k, n] = *base;
    let (g, p) = (G1::generator(), G2::generator());
    write(&[a, b + a * n, n].map(|v| g * v), out);
    write(&[b, h, k, a * h, a * k, n].map(|v| p * v), out);
    let masks = [
        write_local(&base, 0, slots[0], out, rng)?,
        write_local(&base, 1, slots[1], out, rng)?,
    ];
    let l = Zeroizing::new(std::array::from_fn::<_, 3, _>(|_| scalar(rng)));
    write(&l.map(|v| p * v), out);
    for j in 0..3 {
        (p * (witness[j] + l[j] * b)).encode(out);
    }
    for (j, row) in m.iter().enumerate() {
        let mut pi = linear::dot(row, &l);
        // The inverse-serial target row is identically g and
        // sum S_i = 0, so its mask-weighted sum vanishes exactly.
        if j != 1 && j != 3 {
            for (k, r) in targets(j) {
                for i in 0..RING_SIZE {
                    pi -= eq[k].rows[i][r] * masks[k][i];
                }
            }
        }
        pi.encode(out);
    }
    Ok(())
}

fn verify(eq: &Matrix, input: &mut Reader<'_>) -> Result<()> {
    let m = rows(eq)?;
    let header = Header::read(input)?;
    let weights = [read_local(header, 0, input)?, read_local(header, 1, input)?];
    let l = read_array::<G2, 3>(input)?;
    let z = read_array::<G2, 3>(input)?;
    let p = G2::generator();
    let corrections = read_array::<G1, 6>(input)?;
    for (masked, column, base) in [(true, l, p), (false, z, header.right[0])] {
        for (j, row) in m.iter().enumerate() {
            let pi = corrections[j];
            let mut terms = Vec::with_capacity(36);
            terms.extend(row.iter().copied().zip(column));
            terms.push((-pi, base));
            for (k, r) in targets(j) {
                let v = if masked {
                    &weights[k].masks
                } else {
                    &weights[k].values
                };
                if r == 1 {
                    require(
                        eq[k].rows.iter().all(|t| t[r] == G1::generator()),
                        "wrong inverse target",
                    )?;
                    if !masked {
                        terms.push((-G1::generator(), p));
                    }
                } else {
                    terms.extend(eq[k].rows.iter().zip(v).map(|(t, &q)| (-t[r], q)));
                }
            }
            check(&terms)?;
        }
    }
    Ok(())
}

impl RingLink<'_> {
    pub(in crate::transaction::fail_stop::funding) fn write_total(
        &self,
        other: &Self,
        slots: [usize; 2],
        openings: [&Opening; 2],
        blind: Fr,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        let f = Zeroizing::new(mask_of(openings[0].mask));
        let s = Zeroizing::new(mask_of(openings[1].mask));
        let w = Zeroizing::new([openings[0].debit, openings[1].debit, blind - f[1] - s[1]]);
        prove(&[self.axis()?, other.axis()?], slots, &w, out, rng)
    }

    pub(in crate::transaction::fail_stop::funding) fn read_total(
        &self,
        other: &Self,
        r: &mut Reader<'_>,
    ) -> Result<()> {
        verify(&[self.axis()?, other.axis()?], r)
    }
}

//! Normalized selectors from the December 23 research snapshot.
//! The caller supplies complete, checked sources and one common mask
//! coordinate per binding. There are no independent old-subtotal rows.
//! Every pairing equality is checked separately. Joint privacy of the
//! correlated commitments, serials and signatures remains unproved.
use super::*;

#[cfg(feature = "experimental-v15")]
mod tables;
mod total;

struct Sender {
    a: G1,
    // Both versions keep b and n fresh and private.
    blind: Zeroizing<[Fr; 2]>,
    #[cfg(not(feature = "experimental-v15"))]
    denominators: Zeroizing<[Fr; 2]>,
}

#[cfg(not(feature = "experimental-v15"))]
impl Sender {
    fn write(out: &mut Vec<u8>, rng: &mut impl CryptoRngCore) -> Self {
        let base = Zeroizing::new(std::array::from_fn::<_, 5, _>(|_| nonzero(rng)));
        let [a, b, h, k, n] = *base;
        let (g, p) = (G1::generator(), G2::generator());
        write(&[a, b + a * n, n].map(|v| g * v), out);
        write(&[b, h, k, a * h, a * k, n].map(|v| p * v), out);
        Self {
            a: g * a,
            blind: Zeroizing::new([b, n]),
            denominators: Zeroizing::new([h, k]),
        }
    }

    fn correction(&self, position: usize, numerator: Fr) -> Result<G1> {
        let [h, k] = *self.denominators;
        Ok(G1::generator() * (numerator * invert(h + fr(position + 1) * k)?))
    }
}

const LAST: usize = RING_SIZE - 1;
const _: () = assert!(LAST == 15);

struct Weights {
    b: G2,
    masks: [G2; RING_SIZE],
    values: [G2; RING_SIZE],
}

fn fr(i: usize) -> Fr {
    Fr::from(i as u64)
}

fn invert(v: Fr) -> Result<Fr> {
    Option::from(v.invert()).ok_or(Error("singular selector"))
}

// Public position coefficients are small integers, at most 32.
fn scale(mut point: G2, mut coefficient: usize) -> G2 {
    let mut result = G2::identity();
    while coefficient != 0 {
        if coefficient & 1 == 1 {
            result += point;
        }
        point = point.double();
        coefficient >>= 1;
    }
    result
}

#[derive(Clone, Copy)]
struct Header {
    left: [G1; 3],
    right: [G2; 6],
}

impl Header {
    #[cfg(not(feature = "experimental-v15"))]
    fn read(input: &mut Reader<'_>) -> Result<Self> {
        Self::checked(read_array(input)?, read_array(input)?)
    }

    fn checked([a, m, n]: [G1; 3], [b, h, k, ah, ak, copy]: [G2; 6]) -> Result<Self> {
        let (g, p) = (G1::generator(), G2::generator());
        require(
            ![a, n].contains(&G1::identity()) && ![b, h, k].contains(&G2::identity()),
            "empty shared base",
        )?;
        check(&[(a, h), (-g, ah)])?;
        check(&[(a, k), (-g, ak)])?;
        check(&[(n, p), (-g, copy)])?;
        check(&[(m, p), (-a, copy), (-g, b)])?;
        Ok(Self {
            left: [a, m, n],
            right: [b, h, k, ah, ak, copy],
        })
    }
}

// X and V commit to t and b*t with a common slope a. The slot
// equations below force one selection across all four public rows.
#[cfg(not(feature = "experimental-v15"))]
fn support(
    slot: usize,
    out: &mut Vec<u8>,
    rng: &mut impl CryptoRngCore,
) -> Result<(Fr, Zeroizing<[Fr; RING_SIZE]>)> {
    require(slot < RING_SIZE, "invalid two-projection index")?;
    let random = Zeroizing::new(std::array::from_fn::<_, 8, _>(|_| nonzero(rng)));
    let [a, b, h, k, n, r, w, rho] = *random;
    let (g, p) = (G1::generator(), G2::generator());
    let t = fr(slot);
    let x = t + a * r;
    let m = b + a * n;
    let v = b * t + a * w;
    write(&[a, m, n, r, x, w, v].map(|z| g * z), out);
    write(
        &[b, h, k, a * h, a * k, n, b * r - w, rho].map(|z| p * z),
        out,
    );
    let sender = Sender {
        a: g * a,
        blind: Zeroizing::new([b, n]),
        denominators: Zeroizing::new([h, k]),
    };
    let masks = slots(&sender, slot, 0, [r, w, rho], out)?;
    Ok((b, masks))
}

// The final slot is implicit. Sum S = 0 and sum Y = 1 give
// sum (Y - b*S) = 1 exactly, even when the last slot is real.
fn slots(
    sender: &Sender,
    slot: usize,
    base: usize,
    secret: [Fr; 3],
    out: &mut Vec<u8>,
) -> Result<Zeroizing<[Fr; RING_SIZE]>> {
    let [b, n] = *sender.blind;
    let [r, w, rho] = *Zeroizing::new(secret);
    let p = G2::generator();
    let mut masks = Zeroizing::new([Fr::zero(); RING_SIZE]);
    let mut sum = Fr::zero();
    for i in 0..RING_SIZE {
        let z = fr(base + i + 1);
        let bit = fr(usize::from(i == slot));
        let (s, y) = if i < LAST {
            let y = (bit + b * rho) * invert(Fr::one() - b * z)?;
            (p * y).encode(out);
            (rho + z * y, y)
        } else {
            (-sum, bit - b * sum)
        };
        sum += s;
        masks[i] = s;
        let numerator = r * y - (w - fr(i) * n) * s;
        sender.correction(base + i, numerator)?.encode(out);
    }
    Ok(masks)
}

#[cfg(feature = "experimental-v15")]
fn support(
    slot: usize,
    out: &mut Vec<u8>,
    rng: &mut impl CryptoRngCore,
) -> Result<(Fr, Zeroizing<[Fr; RING_SIZE]>)> {
    let sender = Sender::write(out, rng);
    let masks = total::write_local(&sender, 0, slot, out, rng)?;
    Ok((sender.blind[0], masks))
}

#[cfg(feature = "experimental-v15")]
fn read_support(input: &mut Reader<'_>) -> Result<Weights> {
    total::read_local(Header::read(input)?, 0, input)
}

#[cfg(not(feature = "experimental-v15"))]
fn read_support(input: &mut Reader<'_>) -> Result<Weights> {
    let [a, m, n, r, x, w, v] = read_array::<G1, 7>(input)?;
    let [b, h, k, ah, ak, copy, shift, rho] = read_array::<G2, 8>(input)?;
    let header = Header::checked([a, m, n], [b, h, k, ah, ak, copy])?;
    read_slots(input, header, 0, [r, x, w, v], [shift, rho])
}

fn read_slots(
    input: &mut Reader<'_>,
    header: Header,
    base: usize,
    [r, x, w, v]: [G1; 4],
    [shift, rho]: [G2; 2],
) -> Result<Weights> {
    let [a, m, n] = header.left;
    let [b, h, k, ah, ak, _] = header.right;
    let (g, p) = (G1::generator(), G2::generator());
    require(
        r != G1::identity() && w != G1::identity() && rho != G2::identity(),
        "empty local witness",
    )?;
    check(&[(r, b), (-w, p), (-g, shift)])?;
    check(&[(x, b), (-a, shift), (-v, p)])?;
    let mut masks = [G2::identity(); RING_SIZE];
    let mut values = masks;
    let (mut ss, mut yy) = (G2::identity(), p);
    let (mut u, mut vi, mut wi) = (x, v, w);
    let (mut hi, mut ahi, mut zb) = (
        h + scale(k, base + 1),
        ah + scale(ak, base + 1),
        scale(b, base + 1),
    );
    for i in 0..RING_SIZE {
        let (s, y) = if i < LAST {
            require(zb != p, "singular two-projection coefficient")?;
            let y = G2::decode(input)?;
            (rho + scale(y, base + i + 1), y)
        } else {
            (ss, yy)
        };
        ss -= s;
        yy -= y;
        require(hi != G2::identity(), "empty local denominator")?;
        let pi = G1::decode(input)?;
        // Subtract a times the first equation from the second. The
        // result is exactly (X-aR-i)*(Y_i-bS_i)=0.
        check(&[(r, y), (-wi, s), (-pi, hi)])?;
        check(&[(u, y), (-vi, s), (-pi, ahi)])?;
        masks[i] = s;
        values[i] = y;
        u -= g;
        vi -= m;
        wi -= n;
        hi += k;
        ahi += ak;
        zb += b;
    }
    Ok(Weights { b, masks, values })
}

impl RingLink<'_> {
    // The caller subtracts hidden([r0-r1, 0]) from each checked source
    // and normalizes the debit in the same way. Their remaining mask
    // differences are equal, so both amount equations use one scalar.
    fn axis(&self) -> Result<Equations<4, 2>> {
        require(
            self.sources.len() == RING_SIZE
                && self.sources.iter().all(|s| !s.old)
                && self.debit.prior.is_none(),
            "normalized selector requires a single period and no prior rows",
        )?;
        let current = self.current();
        Ok(Equations {
            matrix: current.matrix.map(|[key, a, b]| [key, a + b]),
            rows: current.rows,
        })
    }

    pub(in crate::transaction::fail_stop::funding) fn write_twin(
        &self,
        slot: usize,
        opening: &Opening,
        target_mask: Fr,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        let source = Zeroizing::new(mask_of(opening.mask));
        self.axis()?.send_twin(
            slot,
            &Zeroizing::new([opening.debit, target_mask - source[1]]),
            out,
            rng,
        )
    }

    pub(in crate::transaction::fail_stop::funding) fn read_twin(
        &self,
        input: &mut Reader<'_>,
    ) -> Result<()> {
        self.axis()?.check_twin(input)
    }
}

impl Equations<4, 2> {
    fn fresh_rows(
        &self,
        witness: &[Fr; 2],
        masks: &[Fr; RING_SIZE],
        b: Fr,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) {
        let l = Zeroizing::new(std::array::from_fn::<_, 2, _>(|_| scalar(rng)));
        let p = G2::generator();
        write(&l.map(|v| p * v), out);
        for (&x, &pad) in witness.iter().zip(l.iter()) {
            (p * (x + b * pad)).encode(out);
        }
        for j in 0..self.matrix.len() {
            let sum: G1 = (0..RING_SIZE).map(|i| self.rows[i][j] * masks[i]).sum();
            (linear::dot(&self.matrix[j], &l) - sum).encode(out);
        }
    }

    fn verify_rows(&self, w: Weights, input: &mut Reader<'_>) -> Result<()> {
        let l = read_array::<G2, 2>(input)?;
        let x = read_array::<G2, 2>(input)?;
        for j in 0..self.matrix.len() {
            let pi = G1::decode(input)?;
            // Subtracting b times the first equation from the second
            // yields M(X - bL) = T at the one selected position.
            for (blind, column, weights) in [(G2::generator(), l, &w.masks), (w.b, x, &w.values)] {
                let mut terms = Vec::with_capacity(2 + 1 + RING_SIZE);
                terms.extend(self.matrix[j].into_iter().zip(column));
                terms.push((-pi, blind));
                terms.extend(self.rows.iter().zip(weights).map(|(row, &v)| (-row[j], v)));
                check(&terms)?;
            }
        }
        Ok(())
    }

    fn send_twin(
        &self,
        slot: usize,
        witness: &[Fr; 2],
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        require(slot < RING_SIZE, "invalid two-projection slot")?;
        for (row, target) in self.matrix.iter().zip(self.rows[slot]) {
            require(
                linear::dot(row, witness) == target,
                "wrong two-projection witness",
            )?;
        }
        let (b, masks) = support(slot, out, rng)?;
        self.fresh_rows(witness, &masks, b, out, rng);
        Ok(())
    }

    fn check_twin(&self, input: &mut Reader<'_>) -> Result<()> {
        self.verify_rows(read_support(input)?, input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    fn opening(amount: u64) -> Opening {
        Opening {
            amount,
            mask: random(&mut OsRng),
            secret: random(&mut OsRng),
            debit: nonzero(&mut OsRng),
        }
    }

    fn target(amount: u64, blind: Fr) -> Debit {
        Debit {
            original: Binding::public(amount) + Binding::hidden([blind; 2]),
            prior: None,
            moved: Binding::public(0),
        }
    }

    fn ring<'a>(slot: usize, note: &Opening, debit: &'a Debit) -> Result<RingLink<'a>> {
        let mut sources = (0..RING_SIZE)
            .map(|i| Candidate {
                key: G1::generator() * nonzero(&mut OsRng),
                amount: Binding::public(i as u64),
                old: false,
            })
            .collect::<Vec<_>>();
        let blind = mask_of(note.mask)[1];
        sources[slot] = Candidate {
            key: G1::generator() * note.debit,
            amount: Binding::public(note.amount) + Binding::hidden([blind; 2]),
            old: false,
        };
        Ok(RingLink {
            sources,
            serial: Serial::new(note.debit)?,
            debit,
        })
    }

    #[test]
    fn normalized_single_ring_uses_the_implicit_final_slot() -> Result<()> {
        let note = opening(45);
        let blind = scalar(&mut OsRng);
        let debit = target(note.amount, blind);
        let mut link = ring(LAST, &note, &debit)?;
        let mut bytes = vec![];
        link.write_twin(LAST, &note, blind, &mut bytes, &mut OsRng)?;
        assert_eq!(
            bytes.len(),
            if cfg!(feature = "experimental-v15") {
                3456
            } else {
                3888
            }
        );
        let mut reader = Reader::new(&bytes);
        link.read_twin(&mut reader)?;
        assert_eq!(reader.remaining(), 0);
        link.sources[LAST].amount = link.sources[LAST].amount + Binding::public(1);
        assert!(link.read_twin(&mut Reader::new(&bytes)).is_err());
        Ok(())
    }

    #[test]
    fn normalized_total_checks_both_rings_and_the_combined_amount() -> Result<()> {
        let first = opening(32);
        let second = opening(61);
        let blind = scalar(&mut OsRng);
        let zero = target(0, Fr::zero());
        let sum = target(first.amount + second.amount, blind);
        let mut a = ring(0, &first, &zero)?;
        let mut b = ring(LAST, &second, &sum)?;
        let mut bytes = vec![];
        a.write_total(
            &b,
            [0, LAST],
            [&first, &second],
            blind,
            &mut bytes,
            &mut OsRng,
        )?;
        assert_eq!(
            bytes.len(),
            if cfg!(feature = "experimental-v15") {
                6336
            } else {
                6768
            }
        );
        let mut reader = Reader::new(&bytes);
        a.read_total(&b, &mut reader)?;
        assert_eq!(reader.remaining(), 0);
        assert!(
            a.read_total(&b, &mut Reader::new(&bytes[..bytes.len() - 1]))
                .is_err()
        );
        b.sources[LAST].amount = b.sources[LAST].amount + Binding::public(1);
        assert!(a.read_total(&b, &mut Reader::new(&bytes)).is_err());
        b.sources[LAST].amount = b.sources[LAST].amount - Binding::public(1);
        a.sources[0].key += G1::generator();
        assert!(a.read_total(&b, &mut Reader::new(&bytes)).is_err());
        Ok(())
    }
}

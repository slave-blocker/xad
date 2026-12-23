//! Use the lab selector with the pairing groups exchanged so that ledger
//! keys and amount bindings stay in the 48-byte group. One set of weights
//! chooses every row, including both constraints on the same scalar a.
use super::*;

pub(super) mod compact;
use super::compact as compact_credit;

static BASES: LazyLock<Bases<G2>> = LazyLock::new(Bases::protocol);

struct Equations<const R: usize, const C: usize> {
    matrix: linear::Matrix<R, C, G1>,
    rows: [[G1; R]; RING_SIZE],
}

impl<const R: usize, const C: usize> Equations<R, C> {
    fn verify(&self, input: &mut Reader<'_>) -> Result<()> {
        Selection::<R, C, G2>::decode(input)?.verify(&BASES, &self.matrix, &self.rows)
    }

    fn prove(
        &self,
        slot: usize,
        witness: &[Fr; C],
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        Selection::prove(&BASES, &self.matrix, &self.rows, slot, witness, rng)?.encode(out);
        Ok(())
    }
}

struct Candidate {
    key: G1,
    amount: Binding,
    old: bool,
    normalized: bool,
}

pub(super) struct RingLink<'a> {
    sources: Vec<Candidate>,
    serial: Serial,
    debit: &'a Debit,
}

impl<'a> RingLink<'a> {
    pub(super) fn normalized(
        sources: &[compact_credit::Credit],
        serial: Serial,
        debit: &'a Debit,
    ) -> Self {
        Self {
            sources: sources
                .iter()
                .map(|c| Candidate {
                    key: c.key,
                    amount: c.amount,
                    old: false,
                    normalized: true,
                })
                .collect(),
            serial,
            debit,
        }
    }

    pub(super) fn new(
        chain: &Ledger,
        context: &Context,
        ids: &References,
        serial: Serial,
        debit: &'a Debit,
    ) -> Result<Self> {
        let mut sources = Vec::with_capacity(RING_SIZE);
        for &id in ids {
            let key = chain
                .output(id)
                .and_then(|output| output.debit.as_deref())
                .copied()
                .ok_or(Error("missing ordinary debit key"))?;
            sources.push(Candidate {
                key,
                amount: Binding::source(chain, id)?,
                old: previous_period(id.height) != context.boundary,
                normalized: chain.output(id).is_some_and(|o| o.bounds.is_some()),
            });
        }
        Ok(Self {
            sources,
            serial,
            debit,
        })
    }

    // aG = K_i, aS = G, V - amount_i = mask(delta).
    fn current(&self) -> Equations<4, 3> {
        let mut matrix = [[G1::identity(); 3]; 4];
        matrix[0][0] = G1::generator();
        matrix[1][0] = self.serial.0;
        for i in 0..2 {
            matrix[2 + i][1..].copy_from_slice(&PARAMS.range.left.row(factors::LARGE - i));
        }
        let rows = std::array::from_fn(|i| {
            let source = &self.sources[i];
            let [x, y] = (self.debit.original - source.amount).0;
            [source.key, G1::generator(), x, y]
        });
        Equations { matrix, rows }
    }

    // For the same i, P - (old_i ? amount_i : 0) = mask(prior_delta).
    fn with_prior(&self, prior: Binding) -> Equations<6, 5> {
        let current = self.current();
        let mut matrix = [[G1::identity(); 5]; 6];
        for (row, old) in matrix.iter_mut().zip(current.matrix) {
            row[..3].copy_from_slice(&old);
        }
        for i in 0..2 {
            matrix[4 + i][3..].copy_from_slice(&current.matrix[2 + i][1..]);
        }
        let rows = std::array::from_fn(|i| {
            let source = &self.sources[i];
            let [x, y] = if source.old {
                prior - source.amount
            } else {
                prior
            }
            .0;
            let [key, generator, u, v] = current.rows[i];
            [key, generator, u, v, x, y]
        });
        Equations { matrix, rows }
    }

    pub(super) fn verify(&self, input: &mut Reader<'_>) -> Result<()> {
        match self.debit.prior {
            None => self.current().verify(input),
            Some(prior) => self.with_prior(prior).verify(input),
        }
    }

    pub(super) fn prove(
        &self,
        slot: usize,
        opening: &Opening,
        masks: &DebitMasks,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        let mut source = Zeroizing::new(mask_of(opening.mask));
        if self.sources[slot].normalized {
            source[0] = source[1];
        }
        let delta: Zeroizing<Mask> =
            Zeroizing::new(std::array::from_fn(|i| masks.original[i] - source[i]));
        match self.debit.prior {
            None => self.current().prove(
                slot,
                &Zeroizing::new([opening.debit, delta[0], delta[1]]),
                out,
                rng,
            ),
            Some(prior) => {
                let mut witness = Zeroizing::new([
                    opening.debit,
                    delta[0],
                    delta[1],
                    masks.prior[0],
                    masks.prior[1],
                ]);
                if self.sources[slot].old {
                    witness[3] -= source[0];
                    witness[4] -= source[1];
                }
                self.with_prior(prior).prove(slot, &witness, out, rng)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn one_source_fixes_serial_amount_and_period() {
        let slot = 15; // includes the implicit final weight
        let opening = Opening {
            amount: 45,
            mask: random(&mut OsRng),
            secret: random(&mut OsRng),
            debit: nonzero(&mut OsRng),
        };
        let masks = DebitMasks {
            original: fresh(&mut OsRng),
            prior: fresh(&mut OsRng),
            moved: [Fr::zero(); 2],
        };
        let debit = Debit {
            original: Binding::public(45) + Binding::hidden(masks.original),
            prior: Some(Binding::public(45) + Binding::hidden(masks.prior)),
            moved: Binding::public(0),
        };
        let mut sources = (0..RING_SIZE)
            .map(|i| Candidate {
                key: G1::generator() * nonzero(&mut OsRng),
                amount: Binding::public(i as u64),
                old: false,
                normalized: true,
            })
            .collect::<Vec<_>>();
        sources[slot] = Candidate {
            key: G1::generator() * opening.debit,
            amount: Binding::opening(opening.amount, opening.mask),
            old: true,
            normalized: false,
        };
        let serial = Serial::new(opening.debit).unwrap();
        let mut ring = RingLink {
            sources,
            serial,
            debit: &debit,
        };
        let mut wire = Vec::new();
        ring.prove(slot, &opening, &masks, &mut wire, &mut OsRng)
            .unwrap();
        assert_eq!(wire.len(), 8832);
        let verify = |ring: &RingLink| ring.verify(&mut Reader::new(&wire));
        verify(&ring).unwrap();

        // Go straight to the equations, without a transaction hash or CLSAG.
        ring.serial = Serial::new(nonzero(&mut OsRng)).unwrap();
        assert!(verify(&ring).is_err());
        ring.serial = serial;
        ring.sources[slot].old = false;
        assert!(verify(&ring).is_err());
        ring.sources[slot].old = true;
        ring.sources[slot].amount = Binding::opening(44, opening.mask);
        assert!(verify(&ring).is_err());
        ring.sources[slot].amount = Binding::opening(45, opening.mask);
        ring.sources[slot].key = ring.sources[0].key;
        assert!(verify(&ring).is_err());
        assert!(
            ring.prove(slot, &opening, &masks, &mut Vec::new(), &mut OsRng)
                .is_err()
        );
    }

    #[test]
    fn projected_equations_exhaustive_over_small_field() {
        // An independent finite model enumerates all weights, claimed
        // indices, debit keys and serials, including malformed choices.
        const Q: usize = 7;
        let mut accepted = 0;
        for code in 0..Q.pow(3) {
            let w = [code % Q, code / Q % Q, code / Q / Q];
            if w.iter().sum::<usize>() % Q != 1 {
                continue;
            }
            for t in 0..Q {
                if w.iter().enumerate().any(|(i, x)| x * (t + Q - i) % Q != 0) {
                    continue;
                }
                assert!(t < w.len());
                assert_eq!(w[t], 1);
                assert_eq!(w.iter().sum::<usize>(), 1);
                for a in 0..Q {
                    let allowed: Vec<_> = (0..Q).filter(|s| a * s % Q == 1).collect();
                    assert_eq!(allowed.len(), usize::from(a != 0));
                    accepted += allowed.len();
                }
            }
        }
        assert_eq!(accepted, 3 * (Q - 1));
    }
}

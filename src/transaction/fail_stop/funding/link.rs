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
        // All v11 payment bindings use one common mask. A public reward
        // has a zero opening mask and therefore zero in both coordinates.
        let source = Zeroizing::new([compact_credit::audit_mask(opening.mask); 2]);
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

#[cfg(all(test, xad_local_tests))]
include!("../../../../tests/unit/transaction/fail_stop/funding/link.rs");

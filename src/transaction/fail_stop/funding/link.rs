//! A cyclic OR proof. Each branch uses one common challenge for the
//! destination, its image, the original amount and any old-period amount.
//! Only the responses use the different groups' native scalar fields.
use super::*;
use crate::crypto::{clsag::image_base, curve::G};

// Both scalar moduli exceed 2^248. No challenge reduction in either field.
type Challenge = [u8; 31];

fn scalars(bytes: Challenge) -> (Scalar, Fr) {
    let mut curve = [0; WIDTH];
    curve[..31].copy_from_slice(&bytes);
    let mut field = [0; 32];
    field[..31].copy_from_slice(&bytes);
    (
        Scalar::from_bytes(&curve).expect("248 bits"),
        Fr::from_bytes(&field).unwrap(),
    )
}

struct Branch {
    key: Point,
    base: Point,
    difference: Binding,
    previous: Option<Binding>,
    old: bool,
}

#[derive(zeroize::ZeroizeOnDrop)]
struct Response {
    key: Scalar,
    delta: Mask,
    prior: Mask,
}

impl Response {
    fn random(rng: &mut impl CryptoRngCore) -> Self {
        Self {
            key: random(rng),
            delta: fresh(rng),
            prior: fresh(rng),
        }
    }

    fn read(input: &mut Reader<'_>, has_prior: bool) -> Result<Self> {
        Ok(Self {
            key: Scalar::decode(input)?,
            delta: read_array(input)?,
            prior: if has_prior {
                read_array(input)?
            } else {
                [Fr::zero(); 2]
            },
        })
    }

    fn write(&self, out: &mut Vec<u8>, has_prior: bool) {
        self.key.encode(out);
        write(&self.delta, out);
        if has_prior {
            write(&self.prior, out);
        }
    }
}

pub(super) struct RingLink {
    prefix: Hash,
    image: Point,
    branches: Vec<Branch>,
}

impl RingLink {
    pub(super) fn new(
        chain: &Ledger,
        context: &Context,
        ids: &References,
        image: Point,
        debit: &Debit,
    ) -> Result<Self> {
        let mut bytes = context.strand.bytes();
        context.scale.encode(&mut bytes);
        context.boundary.encode(&mut bytes);
        context.fee.encode(&mut bytes);
        image.encode(&mut bytes);
        debit.original.encode(&mut bytes);
        debit.moved.encode(&mut bytes);
        if let Some(prior) = debit.prior {
            prior.encode(&mut bytes);
        }
        let mut branches = Vec::with_capacity(RING_SIZE);
        for &id in ids {
            let key = chain
                .output(id)
                .ok_or(Error("missing payment source"))?
                .record()
                .public(Role::Ordinary)?;
            let source = Binding::source(chain, id)?;
            id.encode(&mut bytes);
            key.encode(&mut bytes);
            source.encode(&mut bytes);
            let old = id.height <= context.boundary;
            branches.push(Branch {
                key,
                base: image_base(key),
                old,
                difference: debit.original - source,
                previous: debit.prior.map(|p| if old { p - source } else { p }),
            });
        }
        Ok(Self {
            prefix: hash(b"funding/link/v2", &[&bytes]),
            image,
            branches,
        })
    }

    fn step(&self, i: usize, c: Challenge, response: &Response) -> Challenge {
        let branch = &self.branches[i];
        let (curve, field) = scalars(c);
        let mut bytes = Vec::new();
        (G * response.key + branch.key * curve).encode(&mut bytes);
        (branch.base * response.key + self.image * curve).encode(&mut bytes);
        (Binding::hidden(response.delta) + branch.difference * field).encode(&mut bytes);
        if let Some(prior) = branch.previous {
            (Binding::hidden(response.prior) + prior * field).encode(&mut bytes);
        }
        hash(
            b"funding/link/round/v2",
            &[&self.prefix, &[i as u8], &bytes],
        )[..31]
            .try_into()
            .unwrap()
    }

    pub(super) fn prove(
        &self,
        slot: usize,
        opening: &Opening,
        masks: &DebitMasks,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<()> {
        let source = mask_of(opening.mask);
        let real = &self.branches[slot];
        let delta: Mask = std::array::from_fn(|j| masks.original[j] - source[j]);
        let prior: Mask =
            std::array::from_fn(|j| masks.prior[j] - if real.old { source[j] } else { Fr::zero() });
        require(
            real.key == G * opening.secret
                && self.image == real.base * opening.secret
                && real.difference == Binding::hidden(delta)
                && real.previous.is_none_or(|p| p == Binding::hidden(prior)),
            "funding witness mismatch",
        )?;
        let mut responses: [Response; RING_SIZE] = std::array::from_fn(|_| Response::random(rng));
        let mut challenges = [[0; 31]; RING_SIZE];
        let mut i = (slot + 1) % RING_SIZE;
        challenges[i] = self.step(slot, [0; 31], &responses[slot]);
        while i != slot {
            let next = (i + 1) % RING_SIZE;
            challenges[next] = self.step(i, challenges[i], &responses[i]);
            i = next;
        }
        let (curve, field) = scalars(challenges[slot]);
        let response = &mut responses[slot];
        response.key -= curve * opening.secret;
        for j in 0..2 {
            response.delta[j] -= field * delta[j];
            response.prior[j] -= field * prior[j];
        }
        challenges[0].encode(out);
        for response in responses {
            response.write(out, real.previous.is_some());
        }
        Ok(())
    }

    pub(super) fn verify(&self, input: &mut Reader<'_>) -> Result<()> {
        let initial = input.array()?;
        let mut c = initial;
        for (i, branch) in self.branches.iter().enumerate() {
            let response = Response::read(input, branch.previous.is_some())?;
            c = self.step(i, c, &response);
        }
        require(c == initial, "invalid funding ring link")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn one_branch_must_satisfy_all_rows() {
        let slot = 7;
        let opening = Opening {
            amount: 45,
            mask: random(&mut OsRng),
            secret: random(&mut OsRng),
        };
        let masks = DebitMasks {
            original: fresh(&mut OsRng),
            prior: fresh(&mut OsRng),
            moved: [Fr::zero(); 2],
        };
        let real = Binding::opening(45, opening.mask);
        let mut branches = Vec::new();
        for i in 0..RING_SIZE {
            let key = G * if i == slot {
                opening.secret
            } else {
                random(&mut OsRng)
            };
            let source = if i == slot {
                real
            } else {
                Binding::public(i as u64)
            };
            branches.push(Branch {
                key,
                base: image_base(key),
                old: true,
                difference: Binding::public(45) + Binding::hidden(masks.original) - source,
                previous: Some(Binding::public(45) + Binding::hidden(masks.prior) - source),
            });
        }
        let mut ring = RingLink {
            prefix: [1; 32],
            image: key_image(opening.secret),
            branches,
        };
        let mut proof = Vec::new();
        ring.prove(slot, &opening, &masks, &mut proof, &mut OsRng)
            .unwrap();
        ring.verify(&mut Reader::new(&proof)).unwrap();
        let verify = |r: &RingLink| r.verify(&mut Reader::new(&proof));
        let amount = ring.branches[slot].difference;
        ring.branches[slot].difference = ring.branches[slot + 1].difference;
        assert!(verify(&ring).is_err());
        ring.branches[slot].difference = amount;
        let previous = ring.branches[slot].previous;
        ring.branches[slot].previous = Some(Binding::public(0));
        assert!(verify(&ring).is_err());
        ring.branches[slot].previous = previous;
        ring.image = key_image(random(&mut OsRng));
        assert!(verify(&ring).is_err());
    }
}

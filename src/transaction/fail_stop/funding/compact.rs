//! Mandatory four-place credit proof. Read every candidate from the
//! parent ledger. Verify each selector and split equation independently.
//! This does not establish joint privacy or prove theft detection.
use super::*;
use crate::amount::{CAPACITY, Ratio};
mod digits;

static KEYS: LazyLock<digits::Keys> = LazyLock::new(|| {
    digits::Keys::read_setup(include_bytes!("compact/radix.bin"))
        .expect("checked compact split parameters")
});

// Tick bounds are computed from every possible source, including spent
// decoys. The sender cannot use a private balance to shorten the proof.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bounds {
    low: u64,
    high: u64,
    pub(crate) first_split: bool,
}

impl Bounds {
    pub(crate) fn contains(self, amount: u64) -> bool {
        (self.low..=self.high).contains(&amount)
    }
}

impl Encode for Bounds {
    fn encode(&self, out: &mut Vec<u8>) {
        self.low.encode(out);
        (self.high | (u64::from(self.first_split) << 63)).encode(out);
    }
}

impl Decode for Bounds {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let low = u64::decode(input)?;
        let tag = u64::decode(input)?;
        let first_split = tag >> 63 != 0;
        let high = tag & !(1 << 63);
        require(low <= high && high <= CAPACITY, "invalid credit bounds")?;
        Ok(Self {
            low,
            high,
            first_split,
        })
    }
}

// Store just the extra statement needed to verify a receipt after the
// history cut. This is included in the authenticated boundary record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Credit {
    pub(super) key: G1,
    pub(super) amount: Binding,
    bounds: Bounds,
}

impl Encode for Credit {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.encode(out);
        self.amount.encode(out);
        self.bounds.encode(out);
    }
}

impl Decode for Credit {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let key = G1::decode(input)?;
        require(key != G1::identity(), "missing credit key")?;
        Ok(Self {
            key,
            amount: Binding::decode(input)?,
            bounds: Bounds::decode(input)?,
        })
    }
}

impl Credit {
    pub(crate) fn from_output(o: &Output) -> Option<Self> {
        Some(Self {
            bounds: o.bounds?,
            key: *o.debit.as_deref()?,
            amount: *o.binding.as_deref()?,
        })
    }

    pub(crate) fn reward(output: &Output, value: u64) -> Option<Self> {
        if value > CAPACITY || output.binding.is_some() {
            return None;
        }
        Some(Self {
            key: *output.debit.as_deref()?,
            amount: Binding::public(value),
            bounds: Bounds {
                low: value,
                high: value,
                first_split: false,
            },
        })
    }
}

pub(crate) fn audit_mask(mask: Scalar) -> Fr {
    mask_of(mask)[1]
}

impl Binding {
    pub(crate) fn normalized(value: u64, mask: Scalar) -> Self {
        Self::public(value) + Self::hidden([audit_mask(mask); 2])
    }
}

struct Plan {
    rows: Vec<Vec<Credit>>,
    bounds: Bounds,
    prove_range: bool,
    reduction: Option<Ratio>,
}

impl Plan {
    // Both finish and verify check the projection's ring policy before
    // computing the funding bounds shared by payments and renewals.
    fn new(view: &impl View, rings: &[References], count: usize, fee: u64) -> Result<Self> {
        require(
            (1..=2).contains(&rings.len()) && (1..=2).contains(&count),
            "unsupported compact dimensions",
        )?;
        let mut rows = Vec::new();
        let mut low = 0;
        let mut high = 0;
        let mut reduction = None;
        for ring in rings {
            let mut candidates = ring
                .iter()
                .map(|&id| view.credit(id).ok_or(Error("missing checked credit")))
                .collect::<Result<Vec<_>>>()?;
            if Conversion::required(ring[0], view.next_scale())? {
                require(
                    rings.len() == 1 && count == 1,
                    "conversion requires one renewal member",
                )?;
                let ratio = view.next_scale().ratio();
                if ring.iter().all(|id| id.index < FIRST_PAYMENT_INDEX) {
                    // The ledger already knows the original miner allocation.
                    for credit in &mut candidates {
                        let amount = credit.bounds.low;
                        require(
                            credit.bounds.high == amount
                                && credit.amount == Binding::public(amount),
                            "invalid reward credit",
                        )?;
                        let value = ratio.divide(amount).0;
                        credit.bounds.low = value;
                        credit.bounds.high = value;
                        credit.amount = Binding::public(value);
                    }
                } else {
                    reduction = Some(ratio);
                }
            }
            // Two validated per-strand ceilings fit in u64.
            low += candidates.iter().map(|c| c.bounds.low).min().unwrap();
            high += candidates.iter().map(|c| c.bounds.high).max().unwrap();
            rows.push(candidates);
        }
        let net = high
            .checked_sub(fee)
            .ok_or(Error("fee exceeds public limit"))?;
        // A single credit inherits its interval only if all possible
        // sources cover the fee and fit the maximum. Otherwise prove it.
        let inherit = reduction.is_none() && count == 1 && low >= fee && net <= CAPACITY;
        let (low, high) = if inherit {
            (low - fee, net)
        } else {
            require(net >= count as u64, "insufficient payment budget")?;
            (1, (net - (count as u64 - 1)).min(CAPACITY))
        };
        Ok(Self {
            rows,
            bounds: Bounds {
                low,
                high,
                first_split: false,
            },
            prove_range: !inherit,
            reduction,
        })
    }

    fn links<'a>(
        &self,
        serials: &[Serial],
        targets: &'a [Debit; 2],
    ) -> Result<Vec<link::RingLink<'a>>> {
        let n = self.rows.len();
        require(n == serials.len(), "missing compact serial")?;
        Ok(self
            .rows
            .iter()
            .zip(serials)
            .zip(&targets[2 - n..])
            .map(|((row, &serial), debit)| link::RingLink::normalized(row, serial, debit))
            .collect())
    }

    fn targets(&self, outputs: &[Output], fee: u64) -> Result<[Debit; 2]> {
        let mut sum = Binding::public(fee);
        let split = outputs.len() == 2 && outputs.iter().all(|o| o.terms().is_none());
        for (i, output) in outputs.iter().enumerate() {
            let expected = Bounds {
                first_split: i == 0 && split,
                ..self.bounds
            };
            require(output.bounds == Some(expected), "wrong compact credit")?;
            sum = sum + *output.binding.as_deref().ok_or(Error("unbound credit"))?;
        }
        // The two-ring equations use only the sum of these two rows.
        Ok([Binding::public(0), sum].map(|original| Debit {
            original,
            prior: None,
            moved: Binding::public(0),
        }))
    }
}

pub(in crate::transaction) fn prove(
    view: &impl View,
    spends: &[Spend],
    rings: &[References],
    outputs: &mut [Output],
    openings: &[(u64, Scalar)],
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<FundingProof> {
    let plan = Plan::new(view, rings, outputs.len(), fee)?;
    require(
        openings.len() == outputs.len() && spends.len() == rings.len(),
        "wrong compact openings",
    )?;
    let mut blind = Zeroizing::new(Fr::zero());
    let mut values = Zeroizing::new(Vec::new());
    let split = outputs.len() == 2 && outputs.iter().all(|o| o.terms().is_none());
    for (i, (out, &(value, mask))) in outputs.iter_mut().zip(openings).enumerate() {
        require(
            plan.bounds.contains(value),
            "compact payment outside tick interval",
        )?;
        out.bounds = Some(Bounds {
            first_split: i == 0 && split,
            ..plan.bounds
        });
        out.binding = Some(Box::new(Binding::normalized(value, mask)));
        let b = audit_mask(mask);
        *blind += b;
        values.push((value - plan.bounds.low, b));
    }
    let mut targets = plan.targets(outputs, fee)?;
    let mut out = Vec::new();
    if let Some(ratio) = plan.reduction {
        // Prove the selector against the old amount. The new amount has
        // its own range proof below. A bounded remainder fixes the exact
        // quotient, including when a proportional cut rounds down.
        let original = spends[0].opening.amount;
        let (converted, remainder) = ratio.divide(original);
        require(
            openings[0].0.checked_add(fee) == Some(converted),
            "wrong converted credit",
        )?;
        let nonce = Zeroizing::new(super::scalar(rng));
        let prior = Binding::public(original) + Binding::hidden([*nonce; 2]);
        prior.encode(&mut out);
        let mask = *nonce * Fr::from(ratio.kept) - *blind * Fr::from(ratio.before);
        KEYS.prove(&mut out, &[(remainder, mask)], ratio.before - 1, rng)?;
        targets[1].original = prior;
        *blind = *nonce;
    }
    let serials = spends
        .iter()
        .map(|s| Serial::new(s.opening.debit))
        .collect::<Result<Vec<_>>>()?;
    let links = plan.links(&serials, &targets)?;
    let slot = |i: usize| {
        rings[i]
            .binary_search(&spends[i].id)
            .map_err(|_| Error("missing compact input"))
    };
    if links.len() == 1 {
        links[0].write_twin(slot(0)?, &spends[0].opening, *blind, &mut out, rng)?;
    } else {
        links[0].write_total(
            &links[1],
            [slot(0)?, slot(1)?],
            [&spends[0].opening, &spends[1].opening],
            *blind,
            &mut out,
            rng,
        )?;
    }
    if plan.prove_range {
        KEYS.prove(&mut out, &values, digits::cover(plan.bounds.high - 1)?, rng)?;
    }
    FundingProof::from_bytes(&out)
}

pub(in crate::transaction) fn verify(
    view: &impl View,
    tx: &Transaction,
    proof: &FundingProof,
) -> Result<()> {
    if let Some(lock) = tx.actions().find_map(|a| a.lock()) {
        require(
            tx.core.inputs.len() == 1 && matches!(tx.projection, Projection::Current),
            "invalid swap settlement",
        )?;
        return verify_swap(view, lock, tx, proof);
    }
    require(
        matches!(
            tx.projection,
            Projection::Current | Projection::Registration(_) | Projection::Member(_)
        ) && tx.actions().all(|a| matches!(a, Action::Ordinary)),
        "wrong compact transfer mode",
    )?;
    let rings = tx.rings().copied().collect::<Vec<_>>();
    tx.projection.check_rings(view, &rings)?;
    if matches!(tx.projection, Projection::Member(_)) {
        require(
            tx.outputs()
                .iter()
                .all(|o| o.terms().is_none() && o.invoice.is_none()),
            "invalid batch destination",
        )?;
    }
    let plan = Plan::new(view, &rings, tx.outputs().len(), tx.fee())?;
    let mut targets = plan.targets(tx.outputs(), tx.fee())?;
    let mut r = Reader::new(proof.as_bytes());
    if let Some(ratio) = plan.reduction {
        let prior = Binding::decode(&mut r)?;
        let remainder = prior * Fr::from(ratio.kept) - targets[1].original * Fr::from(ratio.before);
        KEYS.verify(&mut r, &[remainder], ratio.before - 1)?;
        targets[1].original = prior;
    }
    let links = plan.links(&tx.serials().collect::<Vec<_>>(), &targets)?;
    if links.len() == 1 {
        links[0].read_twin(&mut r)?;
    } else {
        links[0].read_total(&links[1], &mut r)?;
    }
    if plan.prove_range {
        let credits = tx
            .outputs()
            .iter()
            .map(|o| {
                let raw = *o.binding.as_deref().ok_or(Error("unbound split"))?;
                Ok(raw - Binding::public(1))
            })
            .collect::<Result<Vec<_>>>()?;
        KEYS.verify(&mut r, &credits, digits::cover(plan.bounds.high - 1)?)?;
    }
    require(r.remaining() == 0, "trailing compact proof")
}

pub(in crate::transaction) fn check_aggregate(
    outputs: &[Output],
    fee: u64,
    moved: u64,
    mask: Fr,
) -> Result<()> {
    let mut total = Binding::public(fee);
    for o in outputs {
        total = total
            + *o.binding
                .as_deref()
                .ok_or(Error("missing renewal binding"))?;
    }
    require(
        total == Binding::public(moved) + Binding::hidden([mask; 2]),
        "wrong aggregate funding amount",
    )
}

impl Credit {
    pub(crate) fn first_split(self) -> bool {
        self.bounds.first_split
    }
}

const SWAP_BOUNDS: Bounds = Bounds {
    low: 0,
    high: CAPACITY,
    first_split: false,
};

// Both parties can open the same lock. Send only the difference of the
// normalized masks multiplied by the range proof's fresh public point.
pub(in crate::transaction) fn settle_swap(
    spend: &Spend,
    outputs: &mut [Output],
    openings: &[(u64, Scalar)],
    rng: &mut impl CryptoRngCore,
) -> Result<FundingProof> {
    let ([output], &[(value, mask)]) = (outputs, openings) else {
        return Err(Error("one swap credit required"));
    };
    require(
        SWAP_BOUNDS.contains(value) && output.terms().is_none() && output.invoice.is_none(),
        "invalid swap credit",
    )?;
    output.binding = Some(Box::new(Binding::normalized(value, mask)));
    output.bounds = Some(SWAP_BOUNDS);
    let mut wire = Vec::new();
    let blind = audit_mask(mask);
    let multiplier = KEYS.prove(&mut wire, &[(value, blind)], CAPACITY, rng)?;
    (multiplier * (audit_mask(spend.opening.mask) - blind)).encode(&mut wire);
    FundingProof::from_bytes(&wire)
}

fn verify_swap(
    view: &impl View,
    lock: OutputId,
    tx: &Transaction,
    proof: &FundingProof,
) -> Result<()> {
    let locked = view
        .retained_output(lock)
        .filter(|o| o.terms().is_some() && o.bounds.is_some())
        .and_then(|o| o.binding.as_deref())
        .ok_or(Error("missing swap lock binding"))?;
    let output = swap_credit(tx)?;
    let mut reader = Reader::new(proof.as_bytes());
    let multiplier = KEYS.verify(&mut reader, &[output], CAPACITY)?;
    let difference = G2::decode(&mut reader)?;
    require(reader.remaining() == 0, "trailing swap proof")?;

    // After subtracting the output and fee, both coordinates must be
    // multiples of the same mask direction. A nonzero multiplier and
    // first basis coordinate fix that multiple in the first equation.
    // The second equation then checks the amount independently of H.
    let residual = *locked - output - Binding::public(tx.fee());
    let basis = Binding::hidden([Fr::one(); 2]);
    for (coordinate, direction) in residual.0.into_iter().zip(basis.0) {
        check(&[(coordinate, multiplier), (-direction, difference)])?;
    }
    Ok(())
}

fn swap_credit(tx: &Transaction) -> Result<Binding> {
    let [output] = tx.outputs() else {
        return Err(Error("one swap credit required"));
    };
    require(
        output.bounds == Some(SWAP_BOUNDS) && output.terms().is_none() && output.invoice.is_none(),
        "invalid swap credit",
    )?;
    output
        .binding
        .as_deref()
        .copied()
        .ok_or(Error("missing swap credit binding"))
}

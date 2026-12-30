//! Mandatory credit proof. Every payment output proves the same interval
//! independently of the input rings. Check all selectors and ranges.
//! This does not establish joint privacy or prove theft detection.
use super::*;
use crate::amount::{CAPACITY, Ratio};
mod digits;
pub(in crate::transaction) mod packed;

use digits::{keys, layout as range_layout};

// Prove value - 1 so that even a single output must be positive. The
// verifier supplies the exact same limit for both columns and all rings.
const CREDIT_MAX_OFFSET: u64 = CAPACITY - 1;

// Store just the extra statement needed to verify a receipt after the
// history cut. This is included in the authenticated boundary record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Credit {
    pub(super) key: G1,
    pub(super) amount: Binding,
    first_split: bool,
}

impl Encode for Credit {
    fn encode(&self, out: &mut Vec<u8>) {
        self.key.encode(out);
        self.amount.encode(out);
        u8::from(self.first_split).encode(out);
    }
}

impl Decode for Credit {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let key = G1::decode(input)?;
        require(key != G1::identity(), "missing credit key")?;
        Ok(Self {
            key,
            amount: Binding::decode(input)?,
            first_split: match u8::decode(input)? {
                0 => false,
                1 => true,
                _ => return Err(Error("invalid credit split marker")),
            },
        })
    }
}

impl Credit {
    pub(crate) fn from_output(o: &Output) -> Option<Self> {
        Some(Self {
            first_split: o.first_split,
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
            first_split: false,
        })
    }

    pub(crate) fn first_split(self) -> bool {
        self.first_split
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
    reduction: Option<Ratio>,
}

impl Plan {
    // Both callers check ring eligibility first. Converted rewards and
    // private receipts use the same proof of exact quotient and remainder.
    fn new(view: &impl View, rings: &[References], count: usize) -> Result<Self> {
        require(
            (1..=2).contains(&rings.len()) && (1..=2).contains(&count),
            "unsupported compact dimensions",
        )?;
        let mut rows = Vec::new();
        let mut reduction = None;
        for ring in rings {
            let candidates = ring
                .iter()
                .map(|&id| view.credit(id).ok_or(Error("missing checked credit")))
                .collect::<Result<Vec<_>>>()?;
            if Conversion::required(ring[0], view.next_scale())? {
                require(
                    rings.len() == 1 && count == 1,
                    "conversion requires one renewal input and output",
                )?;
                reduction = Some(view.next_scale().ratio());
            }
            rows.push(candidates);
        }
        Ok(Self { rows, reduction })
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

    fn targets(outputs: &[Output], fee: u64) -> Result<[Debit; 2]> {
        Output::check_split_markers(outputs)?;
        let mut sum = Binding::public(fee);
        for output in outputs {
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
    let plan = Plan::new(view, rings, outputs.len())?;
    require(
        openings.len() == outputs.len() && spends.len() == rings.len(),
        "wrong compact openings",
    )?;
    let mut blind = Zeroizing::new(Fr::zero());
    let mut values = Zeroizing::new(Vec::new());
    let split = Output::is_split(outputs);
    for (i, (out, &(value, mask))) in outputs.iter_mut().zip(openings).enumerate() {
        require(
            (1..=CAPACITY).contains(&value),
            "payment outside credit range",
        )?;
        out.first_split = i == 0 && split;
        let b = audit_mask(mask);
        *blind += b;
        values.push((value - 1, b));
    }
    let mut targets = Plan::targets(outputs, fee)?;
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
        keys(1)?.prove(&mut out, &[(remainder, mask)], ratio.before - 1, rng)?;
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
    keys(values.len())?.prove(&mut out, &values, CREDIT_MAX_OFFSET, rng)?;
    packed::pack(&out)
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
            Projection::Current
                | Projection::Registration(_)
                | Projection::Member(_)
                | Projection::Solo(_)
        ) && tx.actions().all(|a| matches!(a, Action::Ordinary)),
        "wrong compact transfer mode",
    )?;
    let rings = tx.rings().copied().collect::<Vec<_>>();
    tx.projection.check_rings(view, &rings)?;
    if matches!(tx.projection, Projection::Member(_) | Projection::Solo(_)) {
        require(
            tx.outputs()
                .iter()
                .all(|o| o.terms().is_none() && o.invoice.is_none()),
            "invalid renewal destination",
        )?;
    }
    let plan = Plan::new(view, &rings, tx.outputs().len())?;
    let mut targets = Plan::targets(tx.outputs(), tx.fee())?;
    let raw =
        packed::Layout::payment(rings.len(), tx.outputs().len(), plan.reduction)?.unpack(proof)?;
    let mut r = Reader::new(&raw);
    if let Some(ratio) = plan.reduction {
        let prior = Binding::decode(&mut r)?;
        let remainder = prior * Fr::from(ratio.kept) - targets[1].original * Fr::from(ratio.before);
        keys(1)?.verify(&mut r, &[remainder], ratio.before - 1)?;
        targets[1].original = prior;
    }
    let links = plan.links(&tx.serials().collect::<Vec<_>>(), &targets)?;
    if links.len() == 1 {
        links[0].read_twin(&mut r)?;
    } else {
        links[0].read_total(&links[1], &mut r)?;
    }
    let credits = tx
        .outputs()
        .iter()
        .map(|o| {
            let raw = *o.binding.as_deref().ok_or(Error("unbound credit"))?;
            Ok(raw - Binding::public(1))
        })
        .collect::<Result<Vec<_>>>()?;
    keys(credits.len())?.verify(&mut r, &credits, CREDIT_MAX_OFFSET)?;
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

// Both parties can open the same lock. Send only the difference of the
// normalized masks multiplied by the range proof's fresh public point.
pub(in crate::transaction) fn settle_swap(
    spend: &Spend,
    outputs: &[Output],
    openings: &[(u64, Scalar)],
    rng: &mut impl CryptoRngCore,
) -> Result<FundingProof> {
    let ([output], &[(value, mask)]) = (outputs, openings) else {
        return Err(Error("one swap credit required"));
    };
    require(
        value <= CAPACITY
            && !output.first_split
            && output.terms().is_none()
            && output.invoice.is_none(),
        "invalid swap credit",
    )?;
    let mut wire = Vec::new();
    let blind = audit_mask(mask);
    let multiplier = keys(1)?.prove(&mut wire, &[(value, blind)], CAPACITY, rng)?;
    (multiplier * (audit_mask(spend.opening.mask) - blind)).encode(&mut wire);
    packed::pack(&wire)
}

fn verify_swap(
    view: &impl View,
    lock: OutputId,
    tx: &Transaction,
    proof: &FundingProof,
) -> Result<()> {
    let locked = view
        .retained_output(lock)
        .filter(|o| o.terms().is_some() && !o.first_split)
        .and_then(|o| o.binding.as_deref())
        .ok_or(Error("missing swap lock binding"))?;
    let output = swap_credit(tx)?;
    let raw = packed::Layout::swap()?.unpack(proof)?;
    let mut reader = Reader::new(&raw);
    let multiplier = keys(1)?.verify(&mut reader, &[output], CAPACITY)?;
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
        !output.first_split && output.terms().is_none() && output.invoice.is_none(),
        "invalid swap credit",
    )?;
    output
        .binding
        .as_deref()
        .copied()
        .ok_or(Error("missing swap credit binding"))
}

#[test]
fn ordinary_range_includes_one_atom_and_the_strand_ceiling() -> Result<()> {
    // Test the endpoints of the independent range check, without assuming
    // that a single transaction could fund both credits together.
    let mut rng = rand_core::OsRng;
    let values = [1, CAPACITY].map(|v| (v, super::scalar(&mut rng)));
    let offsets = values.map(|(v, mask)| (v - 1, mask));
    let credits = values
        .map(|(v, mask)| Binding::public(v) + Binding::hidden([mask; 2]) - Binding::public(1));
    let mut proof = Vec::new();
    keys(offsets.len())?.prove(&mut proof, &offsets, CREDIT_MAX_OFFSET, &mut rng)?;
    let mut layout = packed::Layout::default();
    range_layout(&mut layout, credits.len(), CREDIT_MAX_OFFSET)?;
    let restored = layout.unpack(&packed::pack(&proof)?)?;
    assert_eq!(restored, proof);
    let mut reader = Reader::new(&restored);
    keys(credits.len())?.verify(&mut reader, &credits, CREDIT_MAX_OFFSET)?;
    assert_eq!(reader.remaining(), 0);
    Ok(())
}

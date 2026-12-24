//! Shared amount bindings, mandatory compact credit proofs and the
//! independent detached check for an individual payment.
use super::*;
use crate::ledger::Ledger;
use crate::output::{Account, Address};
use crate::protocol::{FIRST_PAYMENT_INDEX, previous_period};
use std::ops::{Add, Mul, Sub};
use std::sync::{Arc, LazyLock};

#[cfg(test)]
mod benchmark;
pub(crate) mod compact;
mod link;
pub(crate) mod serial;
use serial::Serial;

static PARAMS: LazyLock<Parameters> = LazyLock::new(|| {
    Parameters::from_bytes(include_bytes!("funding.bin")).expect("checked funding parameters")
});

// At most three independent ranges and one ring link per input, plus
// two output ranges. No attachment bytes enter the block weight.
pub const MAX_PROOF_BYTES: usize = 1_200_000;
type Mask = [Fr; 2];

fn mask_of(mask: Scalar) -> Mask {
    let [_, x, y] = *masks(mask);
    [x, y]
}

fn fresh(rng: &mut impl CryptoRngCore) -> Mask {
    [scalar(rng), scalar(rng)]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Binding([G1; 2]);

impl Encode for Binding {
    fn encode(&self, out: &mut Vec<u8>) {
        write(&self.0, out)
    }
}
impl Decode for Binding {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(read_array(input)?))
    }
}

impl Add for Binding {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + rhs.0[i]))
    }
}
impl Sub for Binding {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - rhs.0[i]))
    }
}
impl Mul<Fr> for Binding {
    type Output = Self;
    fn mul(self, rhs: Fr) -> Self {
        Self(self.0.map(|p| p * rhs))
    }
}

impl Binding {
    const fn new(points: [G1; 2]) -> Self {
        Self(points)
    }
    fn public(value: u64) -> Self {
        Self([G1::identity(), G1::generator() * Fr::from(value)])
    }

    // The top two coefficients of the monic left column give (1,b).
    // Both mask columns vanish under (X,Y) -> Y - b X.
    fn hidden(mask: Mask) -> Self {
        let left = &PARAMS.range.left;
        Self(std::array::from_fn(|i| {
            let row = left.row(factors::LARGE - i);
            row[0] * mask[0] + row[1] * mask[1]
        }))
    }
    pub(crate) fn opening(value: u64, mask: Scalar) -> Self {
        Self::public(value) + Self::hidden(mask_of(mask))
    }

    fn source(chain: &Ledger, id: OutputId) -> Result<Self> {
        let output = chain
            .output(id)
            .ok_or(Error("missing funding ring output"))?;
        if id.index < FIRST_PAYMENT_INDEX {
            let master = chain.master(id.height).ok_or(Error("missing reward"))?;
            let value = master
                .reward_amount(id.index)
                .ok_or(Error("missing reward slot"))?;
            return Ok(Self::public(value));
        }
        output
            .binding
            .as_deref()
            .copied()
            .ok_or(Error("missing amount binding"))
    }
}

#[derive(Clone)]
pub struct FundingInvoice {
    address: Address,
    nonce: Hash,
}

impl FundingInvoice {
    pub(crate) fn new(owner: &Account, rng: &mut impl CryptoRngCore) -> Self {
        let mut nonce = [0; 32];
        rng.fill_bytes(&mut nonce);
        Self {
            address: owner.invoice_account(nonce).address(),
            nonce,
        }
    }
}

impl Encode for FundingInvoice {
    fn encode(&self, out: &mut Vec<u8>) {
        self.address.encode(out);
        self.nonce.encode(out);
    }
}
impl Decode for FundingInvoice {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            address: Address::decode(input)?,
            nonce: input.array()?,
        })
    }
}

#[derive(Clone)]
pub struct FundingProof(Arc<[u8]>);

impl FundingProof {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        require(
            (1..=MAX_PROOF_BYTES).contains(&bytes.len()),
            "invalid funding proof length",
        )?;
        Ok(Self(bytes.into()))
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    fn nonce(&self) -> Hash {
        hash(b"funding/attachment/v3", &[&self.0])
    }
}

fn prove_range(
    value: u64,
    limit: u64,
    mask: Mask,
    out: &mut Vec<u8>,
    rng: &mut impl CryptoRngCore,
) -> Result<Binding> {
    require(value <= limit, "funding amount outside range")?;
    let proof = PackedRange::prove_left(&PARAMS.range, Domain::new(limit), value, mask, rng);
    proof.encode(out);
    Ok(Binding::new(proof.left_amount(limit)))
}

fn read_range(input: &mut Reader<'_>, limit: u64) -> Result<Binding> {
    let domain = Domain::new(limit);
    let proof = PackedRange::read(input, domain)?;
    proof.verify(&PARAMS.range, domain)?;
    Ok(Binding::new(proof.left_amount(limit)))
}

// A debit represents the original amount. If the ring touches the previous
// period, separately hide its old contribution (zero for a current source).
struct Debit {
    original: Binding,
    prior: Option<Binding>,
    moved: Binding,
}

impl Debit {
    fn effective(&self) -> Binding {
        self.original - self.prior.unwrap_or_else(|| Binding::public(0)) + self.moved
    }

    fn read(input: &mut Reader<'_>, ids: &References, context: &Context) -> Result<Self> {
        let original = if public_ring(ids) {
            Binding::decode(input)?
        } else {
            read_range(input, u64::MAX)?
        };
        if previous_period(ids[0].height) == context.boundary {
            return Ok(Self {
                original,
                prior: None,
                moved: Binding::public(0),
            });
        }
        let prior = Binding::decode(input)?;
        let moved = if context.scale.shortfall() == 0 {
            prior
        } else {
            let ratio = context.scale.ratio();
            let rounded = read_range(input, u64::MAX)?;
            let remainder = read_range(input, ratio.before - 1)?;
            require(
                prior * Fr::from(ratio.kept) - rounded * Fr::from(ratio.before) == remainder,
                "incorrect funding conversion",
            )?;
            rounded
        };
        Ok(Self {
            original,
            prior: Some(prior),
            moved,
        })
    }
}

#[derive(zeroize::ZeroizeOnDrop)]
struct DebitMasks {
    original: Mask,
    prior: Mask,
    moved: Mask,
}

fn public_ring(ids: &References) -> bool {
    ids.iter().all(|id| id.index < FIRST_PAYMENT_INDEX)
}

struct Context {
    scale: DecimalScale,
    boundary: u64,
}

impl Context {
    fn debit(
        &self,
        ids: &References,
        source: &Spend,
        out: &mut Vec<u8>,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Debit, DebitMasks)> {
        let value = source.opening.amount;
        let mut masks = DebitMasks {
            original: fresh(rng),
            prior: [Fr::zero(); 2],
            moved: [Fr::zero(); 2],
        };
        let original = if public_ring(ids) {
            let binding = Binding::public(value) + Binding::hidden(masks.original);
            binding.encode(out);
            binding
        } else {
            prove_range(value, u64::MAX, masks.original, out, rng)?
        };
        if previous_period(ids[0].height) == self.boundary {
            return Ok((
                Debit {
                    original,
                    prior: None,
                    moved: Binding::public(0),
                },
                masks,
            ));
        }
        let previous = if previous_period(source.id.height) != self.boundary {
            value
        } else {
            0
        };
        masks.prior = fresh(rng);
        let prior = Binding::public(previous) + Binding::hidden(masks.prior);
        prior.encode(out);
        let moved = if self.scale.shortfall() == 0 {
            masks.moved = masks.prior;
            prior
        } else {
            let ratio = self.scale.ratio();
            let (rounded, remainder) = ratio.divide(previous);
            masks.moved = fresh(rng);
            let rounded = prove_range(rounded, u64::MAX, masks.moved, out, rng)?;
            let rem_mask = std::array::from_fn(|i| {
                masks.prior[i] * Fr::from(ratio.kept) - masks.moved[i] * Fr::from(ratio.before)
            });
            prove_range(remainder, ratio.before - 1, rem_mask, out, rng)?;
            rounded
        };
        Ok((
            Debit {
                original,
                prior: Some(prior),
                moved,
            },
            masks,
        ))
    }
}

// One output inherits its range from a single bounded input if no fee is
// deducted. Equal bootstrap rewards also fix the amount left for change.
fn limits(rings: &[References], count: usize, fee: u64) -> Result<[Option<u64>; 2]> {
    require(
        (1..=2).contains(&count),
        "expected one or two funded outputs",
    )?;
    if rings.len() == 1 {
        if rings[0].iter().all(|id| {
            id.height <= crate::protocol::BOOTSTRAP_HEIGHTS && id.index < FIRST_PAYMENT_INDEX
        }) {
            let budget = MINER_SHARE
                .checked_sub(fee)
                .ok_or(Error("fee exceeds reward"))?;
            return Ok([(count == 2).then_some(budget), None]);
        }
        if count == 1 && fee == 0 {
            return Ok([None, None]);
        }
    }
    Ok([Some(u64::MAX); 2])
}

impl FundingProof {
    // This checks the extra. Callers must also require base validation
    // before recording any result or forwarding the payment.
    pub(crate) fn verify(&self, chain: &Ledger, tx: &Transaction) -> Result<()> {
        require(
            tx.core.proofs.len() == 1 && tx.core.proofs[0].nonce == self.nonce(),
            "different funding attachment",
        )?;
        require(
            tx.core.inputs.iter().all(|i| i.action.lock().is_none())
                && tx.outputs().iter().all(|o| o.terms().is_none()),
            "unsupported funding action",
        )?;
        let rings: Vec<_> = tx.rings().copied().collect();
        let layout = limits(&rings, tx.outputs().len(), tx.fee())?;
        let context = Context {
            scale: tx.scale(),
            boundary: tx.expiry_boundary(),
        };
        let mut reader = Reader::new(&self.0);
        let mut balance = Binding::public(0) - Binding::public(tx.fee());
        let mut prior = Binding::public(0) - Binding::public(tx.migration());
        for item in &tx.core.inputs {
            let debit = Debit::read(&mut reader, &item.ids, &context)?;
            let serial = item.serial.ok_or(Error("missing funding serial"))?;
            let ring = link::RingLink::new(chain, &context, &item.ids, serial, &debit)?;
            ring.verify(&mut reader)?;
            balance = balance + debit.effective();
            prior = prior + debit.moved;
        }
        for (output, limit) in tx.outputs().iter().zip(layout) {
            let credit = output
                .binding
                .as_deref()
                .copied()
                .ok_or(Error("unbound credit"))?;
            if let Some(limit) = limit {
                require(
                    read_range(&mut reader, limit)? == credit,
                    "wrong bound output",
                )?;
            }
            balance = balance - credit;
        }
        require(
            balance == Binding::hidden(read_array(&mut reader)?),
            "funding amount mismatch",
        )?;
        require(
            prior
                == if context.boundary == 0 {
                    Binding::public(0)
                } else {
                    Binding::hidden(read_array(&mut reader)?)
                },
            "funding migration mismatch",
        )?;
        require(reader.remaining() == 0, "trailing funding bytes")?;
        Ok(())
    }
}

fn prove(
    chain: &Ledger,
    spends: &[Spend],
    rings: &[References],
    openings: &[(u64, Scalar)],
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<FundingProof> {
    let context = Context {
        scale: chain.next_scale(),
        boundary: previous_period(chain.next_height()),
    };
    let mut wire = Vec::new();
    let mut total = Zeroizing::new([Fr::zero(); 2]);
    let mut prior = Zeroizing::new([Fr::zero(); 2]);
    for (spend, ids) in spends.iter().zip(rings) {
        let (debit, masks) = context.debit(ids, spend, &mut wire, rng)?;
        let serial = Serial::new(spend.opening.debit)?;
        let ring = link::RingLink::new(chain, &context, ids, serial, &debit)?;
        let slot = ids
            .binary_search(&spend.id)
            .map_err(|_| Error("missing funding source"))?;
        ring.prove(slot, &spend.opening, &masks, &mut wire, rng)?;
        for j in 0..2 {
            total[j] += masks.original[j] - masks.prior[j] + masks.moved[j];
            prior[j] += masks.moved[j];
        }
    }
    let layout = limits(rings, openings.len(), fee)?;
    for (&(value, mask), limit) in openings.iter().zip(layout) {
        let masks = [compact::audit_mask(mask); 2];
        if let Some(limit) = limit {
            prove_range(value, limit, masks, &mut wire, rng)?;
        }
        for j in 0..2 {
            total[j] -= masks[j];
        }
    }
    write(&*total, &mut wire);
    if context.boundary != 0 {
        write(&*prior, &mut wire);
    }
    FundingProof::from_bytes(&wire)
}

pub(crate) enum Target {
    Address(Address),
    Invoice(FundingInvoice),
}

pub(crate) fn pay(
    chain: &Ledger,
    spends: &[Spend],
    mut targets: Vec<(Target, u64)>,
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<(Transaction, FundingProof)> {
    require(
        (1..=MAX_INPUTS).contains(&spends.len()),
        "invalid funding input count",
    )?;
    let scale = chain.next_scale();
    let units = spends
        .iter()
        .try_fold(0u128, |sum, s| s.units(scale).map(|v| sum + u128::from(v)))?;
    require(
        targets.iter().map(|t| u128::from(t.1)).sum::<u128>() + u128::from(fee) == units,
        "unbalanced funded payment",
    )?;
    let real: Vec<_> = spends.iter().map(|s| s.id).collect();
    let rings = select::rings_with(
        &chain.decoys(),
        &real,
        chain.next_height(),
        chain.next_payment_age(),
        rng,
    )?;
    let mut outputs = Vec::new();
    let mut openings = Zeroizing::new(Vec::new());
    targets.shuffle(rng);
    for (target, value) in targets {
        let (output, mask) = match target {
            Target::Address(address) => {
                Payment::ordinary(address, value).seal(chain.strand(), scale, rng)?
            }
            Target::Invoice(invoice) => {
                let (delivery, mask) =
                    InvoiceOutput::create(invoice.address, chain.strand(), value, false, rng)?;
                (
                    Output::from_invoice(
                        delivery,
                        invoice.address,
                        invoice.nonce,
                        scale,
                        value,
                        mask,
                    ),
                    mask,
                )
            }
        };
        outputs.push(output);
        openings.push((value, mask));
    }
    let extra = prove(chain, spends, &rings, &openings, fee, rng)?;
    let tx = finish(
        chain,
        spends,
        &rings,
        outputs,
        openings,
        Mode::Payment(extra.nonce()),
        fee,
        rng,
    )?;
    Ok((tx, extra))
}

// Exercise the monetary verifier directly. These mutations leave the
// attachment and its digest untouched and skip all authorization checks.
#[cfg(test)]
pub(crate) fn check_exact_transfer(chain: &Ledger, tx: &Transaction, proof: &FundingProof) {
    assert_eq!(tx.outputs().len(), 1);
    let mut changed = tx.clone();
    changed.auth.clear();
    proof.verify(chain, &changed).unwrap();
    let credit = changed.core.outputs[0].binding.as_deref_mut().unwrap();
    *credit = *credit + Binding::public(1);
    assert_eq!(
        proof.verify(chain, &changed),
        Err(Error("funding amount mismatch"))
    );
    let mut changed = tx.clone();
    changed.core.fee += 1;
    assert!(proof.verify(chain, &changed).is_err());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HISTORY_LIMIT, RETAIN};
    use rand_core::OsRng;

    #[test]
    fn normal_receipts_check_both_encodings() {
        let owner = Account::generate(&mut OsRng);
        let strand = Strand::new(1).unwrap();
        let scale = DecimalScale::default();
        let (output, mask) = Payment::ordinary(owner.address(), 42)
            .seal(strand, scale, &mut OsRng)
            .unwrap();
        let mut bytes = Vec::new();
        output.write_payment(&mut bytes);
        assert_eq!(bytes.len(), 325);
        let mut copy = Output::read_payment(&mut Reader::new(&bytes), scale).unwrap();
        assert_eq!(
            copy.open(&owner, strand, Role::Ordinary).unwrap().amount,
            42
        );
        let key = copy.debit.take().unwrap();
        copy.debit = Some(Box::new(*key + G1::generator()));
        assert!(copy.open(&owner, strand, Role::Ordinary).is_none());
        copy.debit = Some(key);
        copy.binding = Some(Box::new(Binding::opening(43, mask)));
        assert!(copy.open(&owner, strand, Role::Ordinary).is_none());
        let mut bad = bytes.clone();
        bad[180] = 0;
        assert!(Output::read_payment(&mut Reader::new(&bad), scale).is_err());
        bad[180] = 8;
        bad[181..].fill(0xff);
        assert!(Output::read_payment(&mut Reader::new(&bad), scale).is_err());
        assert!(Output::read_payment(&mut Reader::new(&bytes[..bytes.len() - 1]), scale).is_err());
    }

    #[test]
    fn old_amount_rounding_is_bound_without_the_ordinary_commitment() {
        let scale = DecimalScale::at_height(HISTORY_LIMIT + 1).with_shortfall(100);
        let context = Context {
            scale,
            boundary: HISTORY_LIMIT,
        };
        let ids = std::array::from_fn(|i| OutputId {
            height: RETAIN + 1 + i as u64,
            index: FIRST_PAYMENT_INDEX,
        });
        let spend = Spend {
            id: ids[1],
            action: Action::Ordinary,
            opening: Opening {
                amount: 1000,
                debit: nonzero(&mut OsRng),
                mask: random(&mut OsRng),
                secret: random(&mut OsRng),
            },
        };
        let mut bytes = Vec::new();
        let (debit, masks) = context.debit(&ids, &spend, &mut bytes, &mut OsRng).unwrap();
        let mut input = Reader::new(&bytes);
        let copy = Debit::read(&mut input, &ids, &context).unwrap();
        assert_eq!(input.remaining(), 0);
        assert!(copy.effective() == debit.effective());
        assert!(copy.moved == Binding::public(999) + Binding::hidden(masks.moved));
        let net = std::array::from_fn(|i| masks.original[i] - masks.prior[i] + masks.moved[i]);
        assert!(copy.effective() == Binding::hidden(net) + Binding::public(999));
        assert!(copy.effective() != Binding::hidden(net) + Binding::public(1000));
    }
}

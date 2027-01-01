//! Validators need no pool openings. Check the signed payments and
//! bound the sums that could exceed a cap.
use super::proposal::Solo;
use super::*;
use crate::{output::Address, protocol::References, transaction::Spend};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Bounds {
    pub opening_low: u64,
    pub opening_high: u64,
    pub moved_low: u64,
    pub moved_high: u64,
}

impl Bounds {
    pub fn start(opening: u64) -> Self {
        Self {
            opening_low: opening,
            opening_high: opening,
            moved_low: 0,
            moved_high: 0,
        }
    }

    pub fn valid(self) -> bool {
        self.opening_low <= self.opening_high
            && self.opening_high <= RETAINED_LIMIT
            && self.moved_low <= self.moved_high
            && self.moved_high <= self.opening_high
    }

    /// The same budget for every sender, before accounting for concurrent
    /// bids and new ZeroSync awards. No private amount enters the choice.
    pub fn budget(self, cal: Calendar) -> u64 {
        let h = next_height(cal.tip);
        let due = (RETAIN - (h - 1) % RETAIN) * subsidy(h);
        RETAINED_LIMIT.saturating_sub(cal.issued + self.moved_high + due)
    }

    /// A valid source with a unique, funded debit is essential here.
    /// Within a period stock is A + I, not the sum of two independent
    /// worst cases for A - M and I + M. Distinct debits also give M <= A.
    pub fn advance(self, cal: Calendar, entry: &Entry, low: u64, high: u64) -> Result<Self> {
        require(
            self.valid() && low <= high && high <= CAPACITY,
            "invalid debit bounds",
        )?;
        require(
            (entry.solos == 0 && high == 0 && entry.solo_fees == 0)
                || (entry.solos > 0
                    && u128::from(low) >= u128::from(entry.solo_fees) + u128::from(entry.solos)),
            "impossible debit bounds",
        )?;
        let plan = cal.plan(entry)?;
        require(
            self.opening_high + cal.issued <= plan.stock_limit,
            "unproved mining reserve",
        )?;
        let min = self.moved_low + low;
        let max = (self.moved_high + high).min(self.opening_high);
        require(min <= max, "impossible cumulative debit")?;
        let issued = cal.issued + plan.issue;
        require(issued + max <= plan.limit, "unproved retention headroom")?;
        let opening_low = self.opening_low.max(min);
        require(
            entry.ordinary_fees <= cal.issued + self.moved_high,
            "impossible payment fees",
        )?;
        if plan.seal {
            return Ok(Self {
                opening_low: issued + min - plan.reduction,
                opening_high: issued + max - plan.reduction,
                moved_low: 0,
                moved_high: 0,
            });
        }
        Ok(Self {
            opening_low,
            opening_high: self.opening_high,
            moved_low: min,
            moved_high: max,
        })
    }

    /// Sharp independent monetary check on the whole public rectangle.
    /// This does not establish that the real debits belong to the box.
    pub fn universal(self, cal: Calendar, entry: &Entry, low: u64, high: u64) -> bool {
        (high == 0 || self.moved_high + high <= self.opening_low)
            && u128::from(entry.ordinary_fees) + u128::from(entry.solo_fees)
                <= u128::from(cal.issued) + u128::from(self.moved_low) + u128::from(low)
    }

    pub fn check(
        self,
        cal: Calendar,
        public: &Prepared,
        proofs: &[Option<LimitProof>],
    ) -> Result<(Self, bool)> {
        require(
            public.rows.len() == proofs.len(),
            "wrong number of renewal constraints",
        )?;
        let mut low = 0u64;
        let mut high = 0u64;
        for (row, proof) in public.rows.iter().zip(proofs) {
            let upper = match proof {
                Some(bound) => {
                    bound.verify(row)?;
                    bound.upper.min(row.ceiling)
                }
                None => row.ceiling,
            };
            // Only a feasible sum can be clipped by the stock cap.
            low = low
                .checked_add(row.fee + 1)
                .ok_or(Error("minimum debit overflow"))?;
            high = CAPACITY.min(high + upper);
        }
        let high = high.min(public.joint_ceiling);
        let next = self.advance(cal, &public.entry, low, high)?;
        Ok((next, self.universal(cal, &public.entry, low, high)))
    }
}

impl Encode for Bounds {
    fn encode(&self, out: &mut Vec<u8>) {
        for n in [
            self.opening_low,
            self.opening_high,
            self.moved_low,
            self.moved_high,
        ] {
            n.encode(out);
        }
    }
}

impl Decode for Bounds {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let value = Self {
            opening_low: u64::decode(input)?,
            opening_high: u64::decode(input)?,
            moved_low: u64::decode(input)?,
            moved_high: u64::decode(input)?,
        };
        require(value.valid(), "invalid public envelope")?;
        Ok(value)
    }
}

/// A detachable statement about an already signed solo. The master
/// contains the proof, never the gross value, its mask or a decryption key.
#[derive(Clone)]
pub(super) struct LimitProof {
    pub upper: u64,
    pub proof: RangeProof,
}

fn shift(tx_id: Hash, upper: u64, index: u8) -> Scalar {
    challenge(
        b"research/master/solo-bounds/1",
        &[&tx_id, &upper.bytes(), &[index]],
    )
}

impl LimitProof {
    fn prove(
        tx: &Transaction,
        upper: u64,
        gross: u64,
        mask: Scalar,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(
            tx.is_renewal() && tx.fee() < gross && gross <= upper && upper <= CAPACITY,
            "solo outside offered limit",
        )?;
        let id = tx.id();
        let openings = Zeroizing::new([
            (gross - tx.fee() - 1, mask + shift(id, upper, 0)),
            (upper - gross, shift(id, upper, 1) - mask),
        ]);
        Ok(Self {
            upper,
            proof: RangeProof::prove(&openings[..], rng)?,
        })
    }

    pub fn verify(&self, row: &Solo) -> Result<()> {
        require(
            row.fee < self.upper && self.upper <= CAPACITY,
            "invalid solo limit",
        )?;
        let offset = |i| G * shift(row.tx_id, self.upper, i);
        self.proof.verify(&[
            row.gross - Point::public(row.fee + 1) + offset(0),
            Point::public(self.upper) - row.gross + offset(1),
        ])
    }
}

impl Encode for LimitProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.upper.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for LimitProof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            upper: u64::decode(input)?,
            proof: RangeProof::decode(input)?,
        })
    }
}

/// A single submission. When no proof is needed this is byte-for-byte
/// the usual transaction. The wallet sends no private opening.
pub(super) struct Submission {
    pub tx: Transaction,
    pub bound: Option<LimitProof>,
}

impl Encode for Submission {
    fn encode(&self, out: &mut Vec<u8>) {
        self.tx.encode(out);
        if let Some(proof) = &self.bound {
            proof.encode(out);
        }
    }
}

impl Decode for Submission {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let tx = Transaction::decode(r)?;
        require(tx.is_renewal(), "only renewal bundles")?;
        let bound = if r.remaining() == 0 {
            None
        } else {
            Some(LimitProof::decode(r)?)
        };
        Ok(Self { tx, bound })
    }
}

/// Exactly one wallet call. No last-minute contact with the miner,
/// earlier payers, or recipient. Budgets come from the public parent.
pub(super) fn send(
    parent: &PublicState,
    view: &impl View,
    spend: Spend,
    ring: References,
    recipient: Address,
    fee: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Submission> {
    send_with_classes(parent, view, spend, ring, recipient, fee, 1, rng)
}

/// Optional comparison. A second sender with the minimum renewal fee
/// can pay for any of max(0, room - gross - 2) different gross values.
/// Group consecutive counts as evenly as possible. Choosing more than
/// one class discloses an amount range. The default uses exactly one.
pub(super) fn ceiling(room: u64, gross: u64, classes: u64) -> Result<u64> {
    let minimum = crate::transaction::RENEWAL_FEE + 1;
    require(
        classes > 0 && minimum <= gross && gross <= room && room <= CAPACITY,
        "invalid headroom offer",
    )?;
    let choices = (room + 1).saturating_sub(gross + minimum);
    let n = 1 + (room + 1).saturating_sub(2 * minimum);
    let t = n.min(classes);
    let q = n / t;
    let pivot = (t - n % t) * q;
    let floor = if choices < pivot {
        choices / q * q
    } else {
        pivot + (choices - pivot) / (q + 1) * (q + 1)
    };
    Ok(if floor == 0 {
        room
    } else {
        room + 1 - minimum - floor
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn send_with_classes(
    parent: &PublicState,
    view: &impl View,
    spend: Spend,
    ring: References,
    recipient: Address,
    fee: u64,
    classes: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Submission> {
    require(
        parent.strand == view.strand()
            && parent.anchor == view.period_anchor()
            && next_height(parent.cal.tip) == view.next_height()
            && parent.cal.scale() == view.next_scale(),
        "wallet on wrong branch",
    )?;
    let bounds = parent.limits;
    let room = bounds.budget(parent.cal);
    let (tx, opening) = crate::transaction::sign_renewal(
        view,
        spend,
        ring,
        recipient,
        fee,
        crate::transaction::WorkLevel::default(),
        rng,
    )?;
    let (gross, mask) = &*opening;
    require(*gross <= CAPACITY, "invalid renewal value")?;
    let automatic = (bounds.opening_high - bounds.moved_high).min(tx.private_reserve(view)?);
    let proof = if automatic <= room {
        None
    } else {
        let upper = ceiling(room, *gross, classes)?;
        Some(LimitProof::prove(&tx, upper, *gross, *mask, rng)?)
    };
    Ok(Submission { tx, bound: proof })
}

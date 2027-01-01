//! Signed monetary section and replayable state. The original constraint
//! tags are kept so existing one-Send certificates and snapshots still decode.
use super::accounting::Hold;
use super::*;
use std::collections::VecDeque;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PublicState {
    pub strand: Strand,
    pub id: Hash,
    pub anchor: Hash,
    pub cal: Calendar,
    pub book: Book<Point>,
    pub limits: Bounds,
}

impl PublicState {
    pub fn genesis(strand: Strand) -> Self {
        let id = crate::ledger::Ledger::genesis(strand);
        Self {
            strand,
            id,
            anchor: id,
            cal: Calendar::start(),
            book: Book::empty(),
            limits: Bounds::start(0),
        }
    }

    pub fn digest(&self) -> Hash {
        hash(b"research/master/state/1", &[&self.bytes()])
    }

    /// The digest must come from an already authenticated local state.
    /// The snapshot itself is not evidence that the chain was valid.
    pub fn restore(pin: Hash, snapshot: &[u8]) -> Result<Self> {
        require(
            hash(b"research/master/state/1", &[snapshot]) == pin,
            "untrusted snapshot",
        )?;
        let mut r = Reader::new(snapshot);
        let strand = Strand::decode(&mut r)?;
        let id = r.array()?;
        let anchor = r.array()?;
        let cal = Calendar {
            tip: u64::decode(&mut r)?,
            issued: u64::decode(&mut r)?,
            active: flag(&mut r)?,
            shortfall: u64::decode(&mut r)?,
            ages: SpendAges {
                payment: u64::decode(&mut r)?,
                reward: u64::decode(&mut r)?,
            },
        };
        require(
            cal.tip <= MAX_HEIGHT
                && cal.issued <= CAPACITY
                && cal.ages.valid()
                && cal.shortfall <= crate::amount::RESERVE
                && (cal.shortfall == 0 || cal.tip >= 2 * RETAIN),
            "invalid calendar",
        )?;
        require(flag(&mut r)?, "missing public bounds")?;
        let limits = Bounds::decode(&mut r)?;
        let prior = point(&mut r)?;
        let current = point(&mut r)?;
        let mut holds = VecDeque::new();
        let count = u8::decode(&mut r)?;
        require(u64::from(count) < REWARD_AGE, "oversize hold list")?;
        for _ in 0..count {
            let height = u64::decode(&mut r)?;
            let rewards = Rewards::decode(&mut r)?;
            let has_solos = flag(&mut r)?;
            let solo_net = if has_solos {
                point(&mut r)?
            } else {
                Point::IDENTITY
            };
            holds.push_back(Hold {
                height,
                rewards,
                solo_net,
                has_solos,
            });
        }
        require(r.remaining() == 0, "trailing snapshot data")?;
        Ok(Self {
            strand,
            id,
            anchor,
            cal,
            book: Book {
                prior,
                current,
                holds,
            },
            limits,
        })
    }
}

fn flag(r: &mut Reader<'_>) -> Result<bool> {
    match u8::decode(r)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error("noncanonical flag")),
    }
}

fn point(r: &mut Reader<'_>) -> Result<Point> {
    let value = r.array()?;
    // The initial balance really is zero with mask zero. Public keys
    // and transmitted range-proof points use the original strict decoder.
    if value == Point::IDENTITY.compress() {
        Ok(Point::IDENTITY)
    } else {
        Point::decompress(value)
    }
}

impl Encode for PublicState {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        self.id.encode(out);
        self.anchor.encode(out);
        self.cal.tip.encode(out);
        self.cal.issued.encode(out);
        out.push(self.cal.active.into());
        self.cal.shortfall.encode(out);
        self.cal.ages.payment.encode(out);
        self.cal.ages.reward.encode(out);
        out.push(1);
        self.limits.encode(out);
        self.book.prior.encode(out);
        self.book.current.encode(out);
        out.push(self.book.holds.len() as u8);
        for row in &self.book.holds {
            row.height.encode(out);
            row.rewards.encode(out);
            out.push(row.has_solos.into());
            if row.has_solos {
                row.solo_net.encode(out);
            }
        }
    }
}

#[derive(Clone)]
struct Constraints(Vec<Option<LimitProof>>);

#[derive(Clone)]
pub(super) struct Certificate {
    pub rewards: Rewards,
    constraints: Constraints,
    signature: Proof,
}

impl Constraints {
    fn message(&self, public: &Prepared) -> Hash {
        hash(
            b"research/master/signed/1",
            &[
                &public.context,
                &public.entry.rewards.bytes(),
                &self.bytes(),
            ],
        )
    }

    fn sign(
        self,
        public: &Prepared,
        solution: Solution,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Certificate> {
        let signature = public.sign(&self.message(public), solution, rng)?;
        Ok(Certificate {
            rewards: public.entry.rewards,
            constraints: self,
            signature,
        })
    }
}

impl Encode for Constraints {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(0);
        (self.0.len() as u32).encode(out);
        for row in &self.0 {
            out.push(row.is_some().into());
            if let Some(proof) = row {
                proof.encode(out);
            }
        }
    }
}

impl Decode for Constraints {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        require(u8::decode(r)? == 0, "unknown monetary proof")?;
        let count = u32::decode(r)? as usize;
        require(
            count <= u16::MAX as usize && count <= r.remaining(),
            "oversized proof list",
        )?;
        let mut rows = Vec::new();
        for _ in 0..count {
            rows.push(if flag(r)? {
                Some(LimitProof::decode(r)?)
            } else {
                None
            });
        }
        Ok(Self(rows))
    }
}

impl Encode for Certificate {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"ZP01");
        self.rewards.encode(out);
        self.constraints.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Certificate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        require(r.take(4)? == b"ZP01", "wrong monetary proof version")?;
        Ok(Self {
            rewards: Rewards::decode(r)?,
            constraints: Constraints::decode(r)?,
            signature: Proof::decode(r)?,
        })
    }
}

impl Certificate {
    /// Anyone with public data can package these constraints. Only the
    /// miner holding the ticket key signs the final section.
    pub fn constrained(
        parent: &PublicState,
        public: &Prepared,
        rows: Vec<Option<LimitProof>>,
        solution: Solution,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(
            public.parent == parent.digest() && rows.len() <= u16::MAX as usize,
            "wrong constrained parent or length",
        )?;
        parent.limits.check(parent.cal, public, &rows)?;
        Constraints(rows).sign(public, solution, rng)
    }

    pub fn verify(&self, parent: &PublicState, public: &Prepared) -> Result<PublicState> {
        Ok(self.audit(parent, public)?.0)
    }

    /// Optional stricter acceptance. Even this policy relies on coverage
    /// of the real amounts by their publicly derived intervals.
    pub fn verify_universal(&self, parent: &PublicState, public: &Prepared) -> Result<PublicState> {
        let (after, covered) = self.audit(parent, public)?;
        require(covered, "funding requires more than the interval bounds")?;
        Ok(after)
    }

    /// The extra flag indicates universal numerical funding for the
    /// stated intervals. The payment proofs must still cover the real amounts.
    pub fn audit(&self, parent: &PublicState, public: &Prepared) -> Result<(PublicState, bool)> {
        require(public.parent == parent.digest(), "stale proposal")?;
        require(self.rewards == public.entry.rewards, "incorrect payout")?;
        let message = self.constraints.message(public);
        public.ticket.verify_signature(&message, &self.signature)?;
        let plan = parent.cal.plan(&public.entry)?;
        let step = parent.book.step(parent.cal, &public.entry, public.debit)?;
        let (limits, universal) = parent
            .limits
            .check(parent.cal, public, &self.constraints.0)?;
        let id = hash(
            b"research/master/id/1",
            &[&message, &self.signature.bytes()],
        );
        let anchor = if plan.seal { id } else { parent.anchor };
        Ok((
            PublicState {
                strand: parent.strand,
                id,
                anchor,
                cal: plan.after,
                book: step.after,
                limits,
            },
            universal,
        ))
    }
}

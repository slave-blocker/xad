//! Public accounting state and signed, replayable monetary section.
//! The limits variant is self-contained. Exact is a separate comparison
//! with a private witness holder. A chain cannot switch between them.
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
    pub limits: Option<Bounds>,
}

impl PublicState {
    pub fn genesis(strand: Strand, constrained: bool) -> Self {
        let id = crate::ledger::Ledger::genesis(strand);
        Self {
            strand,
            id,
            anchor: id,
            cal: Calendar::start(),
            book: Book::empty(),
            limits: constrained.then(|| Bounds::start(0)),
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
        let limits = if flag(&mut r)? {
            Some(Bounds::decode(&mut r)?)
        } else {
            None
        };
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
        out.push(self.limits.is_some().into());
        if let Some(bounds) = self.limits {
            bounds.encode(out);
        }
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
enum Evidence {
    Constraints(Vec<Option<LimitProof>>),
    Exact(RangeProof),
}

#[derive(Clone)]
pub(super) struct Certificate {
    pub rewards: Rewards,
    evidence: Evidence,
    signature: Proof,
}

impl Evidence {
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
            evidence: self,
            signature,
        })
    }
}

impl Encode for Evidence {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Constraints(rows) => {
                out.push(0);
                (rows.len() as u32).encode(out);
                for row in rows {
                    out.push(row.is_some().into());
                    if let Some(p) = row {
                        p.encode(out);
                    }
                }
            }
            Self::Exact(bp) => {
                out.push(1);
                bp.encode(out);
            }
        }
    }
}

impl Encode for Certificate {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"ZP01");
        self.rewards.encode(out);
        self.evidence.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for Certificate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        require(r.take(4)? == b"ZP01", "wrong monetary proof version")?;
        let rewards = Rewards::decode(r)?;
        let evidence = match u8::decode(r)? {
            0 => {
                let n = u32::decode(r)? as usize;
                require(
                    n <= u16::MAX as usize && n <= r.remaining(),
                    "oversized proof list",
                )?;
                let mut rows = Vec::new();
                for _ in 0..n {
                    rows.push(if flag(r)? {
                        Some(LimitProof::decode(r)?)
                    } else {
                        None
                    });
                }
                Evidence::Constraints(rows)
            }
            1 => Evidence::Exact(RangeProof::decode(r)?),
            _ => return Err(Error("unknown monetary proof")),
        };
        Ok(Self {
            rewards,
            evidence,
            signature: Proof::decode(r)?,
        })
    }
}

fn shift(context: Hash, i: usize) -> Scalar {
    challenge(b"research/master/four-slacks/1", &[&context, &[i as u8]])
}

impl Book<Secret> {
    pub fn matches(&self, book: &Book<Point>) -> Result<()> {
        require(
            self.prior.point()? == book.prior
                && self.current.point()? == book.current
                && self.holds.len() == book.holds.len(),
            "stale private account",
        )?;
        for (opening, public) in self.holds.iter().zip(&book.holds) {
            require(
                opening.height == public.height
                    && opening.rewards == public.rewards
                    && opening.has_solos == public.has_solos
                    && opening.solo_net.point()? == public.solo_net,
                "stale maturity witness",
            )?;
        }
        Ok(())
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
        let limits = parent.limits.ok_or(Error("wrong accounting policy"))?;
        limits.check(parent.cal, public, &rows)?;
        Evidence::Constraints(rows).sign(public, solution, rng)
    }

    /// Comparison only. An unpaid private worker proves the four
    /// statements, with no access to the miner's ticket secret.
    pub fn prove_exact(
        parent: &PublicState,
        public: &Prepared,
        private: &Book<Secret>,
        debit: Secret,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(RangeProof, Book<Secret>)> {
        require(
            parent.limits.is_none() && public.parent == parent.digest(),
            "wrong exact parent",
        )?;
        private.matches(&parent.book)?;
        require(debit.point()? == public.debit, "wrong aggregate opening")?;
        let step = private.step(parent.cal, &public.entry, debit)?;
        let mut openings = Zeroizing::new(Vec::with_capacity(4));
        for (i, check) in step.checks.iter().enumerate() {
            openings.push((check.amount()?, check.mask + shift(public.context, i)));
        }
        let proof = RangeProof::prove(&openings, rng)?;
        Ok((proof, step.after))
    }

    pub fn sign_exact(
        public: &Prepared,
        proof: RangeProof,
        solution: Solution,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        Evidence::Exact(proof).sign(public, solution, rng)
    }

    pub fn verify(&self, parent: &PublicState, public: &Prepared) -> Result<PublicState> {
        Ok(self.audit(parent, public)?.0)
    }

    /// Optional stricter acceptance. Even this policy relies on coverage
    /// of the real amounts by their publicly derived intervals.
    pub fn verify_universal(&self, parent: &PublicState, public: &Prepared) -> Result<PublicState> {
        let (after, covered) = self.audit(parent, public)?;
        require(
            covered == Some(true),
            "funding requires more than the interval bounds",
        )?;
        Ok(after)
    }

    /// The extra flag indicates universal numerical funding for the
    /// stated intervals. A missing flag denotes the exact comparison.
    pub fn audit(
        &self,
        parent: &PublicState,
        public: &Prepared,
    ) -> Result<(PublicState, Option<bool>)> {
        require(public.parent == parent.digest(), "stale proposal")?;
        require(self.rewards == public.entry.rewards, "incorrect payout")?;
        let message = self.evidence.message(public);
        public.ticket.verify_signature(&message, &self.signature)?;
        let plan = parent.cal.plan(&public.entry)?;
        let step = parent.book.step(parent.cal, &public.entry, public.debit)?;
        let (limits, universal) = match (&self.evidence, parent.limits) {
            (Evidence::Constraints(rows), Some(bounds)) => {
                let (next, covered) = bounds.check(parent.cal, public, rows)?;
                (Some(next), Some(covered))
            }
            (Evidence::Exact(proof), None) => {
                let checks: [Point; 4] =
                    std::array::from_fn(|i| step.checks[i] + G * shift(public.context, i));
                proof.verify(&checks)?;
                (None, None)
            }
            _ => return Err(Error("wrong accounting policy")),
        };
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

//! Two-party, two-strand swaps. Private offers travel out of band.
//! Pool deductions, conditions, deadlines and settlement witnesses are
//! public. The recipient checks the amount by decrypting the opening.
use super::Wallet;
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::ledger::Ledger;
use crate::output::{Address, Payment, Role, Terms};
use crate::protocol::{OutputId, SWAP_MARGIN, Strand, check_swap_window, previous_period};
use crate::transaction::{self, Action, Spend, Transaction, View};
use crate::{Error, Hash, Result, require};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
pub struct Leg {
    pub strand: Strand,
    pub scale: DecimalScale,
    pub amount: u64,
    pub refund_at: u64,
}

impl Leg {
    pub fn units(self, scale: DecimalScale) -> Result<u64> {
        self.scale.value_at(self.amount, scale)
    }

    fn terms(&self, condition: Hash) -> Terms {
        Terms {
            condition,
            refund_at: self.refund_at,
        }
    }
}

impl Encode for Leg {
    fn encode(&self, out: &mut Vec<u8>) {
        // A legacy leg starts with a strand number (0..7). Never
        // reinterpret one of its amounts at the four-place scale.
        out.push(0x74);
        self.strand.encode(out);
        self.scale.encode(out);
        self.amount.encode(out);
        self.refund_at.encode(out);
    }
}

impl Decode for Leg {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        require(u8::decode(input)? == 0x74, "unsupported swap denomination")?;
        Ok(Self {
            strand: Strand::decode(input)?,
            scale: DecimalScale::decode(input)?,
            amount: u64::decode(input)?,
            refund_at: u64::decode(input)?,
        })
    }
}

/// The initiator deposits first, with the longer timeout. The counterparty
/// locks the requested amount on the second strand once the first leg matures.
#[derive(Clone, Copy)]
pub struct Offer {
    initiator: Address,
    counterparty: Address,
    pub first: Leg,
    pub second: Leg,
    condition: Hash,
}

impl Encode for Offer {
    fn encode(&self, out: &mut Vec<u8>) {
        self.initiator.encode(out);
        self.counterparty.encode(out);
        self.first.encode(out);
        self.second.encode(out);
        self.condition.encode(out);
    }
}

impl Decode for Offer {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let offer = Self {
            initiator: Address::decode(input)?,
            counterparty: Address::decode(input)?,
            first: Leg::decode(input)?,
            second: Leg::decode(input)?,
            condition: input.array()?,
        };
        offer.check()?;
        Ok(offer)
    }
}

impl Offer {
    pub fn initiated_by(&self, address: Address) -> bool {
        self.initiator == address
    }

    pub fn id(&self) -> Hash {
        hash(b"swap/offer", &[&self.bytes()])
    }

    fn check(&self) -> Result<()> {
        require(
            self.first.strand != self.second.strand,
            "swap needs different strands",
        )?;
        require(
            self.first.amount > 0 && self.second.amount > 0,
            "empty swap",
        )?;
        require(
            self.initiator != self.counterparty,
            "swap needs two parties",
        )
    }

    fn pair(&self, first: &Ledger, second: &Ledger) -> Result<()> {
        require(
            first.strand() == self.first.strand && second.strand() == self.second.strand,
            "wrong swap strands",
        )
    }

    // Both calendars are local. Proof of work provides no absolute
    // finality or bound on the relative speed of the two strands.
    fn funding_deadlines(&self, first_at: u64, second_at: u64) -> Result<()> {
        check_swap_window(first_at, self.first.refund_at)?;
        check_swap_window(second_at, self.second.refund_at)?;
        let long = self.first.refund_at - first_at;
        let short = self.second.refund_at - second_at;
        require(
            long.saturating_sub(short) >= SWAP_MARGIN,
            "unsafe relative deadlines",
        )
    }

    fn funding_windows(&self, first: &Ledger, second: &Ledger) -> Result<()> {
        self.pair(first, second)?;
        self.funding_deadlines(first.next_height(), second.next_height())?;
        for (leg, chain) in [(self.first, first), (self.second, second)] {
            require(leg.units(chain.next_scale())? > 0, "swap rounded to zero")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Missing,
    Pending,
    Immature,
    Claimable,
    Refundable,
    Claimed,
    Refunded,
    Expired,
}

fn unspent_state(id: OutputId, at: u64, refund_at: u64) -> State {
    if previous_period(at) != previous_period(id.height)
        || check_swap_window(id.height, refund_at).is_err()
    {
        State::Expired
    } else if !id.eligible(at) {
        State::Immature
    } else if at < refund_at {
        State::Claimable
    } else {
        State::Refundable
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status {
    pub first: State,
    pub second: State,
    pub knows_preimage: bool,
}

struct Observed {
    state: State,
    id: Option<OutputId>,
    revealed: Option<Zeroizing<Hash>>,
}

fn condition(secret: &Hash) -> Hash {
    hash(b"swap/condition", &[secret])
}

pub(super) struct Session {
    offer: Offer,
    initiator: bool,
    secret: Option<Zeroizing<Hash>>,
    // Keep at most one signed funding per epoch. A reorg can confirm an
    // older version after a newer version has already been prepared.
    funding: Vec<Transaction>,
}

impl Session {
    pub(super) fn funding_images(
        &self,
        strand: Strand,
    ) -> impl Iterator<Item = crate::crypto::curve::Compressed> + '_ {
        self.funding
            .iter()
            .filter(move |tx| tx.strand() == strand)
            .flat_map(Transaction::images)
    }

    pub fn id(&self) -> Hash {
        self.offer.id()
    }

    pub fn storage_bound(&self) -> usize {
        1024 + self
            .funding
            .iter()
            .map(|tx| tx.bytes().len() * 3)
            .sum::<usize>()
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        self.offer.encode(out);
        if let Some(secret) = &self.secret {
            1u8.encode(out);
            secret.encode(out);
        } else {
            0u8.encode(out);
        }
        // Keep the existing wire format for saved funding variants.
        (self.funding.len() as u8).encode(out);
        for funding in &self.funding {
            funding.encode(out);
        }
    }

    fn same_fee(saved: &Transaction, scale: DecimalScale, fee: u64) -> Result<bool> {
        let coarser = saved.scale().max(scale);
        Ok(saved.scale().value_at(saved.fee(), coarser)? == scale.value_at(fee, coarser)?)
    }

    fn remember(&mut self, tx: Transaction) -> Result<()> {
        require(
            self.funding.iter().all(|saved| {
                saved.expiry_boundary() != tx.expiry_boundary() || saved.scale() != tx.scale()
            }),
            "duplicate swap funding period and scale",
        )?;
        if let Some(saved) = self.funding.first() {
            require(
                Self::same_fee(saved, tx.scale(), tx.fee())? && saved.images().eq(tx.images()),
                "prepared swap fee or inputs changed",
            )?;
        }
        // A period boundary changes the proof even if the scale stays fixed.
        // Keep both versions recognizable after a restart or reorg.
        require(self.funding.len() < 2, "too many prepared funding variants")?;
        self.funding.push(tx);
        Ok(())
    }

    pub fn load(input: &mut Reader<'_>, address: Address) -> Result<Self> {
        let offer = Offer::decode(input)?;
        let initiator = address == offer.initiator;
        require(
            initiator || address == offer.counterparty,
            "wrong swap owner",
        )?;
        let secret = match u8::decode(input)? {
            0 if !initiator => None,
            1 => {
                let value = Zeroizing::new(input.array()?);
                require(
                    condition(&value) == offer.condition,
                    "invalid saved swap witness",
                )?;
                Some(value)
            }
            _ => return Err(Error("invalid wallet swap state")),
        };
        let count = u8::decode(input)?;
        require(count <= 2, "invalid funding state")?;
        let mut session = Self {
            offer,
            initiator,
            secret,
            funding: Vec::new(),
        };
        for _ in 0..count {
            session.remember(Transaction::decode(input)?)?;
        }
        Ok(session)
    }

    /// Rescan both strands. A reorganization can remove a transaction but it
    /// cannot remove a witness already learned from a confirmed claim.
    fn observe(&self, wallet: &Wallet, chain: &Ledger, leg: Leg, own: bool) -> Result<Observed> {
        let role = if own { Role::Refund } else { Role::Claim };
        let terms = leg.terms(self.offer.condition);
        let funding_ids: Vec<_> = self.funding.iter().map(Transaction::id).collect();
        let mut found = None;
        for (id, output) in chain.outputs() {
            if output.terms() != Some(terms)
                || (own
                    && chain
                        .swap_funding(id)
                        .is_none_or(|tx| !funding_ids.contains(&tx)))
            {
                continue;
            }
            if let Some(opening) = output.open(&wallet.account, chain.strand(), role) {
                // The condition is public once a leg is funded. An
                // unrelated deposit with a copied condition cannot
                // satisfy the offer or obstruct the correct leg.
                if opening.amount != leg.units(output.scale())? {
                    continue;
                }
                require(found.replace(id).is_none(), "ambiguous swap funding")?;
            }
        }
        let Some(id) = found else {
            let state = if check_swap_window(chain.next_height(), leg.refund_at).is_err() {
                State::Expired
            } else if own && !self.funding.is_empty() {
                State::Pending
            } else {
                State::Missing
            };
            return Ok(Observed {
                state,
                id: None,
                revealed: None,
            });
        };
        let mut revealed = None;
        let mut state = unspent_state(id, chain.next_height(), leg.refund_at);
        if chain.consumed(id) {
            for action in chain.settlements() {
                match action {
                    Action::Claim(lock, value) if lock == id => {
                        require(
                            condition(&value) == self.offer.condition,
                            "invalid revealed witness",
                        )?;
                        revealed = Some(Zeroizing::new(value));
                        state = State::Claimed;
                    }
                    Action::Refund(lock) if lock == id => state = State::Refunded,
                    _ => {}
                }
            }
            require(
                matches!(state, State::Claimed | State::Refunded),
                "missing settlement",
            )?;
        }
        Ok(Observed {
            state,
            id: Some(id),
            revealed,
        })
    }
}

impl Wallet {
    pub fn offers(&self) -> impl Iterator<Item = Offer> + '_ {
        self.sessions.values().map(|session| session.offer)
    }

    pub fn offer_swap(
        &mut self,
        counterparty: Address,
        give: Leg,
        receive: Leg,
        first: &Ledger,
        second: &Ledger,
    ) -> Result<Offer> {
        let mut secret = Zeroizing::new([0; 32]);
        OsRng
            .try_fill_bytes(secret.as_mut())
            .map_err(|_| Error("entropy unavailable"))?;
        let offer = Offer {
            initiator: self.address(),
            counterparty,
            first: give,
            second: receive,
            condition: condition(&secret),
        };
        offer.check()?;
        offer.funding_windows(first, second)?;
        self.register(Session {
            offer,
            initiator: true,
            secret: Some(secret),
            funding: Vec::new(),
        })?;
        Ok(offer)
    }

    pub fn accept_swap(&mut self, offer: Offer, first: &Ledger, second: &Ledger) -> Result<()> {
        offer.check()?;
        require(
            offer.counterparty == self.address(),
            "wrong swap counterparty",
        )?;
        offer.funding_windows(first, second)?;
        self.register(Session {
            offer,
            initiator: false,
            secret: None,
            funding: Vec::new(),
        })
    }

    fn register(&mut self, session: Session) -> Result<()> {
        require(
            !self
                .sessions
                .values()
                .any(|s| s.offer.condition == session.offer.condition),
            "swap condition reused",
        )?;
        self.sessions.insert(session.id(), session);
        Ok(())
    }

    fn session(&self, id: &Hash) -> Result<&Session> {
        self.sessions.get(id).ok_or(Error("unknown swap"))
    }

    pub fn swap_status(&mut self, id: Hash, first: &Ledger, second: &Ledger) -> Result<Status> {
        let session = self.session(&id)?;
        session.offer.pair(first, second)?;
        let a = session.observe(self, first, session.offer.first, session.initiator)?;
        let b = session.observe(self, second, session.offer.second, !session.initiator)?;
        let session = self.sessions.get_mut(&id).ok_or(Error("unknown swap"))?;
        if let Some(witness) = b.revealed.or(a.revealed) {
            session.secret = Some(witness);
        }
        Ok(Status {
            first: a.state,
            second: b.state,
            knows_preimage: session.secret.is_some(),
        })
    }

    pub fn fund_swap(
        &mut self,
        id: Hash,
        first: &Ledger,
        second: &Ledger,
        fee: u64,
    ) -> Result<Transaction> {
        let session = self.session(&id)?;
        let offer = session.offer;
        offer.funding_windows(first, second)?;
        let (chain, leg, recipient) = if session.initiator {
            (first, offer.first, offer.counterparty)
        } else {
            let other = session.observe(self, first, offer.first, false)?;
            require(
                other.state == State::Claimable,
                "first leg not confirmed and mature",
            )?;
            (second, offer.second, offer.initiator)
        };
        // A restart or a dropped broadcast must never fund the same swap
        // twice. While still valid, return the exact signed transaction.
        for saved in &session.funding {
            require(
                Session::same_fee(saved, chain.next_scale(), fee)?,
                "different fee on a prepared swap",
            )?;
            if saved.scale() == chain.next_scale()
                && saved.expiry_boundary() == previous_period(chain.next_height())
            {
                chain.validate_transaction(saved)?;
                return Ok(saved.clone());
            }
        }
        let payment = Payment {
            recipient,
            amount: leg.units(chain.next_scale())?,
            swap: Some((leg.terms(offer.condition), self.address())),
        };
        let tx = self.pay(chain, payment, fee)?;
        self.sessions
            .get_mut(&id)
            .ok_or(Error("unknown swap"))?
            .remember(tx.clone())?;
        Ok(tx)
    }

    pub fn claim_swap(
        &mut self,
        id: Hash,
        first: &Ledger,
        second: &Ledger,
        fee: u64,
    ) -> Result<Transaction> {
        let status = self.swap_status(id, first, second)?;
        let session = self.session(&id)?;
        let offer = session.offer;
        let (chain, leg) = if session.initiator {
            // Once the counterparty has collected, the preimage is public.
            // If our own claim was reorganized out, allow a retry up to the
            // actual deadline even if the original safety margin has elapsed.
            if status.first != State::Claimed {
                require(status.first == State::Claimable, "first leg unavailable")?;
                let long = offer.first.refund_at.saturating_sub(first.next_height());
                let short = offer.second.refund_at.saturating_sub(second.next_height());
                require(
                    short >= SWAP_MARGIN && long.saturating_sub(short) >= SWAP_MARGIN,
                    "unsafe claim window",
                )?;
            }
            (second, offer.second)
        } else {
            (first, offer.first)
        };
        let witness = session
            .secret
            .as_ref()
            .ok_or(Error("claim witness unavailable"))?;
        let state = session.observe(self, chain, leg, false)?;
        require(state.state == State::Claimable, "swap cannot be claimed")?;
        let id = state.id.ok_or(Error("missing swap"))?;
        self.settle(chain, id, Role::Claim, Action::Claim(id, **witness), fee)
    }

    pub fn refund_swap(
        &self,
        id: Hash,
        first: &Ledger,
        second: &Ledger,
        fee: u64,
    ) -> Result<Transaction> {
        let session = self.session(&id)?;
        let offer = session.offer;
        offer.pair(first, second)?;
        let (chain, leg) = if session.initiator {
            (first, offer.first)
        } else {
            (second, offer.second)
        };
        let state = session.observe(self, chain, leg, true)?;
        require(state.state == State::Refundable, "swap cannot be refunded")?;
        let id = state.id.ok_or(Error("missing swap"))?;
        self.settle(chain, id, Role::Refund, Action::Refund(id), fee)
    }

    fn settle(
        &self,
        chain: &Ledger,
        id: OutputId,
        role: Role,
        action: Action,
        fee: u64,
    ) -> Result<Transaction> {
        let output = chain.output(id).ok_or(Error("missing swap"))?;
        let opening = output
            .open(&self.account, chain.strand(), role)
            .ok_or(Error("wrong swap recipient"))?;
        let amount = output
            .scale()
            .value_at(opening.amount, chain.next_scale())?;
        require(amount > fee, "settlement fee too large")?;
        let mut payments = [Payment::ordinary(self.address(), amount - fee)];
        transaction::build(
            chain,
            &chain.decoys(),
            &[Spend {
                id,
                action,
                opening,
            }],
            &mut payments,
            fee,
            &mut OsRng,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FIRST_PAYMENT_INDEX, HISTORY_LIMIT, RETAIN, SPEND_AGE, expiry};

    #[test]
    fn both_strands_need_time_to_refund_before_their_own_rollover() -> Result<()> {
        let first = Leg {
            strand: Strand::new(0)?,
            scale: DecimalScale::default(),
            amount: 1,
            refund_at: RETAIN - SWAP_MARGIN,
        };
        let second = Leg {
            strand: Strand::new(1)?,
            refund_at: HISTORY_LIMIT - SWAP_MARGIN,
            ..first
        };
        let mut offer = Offer {
            initiator: Wallet::new().address(),
            counterparty: Wallet::new().address(),
            first,
            second,
            condition: [1; 32],
        };
        let short = SPEND_AGE + SWAP_MARGIN;
        let a = first.refund_at - short - 2 * SWAP_MARGIN;
        let b = second.refund_at - short;
        offer.funding_deadlines(a, b)?;
        assert!(offer.funding_deadlines(a, b + 1).is_err());
        assert!(offer.funding_deadlines(a + SWAP_MARGIN + 1, b).is_err());
        offer.first.refund_at += 1;
        assert!(offer.funding_deadlines(a, b).is_err());
        offer.first = first;
        offer.second.refund_at += 1;
        assert!(offer.funding_deadlines(a, b).is_err());
        Ok(())
    }

    #[test]
    fn swap_window_is_checked_at_confirmation_and_ends_before_output_expiry() -> Result<()> {
        let refund = RETAIN - SWAP_MARGIN;
        let start = refund - SPEND_AGE - SWAP_MARGIN;
        check_swap_window(start, refund)?;
        assert!(check_swap_window(start + 1, refund).is_err());
        assert!(check_swap_window(start, RETAIN + 1).is_err());
        assert!(check_swap_window(u64::MAX - 100, u64::MAX).is_err());
        let id = OutputId {
            height: start,
            index: FIRST_PAYMENT_INDEX,
        };
        let status = |at| unspent_state(id, at, refund);
        assert_eq!(status(start + SPEND_AGE - 1), State::Immature);
        assert_eq!(status(start + SPEND_AGE), State::Claimable);
        assert_eq!(status(refund - 1), State::Claimable);
        assert_eq!(status(refund), State::Refundable);
        assert!(id.eligible(RETAIN + 1) && expiry(start)? > RETAIN + 1);
        assert_eq!(status(RETAIN + 1), State::Expired);
        assert_eq!(unspent_state(id, RETAIN + 1, RETAIN + 50), State::Expired);
        // A reorg back into the funding period restores the refund path.
        assert_eq!(status(RETAIN), State::Refundable);
        Ok(())
    }

    #[test]
    fn one_atom_swap_leg_rejects_the_legacy_denomination() -> Result<()> {
        let leg = Leg {
            strand: Strand::new(0)?,
            scale: DecimalScale::default(),
            amount: 1,
            refund_at: 100,
        };
        let wire = leg.bytes();
        let decoded = Leg::from_bytes(&wire)?;
        assert_eq!(
            decoded.scale.format_xad(decoded.amount.into()),
            "0.0001 XAD"
        );
        assert!(Leg::from_bytes(&wire[1..]).is_err());
        Ok(())
    }
}

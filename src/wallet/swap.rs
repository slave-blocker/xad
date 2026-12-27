//! Two-party, two-strand swaps. Private offers travel out of band.
//! Pool deductions, conditions, deadlines and settlement witnesses are
//! public. The recipient checks the amount by decrypting the opening.
use super::{Wallet, check_fee};
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::ledger::Ledger;
use crate::output::{Address, Payment, Role, Terms};
use crate::protocol::{
    HISTORY_LIMIT, OutputId, SWAP_MARGIN, SpendAges, Strand, check_swap_window, previous_period,
    read_position, write_position,
};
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
    /// Resolve a future display number within the funding period.
    /// The ledger's retained lookup would refer to an earlier block.
    pub fn refund_height(chain: &Ledger, number: u64) -> Result<u64> {
        Self::deadline(chain.next_height(), number)
    }

    fn deadline(at: u64, number: u64) -> Result<u64> {
        require(
            (1..=HISTORY_LIMIT).contains(&number),
            "invalid refund number",
        )?;
        let height = (at - 1) / HISTORY_LIMIT * HISTORY_LIMIT + number;
        check_swap_window(at, height)?;
        Ok(height)
    }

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
        // Four-place amounts with bounded positions and an anchored offer.
        out.push(0x84);
        self.strand.encode(out);
        self.scale.encode(out);
        self.amount.encode(out);
        write_position(self.refund_at, out);
    }
}

impl Decode for Leg {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        require(u8::decode(input)? == 0x84, "unsupported swap format")?;
        Ok(Self {
            strand: Strand::decode(input)?,
            scale: DecimalScale::decode(input)?,
            amount: u64::decode(input)?,
            refund_at: read_position(input)?,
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
    anchors: [Hash; 2],
    condition: Hash,
}

impl Encode for Offer {
    fn encode(&self, out: &mut Vec<u8>) {
        self.initiator.encode(out);
        self.counterparty.encode(out);
        self.first.encode(out);
        self.second.encode(out);
        self.anchors[0].encode(out);
        self.anchors[1].encode(out);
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
            anchors: [input.array()?, input.array()?],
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
        hash(b"swap/offer/v8", &[&self.bytes()])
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
        require(
            self.anchors == [first.period_anchor(), second.period_anchor()],
            "swap funding period changed",
        )?;
        self.funding_deadlines(first.next_height(), second.next_height())?;
        for (leg, chain) in [(self.first, first), (self.second, second)] {
            require(leg.scale == chain.next_scale(), "wrong swap funding scale")?;
            require(
                leg.amount > transaction::PAYMENT_FEE,
                "swap leg must cover settlement and leave a positive receipt",
            )?;
        }
        Ok(())
    }

    fn anchor(&self, strand: Strand) -> Hash {
        self.anchors[usize::from(strand == self.second.strand)]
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

fn unspent_state(id: OutputId, at: u64, refund_at: u64, ages: SpendAges) -> State {
    if previous_period(at) != previous_period(id.height)
        || check_swap_window(id.height, refund_at).is_err()
    {
        State::Expired
    } else if !id.eligible_with(at, ages) {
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
    // Both periods are pinned. A retry can only reuse the original spend.
    funding: Option<Transaction>,
}

impl Session {
    pub fn id(&self) -> Hash {
        self.offer.id()
    }

    pub fn storage_bound(&self) -> usize {
        1024 + self.funding.as_ref().map_or(0, |tx| tx.bytes().len() * 3)
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        self.offer.encode(out);
        if let Some(secret) = &self.secret {
            1u8.encode(out);
            secret.encode(out);
        } else {
            0u8.encode(out);
        }
        u8::from(self.funding.is_some()).encode(out);
        if let Some(funding) = &self.funding {
            funding.encode(out);
        }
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
        let funding = match u8::decode(input)? {
            0 => None,
            1 => {
                let tx = Transaction::decode(input)?;
                let leg = if initiator { offer.first } else { offer.second };
                let terms = leg.terms(offer.condition);
                require(
                    tx.strand() == leg.strand
                        && tx.scale() == leg.scale
                        && tx.period_anchor() == offer.anchor(leg.strand)
                        && tx.expiry_boundary() == previous_period(leg.refund_at)
                        && tx
                            .outputs()
                            .iter()
                            .any(|output| output.terms() == Some(terms)),
                    "wrong saved swap funding",
                )?;
                Some(tx)
            }
            _ => return Err(Error("invalid funding state")),
        };
        Ok(Self {
            offer,
            initiator,
            secret,
            funding,
        })
    }

    /// Rescan both strands. A reorganization can remove a transaction but it
    /// cannot remove a witness already learned from a confirmed claim.
    fn observe(&self, wallet: &Wallet, chain: &Ledger, leg: Leg, own: bool) -> Result<Observed> {
        let role = if own { Role::Refund } else { Role::Claim };
        let terms = leg.terms(self.offer.condition);
        let anchor = self.offer.anchor(leg.strand);
        let funding_id = self.funding.as_ref().map(Transaction::id);
        let mut found = None;
        for (id, output) in chain.outputs() {
            if output.terms() != Some(terms)
                || chain.anchor_at(id.height) != Some(anchor)
                || (own
                    && chain
                        .swap_funding(id)
                        .is_none_or(|tx| Some(tx) != funding_id))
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
            let state = if chain.period_anchor() != anchor
                || check_swap_window(chain.next_height(), leg.refund_at).is_err()
            {
                State::Expired
            } else if own && self.funding.is_some() {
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
        let mut state = unspent_state(
            id,
            chain.next_height(),
            leg.refund_at,
            chain.next_spend_ages(),
        );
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
            anchors: [first.period_anchor(), second.period_anchor()],
            condition: condition(&secret),
        };
        offer.check()?;
        offer.funding_windows(first, second)?;
        self.register(Session {
            offer,
            initiator: true,
            secret: Some(secret),
            funding: None,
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
            funding: None,
        })
    }

    fn register(&mut self, session: Session) -> Result<()> {
        require(
            self.sessions.len() < super::vault::MAX_SESSIONS,
            "too many saved swaps",
        )?;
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

    /// An omitted fee on a funding retry must reuse the signed bid.
    pub fn prepared_swap_fee(&self, id: Hash) -> Result<Option<u64>> {
        Ok(self.session(&id)?.funding.as_ref().map(Transaction::fee))
    }

    pub fn fund_swap(
        &mut self,
        id: Hash,
        first: &Ledger,
        second: &Ledger,
        fee: u64,
    ) -> Result<Transaction> {
        check_fee(fee)?;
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
        if let Some(saved) = &session.funding {
            require(saved.fee() == fee, "different fee on a prepared swap")?;
            chain.validate_transaction(saved)?;
            return Ok(saved.clone());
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
            .funding = Some(tx.clone());
        Ok(tx)
    }

    pub fn claim_swap(
        &mut self,
        id: Hash,
        first: &Ledger,
        second: &Ledger,
        fee: u64,
    ) -> Result<Transaction> {
        check_fee(fee)?;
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
        check_fee(fee)?;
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
        transaction::build_with_work(
            chain,
            &chain.decoys(),
            &[Spend {
                id,
                action,
                opening,
            }],
            &mut payments,
            fee,
            self.work_level,
            &mut OsRng,
        )
    }
}

#[cfg(test)]
mod settlement_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, RETAIN, SPEND_AGE, expiry};

    #[test]
    fn repeated_display_deadline_resolves_in_the_funding_period() -> Result<()> {
        let number = RETAIN + 100;
        assert_eq!(Leg::deadline(RETAIN + 1, number)?, RETAIN + 100);
        assert_eq!(Leg::deadline(LOOP_START + 1, number)?, LOOP_START + 100);
        assert_eq!(
            Leg::deadline(MAX_HEIGHT - RETAIN + 1, 100)?,
            MAX_HEIGHT - RETAIN + 100
        );
        for invalid in [0, 100, RETAIN + 1, HISTORY_LIMIT, HISTORY_LIMIT + 1] {
            assert!(Leg::deadline(LOOP_START + 1, invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn offer_and_saved_session_require_both_original_anchors() -> Result<()> {
        let a = Ledger::new(Strand::new(0)?);
        let b = Ledger::new(Strand::new(1)?);
        let mut alice = Wallet::new();
        let mut bob = Wallet::new();
        let give = Leg {
            strand: a.strand(),
            scale: a.next_scale(),
            amount: 10,
            refund_at: Leg::refund_height(&a, 100)?,
        };
        let receive = Leg {
            strand: b.strand(),
            refund_at: Leg::refund_height(&b, 60)?,
            ..give
        };
        let dust = Leg {
            amount: transaction::PAYMENT_FEE,
            ..give
        };
        assert!(
            alice
                .offer_swap(bob.address(), dust, receive, &a, &b)
                .is_err()
        );
        let offer = alice.offer_swap(bob.address(), give, receive, &a, &b)?;
        let mut too_small = offer;
        too_small.second.amount = transaction::PAYMENT_FEE;
        assert!(bob.accept_swap(too_small, &a, &b).is_err());
        let wire = offer.bytes();
        let decoded = Offer::from_bytes(&wire)?;
        assert_eq!(decoded.id(), offer.id());
        for index in 0..2 {
            let mut stale = decoded;
            stale.anchors[index][0] ^= 1;
            assert_ne!(stale.id(), offer.id());
            assert!(bob.accept_swap(stale, &a, &b).is_err());
            let mut saved = Vec::new();
            let session = Session {
                offer: stale,
                initiator: false,
                secret: None,
                funding: None,
            };
            session.save(&mut saved);
            let loaded = Session::load(&mut Reader::new(&saved), bob.address())?;
            assert_eq!(loaded.id(), stale.id());
            assert!(loaded.offer.funding_windows(&a, &b).is_err());
            let (chain, leg) = if index == 0 {
                (&a, give)
            } else {
                (&b, receive)
            };
            assert_eq!(
                loaded.observe(&bob, chain, leg, index == 1)?.state,
                State::Expired
            );
        }
        bob.accept_swap(decoded, &a, &b)?;
        // A full vault must reject the next offer before mutating memory.
        let limit = crate::wallet::vault::MAX_SESSIONS;
        for i in 1..limit {
            let mut placeholder = decoded;
            for (byte, mask) in placeholder.condition.iter_mut().zip(i.to_le_bytes()) {
                *byte ^= mask;
            }
            let session = Session {
                offer: placeholder,
                initiator: false,
                secret: None,
                funding: None,
            };
            bob.sessions.insert(session.id(), session);
        }
        let next = alice.offer_swap(bob.address(), give, receive, &a, &b)?;
        assert_eq!(
            bob.accept_swap(next, &a, &b),
            Err(Error("too many saved swaps"))
        );
        assert_eq!(bob.sessions.len(), limit);
        Ok(())
    }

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
            anchors: [[2; 32], [3; 32]],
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
        let status = |at| unspent_state(id, at, refund, SpendAges::default());
        assert_eq!(status(start + SPEND_AGE - 1), State::Immature);
        assert_eq!(status(start + SPEND_AGE), State::Claimable);
        assert_eq!(status(refund - 1), State::Claimable);
        assert_eq!(status(refund), State::Refundable);
        assert!(id.eligible(RETAIN + 1) && expiry(start)? > RETAIN + 1);
        assert_eq!(status(RETAIN + 1), State::Expired);
        assert_eq!(
            unspent_state(id, RETAIN + 1, RETAIN + 50, SpendAges::default()),
            State::Expired
        );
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
        let mut unanchored = wire;
        unanchored[0] = 0x74;
        assert!(Leg::from_bytes(&unanchored).is_err());
        Ok(())
    }
}

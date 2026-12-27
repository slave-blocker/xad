//! A coordinator receives public reservations. Payment terms stay in the wallet.
use super::*;
use crate::wallet::Wallet;

/// Off-chain proof of control of a proposed seat. No address or spending image.
#[derive(Clone, Copy)]
pub struct FerryReservation {
    round: Hash,
    seat: FerrySeat,
    lid: bool,
    nonce: u32,
    proof: Proof,
}

impl FerryReservation {
    pub fn seat(&self) -> FerrySeat {
        self.seat
    }

    pub fn is_lid(&self) -> bool {
        self.lid
    }

    fn seed(round: &Hash, seat: FerrySeat, lid: bool) -> Hash {
        hash(
            b"renewal/seat/v1",
            &[round, &seat.bytes(), &[u8::from(lid)]],
        )
    }

    fn check_work(&self) -> Result<Hash> {
        let seed = Self::seed(&self.round, self.seat, self.lid);
        FerryWork::Reservation.check(&seed, self.nonce)
    }

    fn verify(&self, view: &impl View) -> Result<()> {
        let message = self.check_work()?;
        let id = self.seat.output();
        require(FerrySeat::new(view, id)? == self.seat, "stale reservation")?;
        let key = view
            .record(id)
            .ok_or(Error("missing ferry output"))?
            .public(Role::Ordinary)?;
        self.proof.verify_reservation(&message, key)
    }
}

impl Encode for FerryReservation {
    fn encode(&self, out: &mut Vec<u8>) {
        self.round.encode(out);
        self.seat.encode(out);
        out.push(u8::from(self.lid));
        self.nonce.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for FerryReservation {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let pass = Self {
            round: r.array()?,
            seat: FerrySeat::decode(r)?,
            lid: match u8::decode(r)? {
                0 => false,
                1 => true,
                _ => return Err(Error("invalid ferry role")),
            },
            nonce: u32::decode(r)?,
            proof: Proof::decode(r)?,
        };
        pass.check_work()?;
        Ok(pass)
    }
}

/// A temporary manifest. Wallets verify every reservation against their
/// own ledger before producing a share, even if the collector did so too.
pub struct Ferry {
    round: Hash,
    seats: BTreeMap<OutputId, FerryReservation>,
}

impl Ferry {
    pub fn new(round: Hash) -> Self {
        Self {
            round,
            seats: BTreeMap::new(),
        }
    }

    pub fn round(&self) -> Hash {
        self.round
    }

    pub fn reservations(&self) -> impl ExactSizeIterator<Item = &FerryReservation> {
        self.seats.values()
    }

    pub fn admit(&mut self, chain: &Ledger, pass: FerryReservation) -> Result<()> {
        pass.verify(chain)?;
        self.insert(pass)
    }

    fn insert(&mut self, pass: FerryReservation) -> Result<()> {
        let id = pass.seat.output();
        require(pass.round == self.round, "wrong ferry round")?;
        require(!self.seats.contains_key(&id), "seat already reserved")?;
        require(
            self.reservations()
                .all(|r| r.seat.group() == pass.seat.group()),
            "wrong ferry group",
        )?;
        require(
            self.seats
                .keys()
                .filter(|o| o.month() == id.month())
                .count()
                < LANES,
            "four seats already filled for this month",
        )?;
        let limit = if pass.lid { 1 } else { PREFIX_SIZE };
        require(
            self.reservations().filter(|r| r.lid == pass.lid).count() < limit,
            "ferry role already full",
        )?;
        self.seats.insert(id, pass);
        Ok(())
    }

    pub fn withdraw(&mut self, id: OutputId) {
        self.seats.remove(&id);
    }

    pub fn roster(&self, chain: &Ledger) -> Result<FerryRoster> {
        self.verify(chain)
    }

    fn verify(&self, view: &impl View) -> Result<FerryRoster> {
        require(self.seats.len() == BATCH_SIZE, "incomplete ferry")?;
        for pass in self.reservations() {
            pass.verify(view)?;
        }
        FerryRoster::assemble_with(view, self.reservations().map(|r| r.seat).collect())
    }
}

impl Encode for Ferry {
    fn encode(&self, out: &mut Vec<u8>) {
        self.round.encode(out);
        for pass in self.reservations() {
            pass.encode(out);
        }
    }
}

impl Decode for Ferry {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let mut ferry = Self::new(r.array()?);
        while r.remaining() > 0 {
            require(ferry.seats.len() < BATCH_SIZE, "oversized ferry")?;
            let pass = FerryReservation::decode(r)?;
            require(
                ferry
                    .seats
                    .last_key_value()
                    .is_none_or(|(id, _)| *id < pass.seat.output()),
                "unordered ferry reservations",
            )?;
            ferry.insert(pass)?;
        }
        Ok(ferry)
    }
}

/// Private, single-use instructions. Only reservation() goes to the coordinator.
pub struct FerryBooking {
    pass: FerryReservation,
    to: Address,
    fee: u64,
    level: WorkLevel,
}

impl FerryBooking {
    pub(crate) fn new(
        view: &impl View,
        spend: &Spend,
        round: Hash,
        to: Address,
        fee: u64,
        level: WorkLevel,
        lid: bool,
    ) -> Result<Self> {
        let seat = FerrySeat::new(view, spend.id)?;
        check_payment_fee(fee, 1)?;
        require(
            spend.units(view.next_scale())? > fee,
            "renewal does not cover fee",
        )?;
        let seed = FerryReservation::seed(&round, seat, lid);
        let (nonce, message) = FerryWork::Reservation.solve(&seed)?;
        let proof = Proof::reserve(&message, spend.opening.secret, &mut OsRng);
        Ok(Self {
            pass: FerryReservation {
                round,
                seat,
                lid,
                nonce,
                proof,
            },
            to,
            fee,
            level,
        })
    }

    pub fn reservation(&self) -> FerryReservation {
        self.pass
    }

    /// Withdraw a stale or spent reservation before anyone sends a payment.
    pub fn check(&self, wallet: &Wallet, chain: &Ledger) -> Result<()> {
        self.pass.seat.check(chain)?;
        wallet.renewal_spend(chain, self.pass.seat.output(), self.fee)?;
        Ok(())
    }

    fn approve(&self, view: &impl View, ferry: &Ferry, lid: bool) -> Result<Directory> {
        require(self.pass.lid == lid, "wrong ferry role")?;
        let id = self.pass.seat.output();
        require(
            ferry
                .seats
                .get(&id)
                .is_some_and(|r| r.bytes() == self.pass.bytes()),
            "reservation missing or changed",
        )?;
        ferry.verify(view)?.checked(view)
    }

    pub fn sign(self, wallet: &Wallet, chain: &Ledger, ferry: &Ferry) -> Result<RenewalSubmission> {
        let spend = wallet.renewal_spend(chain, self.pass.seat.output(), self.fee)?;
        self.sign_with(chain, spend, ferry)
    }

    fn sign_with(self, view: &impl View, spend: Spend, ferry: &Ferry) -> Result<RenewalSubmission> {
        let dir = self.approve(view, ferry, false)?;
        require(spend.id == self.pass.seat.output(), "wrong ferry input")?;
        RenewalSubmission::make(view, &dir, spend, self.to, self.fee, self.level, None)
    }

    /// The lid wallet receives a prefix digest, never the first 63 shares.
    pub fn into_lid(self, chain: &Ledger, ferry: &Ferry, prefix: Hash) -> Result<FerryLid> {
        self.bind_lid(chain, ferry, prefix)
    }

    fn bind_lid(self, chain: &impl View, ferry: &Ferry, prefix: Hash) -> Result<FerryLid> {
        let directory = self.approve(chain, ferry, true)?;
        Ok(FerryLid {
            booking: self,
            directory,
            prefix,
        })
    }
}

/// A parent change can renew only the same prefix and payment.
pub struct FerryLid {
    booking: FerryBooking,
    directory: Directory,
    prefix: Hash,
}

impl FerryLid {
    pub fn sign(&self, wallet: &Wallet, chain: &Ledger) -> Result<PendingLid> {
        let b = &self.booking;
        let spend = wallet.renewal_spend(chain, b.pass.seat.output(), b.fee)?;
        self.sign_with(chain, spend)
    }

    fn sign_with(&self, chain: &impl View, spend: Spend) -> Result<PendingLid> {
        let b = &self.booking;
        require(spend.id == b.pass.seat.output(), "wrong lid input")?;
        let dir = Directory::checked(chain, self.directory.rings.clone())?;
        require(dir.id == self.directory.id, "stale ferry directory")?;
        PendingLid::make(chain, &dir, spend, b.to, b.fee, b.level, self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::parents;
    use super::*;
    use crate::protocol::MAX_HEIGHT;
    use crate::ticket::{VerifyWork, test_bound_solution};

    #[test]
    fn ferry_wallet_checks_control_round_and_role_before_signing() -> Result<()> {
        let (chain, _, people) = parents(0, false)?;
        let mut ferry = Ferry::new([1; 32]);
        let book = |i: usize, lid: bool| {
            let (s, to) = &people[i];
            FerryBooking::new(&chain, s, [1; 32], *to, 2, WorkLevel::default(), lid)
        };
        let first = book(0, false)?;
        let pass = first.reservation();
        for ticket in [pass, book(1, true)?.reservation()] {
            ticket.verify(&chain)?;
            let seed = FerryReservation::seed(&ticket.round, ticket.seat, ticket.lid);
            let mut weak = ticket;
            weak.nonce = (0..=u32::MAX)
                .find(|&n| FerryWork::Reservation.check(&seed, n).is_err())
                .unwrap();
            assert_eq!(weak.verify(&chain), Err(Error("invalid reservation work")));
            assert!(FerryReservation::from_bytes(&weak.bytes()).is_err());
        }
        let mut altered = pass;
        altered.lid = true;
        assert!(altered.verify(&chain).is_err());
        altered = pass;
        altered.round[0] ^= 1;
        assert!(altered.verify(&chain).is_err());
        assert!(ferry.insert(altered).is_err());
        altered = pass;
        altered.seat = book(1, false)?.pass.seat;
        assert!(altered.verify(&chain).is_err());
        ferry.insert(pass)?;
        assert!(ferry.insert(pass).is_err());
        assert!(first.approve(&chain, &ferry, false).is_err());
        ferry.withdraw(pass.seat.output());
        let lid = book(0, true)?;
        ferry.insert(lid.pass)?;
        assert!(ferry.insert(book(1, true)?.pass).is_err());
        for i in 1..BATCH_SIZE {
            ferry.insert(book(i, false)?.pass)?;
        }
        let bytes = ferry.bytes();
        assert!(Ferry::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        let mut copy = Ferry::from_bytes(&bytes)?;
        assert!(first.approve(&chain, &copy, false).is_err());
        assert!(lid.approve(&chain, &copy, false).is_err());
        lid.approve(&chain, &copy, true)?;
        copy.seats.get_mut(&people[2].0.id).unwrap().proof = pass.proof;
        assert!(lid.approve(&chain, &copy, true).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "full dynamic 64-member settlement on a sparse wrapped ledger"]
    fn signed_dynamic_ferry() -> Result<()> {
        let (mut chain, old, mut people) = parents(MAX_HEIGHT - RETAIN, false)?;
        // Use the fifth, volunteering output in month one, leaving the
        // original first output unused, even though it ranks ahead of it.
        let (other, _, mut extra) = parents(MAX_HEIGHT - RETAIN, false)?;
        let old_id = people[0].0.id;
        let mut replacement = extra.remove(0);
        replacement.0.id.index += 10;
        chain
            .outputs
            .insert(replacement.0.id, other.outputs[&old_id].clone());
        people[0] = replacement;
        let mut ferry = Ferry::new([42; 32]);
        let mut pending = Vec::new();
        let mut gross = 0;
        for (i, (spend, to)) in people.into_iter().enumerate() {
            gross += spend.units(chain.scale)?;
            let booking = FerryBooking::new(
                &chain,
                &spend,
                ferry.round,
                to,
                if i == 0 { 5 } else { 2 },
                WorkLevel::default(),
                i == PREFIX_SIZE,
            )?;
            let pass = FerryReservation::from_bytes(&booking.reservation().bytes())?;
            pass.verify(&chain)?;
            ferry.insert(pass)?;
            pending.push((booking, spend));
        }
        let ferry = Ferry::from_bytes(&ferry.bytes())?;
        let roster = ferry.verify(&chain)?;
        assert_ne!(roster.directory(), old.id);
        let mut batch = RenewalBatch::new(roster.directory());
        let (last, spend) = pending.pop().unwrap();
        for (booking, spend) in pending.into_iter().rev() {
            let row = booking.sign_with(&chain, spend, &ferry)?;
            batch.push(&chain, RenewalSubmission::from_bytes(&row.bytes())?)?;
        }
        let prefix = batch.prefix()?;
        let lid = last.bind_lid(&chain, &ferry, prefix)?;
        // All ordinary wallets are gone. The lid can handle a later parent.
        chain.parent[0] ^= 1;
        let pending = lid.sign_with(&chain, spend)?;
        batch.close_with(&chain, pending.lid().clone())?;
        assert!(batch.combine(&chain).is_err());
        assert_eq!(batch.prefix()?, prefix);
        struct Work;
        impl VerifyWork for Work {
            fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
                [0; 32]
            }
        }
        let win = test_bound_solution([chain.parent; 8], batch.commitment()?);
        let reply = pending.release_with(&batch.request(&win)?, &chain, &mut Work)?;
        batch.add_reply(reply)?;
        let tx = Transaction::from_bytes(&batch.combine(&chain)?.bytes())?;
        let Projection::Batch(seal) = &tx.projection else {
            panic!("expected a renewal batch");
        };
        assert!(seal.stamps.iter().all(|stamp| stamp.bits() == 0));
        tx.verify(&chain)?;
        assert_eq!(tx.fee(), 131);
        assert_eq!(tx.migration(), gross);
        assert_eq!(tx.outputs().len(), BATCH_SIZE);
        Ok(())
    }
}

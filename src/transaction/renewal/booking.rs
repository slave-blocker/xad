//! Paid registration names an old receipt, without spending it. The owner
//! can give this proof to a sponsor without disclosing any payment terms.
use super::*;

#[derive(Clone, Copy)]
pub struct FerryReservation {
    output: OutputId,
    nonce: u32,
    proof: Proof,
}

impl FerryReservation {
    pub(crate) const WIRE_BYTES: usize = 12 + 4 + 104;

    pub fn output(&self) -> OutputId {
        self.output
    }

    fn seed(view: &impl View, id: OutputId) -> Result<Hash> {
        // Reconstruct the receipt, group and sealed period locally. Only the
        // output reference, work nonce and proof need to travel on the wire.
        let seat = FerrySeat::new(view, id)?;
        Ok(hash(b"renewal/paid-seat/v1", &[&seat.bytes()]))
    }

    pub(crate) fn new(view: &impl View, spend: &Spend) -> Result<Self> {
        let output = spend.id;
        require(
            view.ferry_state(output).is_none(),
            "seat already registered",
        )?;
        require(
            spend.units(view.next_scale())? > RENEWAL_FEE,
            "renewal does not cover fee",
        )?;
        let seed = Self::seed(view, output)?;
        let (nonce, message) = FerryWork::Reservation.solve(&seed)?;
        let proof = Proof::reserve(&message, spend.opening.secret, &mut OsRng);
        Ok(Self {
            output,
            nonce,
            proof,
        })
    }

    fn verify(&self, view: &impl View) -> Result<()> {
        let seed = Self::seed(view, self.output)?;
        let message = FerryWork::Reservation.check(&seed, self.nonce)?;
        let key = view
            .record(self.output)
            .ok_or(Error("missing ferry output"))?
            .public(Role::Ordinary)?;
        self.proof.verify_reservation(&message, key)
    }
}

impl Encode for FerryReservation {
    fn encode(&self, out: &mut Vec<u8>) {
        self.output.encode(out);
        self.nonce.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for FerryReservation {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            output: OutputId::decode(r)?,
            nonce: u32::decode(r)?,
            proof: Proof::decode(r)?,
        })
    }
}

impl Transaction {
    pub fn registration_burn(&self) -> u64 {
        self.ferry_registrations().len() as u64 * REGISTRATION_BURN
    }

    /// Only the fee above the burn is available to the block miner.
    pub fn miner_fee(&self) -> u64 {
        self.fee().saturating_sub(self.registration_burn())
    }

    pub fn ferry_registrations(&self) -> &[FerryReservation] {
        match &self.projection {
            Projection::Registration(seats) => seats,
            _ => &[],
        }
    }

    // Every old directory consists of four disjoint rings, each repeated
    // sixteen times. Redemption is for their union, never a signer index.
    pub(crate) fn ferry_changes(&self) -> BTreeMap<OutputId, FerryState> {
        match &self.projection {
            Projection::Registration(seats) => seats
                .iter()
                .map(|s| (s.output, FerryState::Registered))
                .collect(),
            Projection::Batch(_) => self
                .rings()
                .flatten()
                .map(|&id| (id, FerryState::Redeemed))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    pub(in crate::transaction) fn check_ferry(
        &self,
        view: &impl View,
        effects: &mut Effects,
    ) -> Result<()> {
        match &self.projection {
            Projection::Registration(seats) => {
                check_payment_fee(self.fee(), seats.len())?;
                require(
                    seats.windows(2).all(|p| p[0].output < p[1].output),
                    "unordered or duplicate ferry registration",
                )?;
            }
            Projection::Batch(_) => {}
            Projection::Member(_) => {
                return require(
                    self.rings()
                        .flatten()
                        .all(|&id| view.ferry_state(id) == Some(FerryState::Registered)),
                    "unconfirmed or redeemed ferry seat",
                );
            }
            Projection::Current | Projection::Solo(_) => return Ok(()),
        }
        effects.seats = self.ferry_changes();
        effects.check_seats(view)?;
        if let Projection::Batch(_) = self.projection {
            require(
                effects.seats.len() == BATCH_SIZE,
                "expected 64 distinct registered seats",
            )?;
        }
        for seat in self.ferry_registrations() {
            seat.verify(view)?;
        }
        Ok(())
    }
}

#[test]
fn ferry_work_and_ownership_bind_one_sealed_receipt() -> Result<()> {
    let (mut view, dir, mut people) = super::tests::parents(0, false)?;
    let (spend, to) = people.pop().unwrap();
    let id = spend.id;
    view.seats.remove(&id);
    let pass = FerryReservation::new(&view, &spend)?;
    let bytes = pass.bytes();
    assert_eq!(bytes.len(), FerryReservation::WIRE_BYTES);
    assert!(FerryReservation::from_bytes(&bytes[..119]).is_err());
    let pass = FerryReservation::from_bytes(&bytes)?;
    pass.verify(&view)?;
    let seed = FerryReservation::seed(&view, id)?;
    let mut invalid = pass;
    invalid.nonce = (0..=u32::MAX)
        .find(|&n| FerryWork::Reservation.check(&seed, n).is_err())
        .unwrap();
    assert_eq!(
        invalid.verify(&view),
        Err(Error("invalid reservation work"))
    );

    let message = FerryWork::Reservation.check(&seed, pass.nonce)?;
    let mut wrong_owner = pass;
    wrong_owner.proof = Proof::reserve(&message, people[0].0.opening.secret, &mut OsRng);
    assert_eq!(
        wrong_owner.verify(&view),
        Err(Error("invalid seat reservation"))
    );
    view.parent[0] ^= 1;
    pass.verify(&view)?;
    view.anchor[0] ^= 1;
    assert!(pass.verify(&view).is_err());
    view.anchor[0] ^= 1;

    // A valid off-chain authorization never substitutes for confirmation,
    // even if the missing seat is in another ring than the signer.
    view.seats.insert(id, FerryState::Registered);
    view.seats.remove(&people[0].0.id);
    assert_eq!(
        RenewalSubmission::make(
            &view,
            &dir,
            spend,
            to,
            RENEWAL_FEE,
            WorkLevel::default(),
            super::tests::SPARSE_PLAN
        )
        .err(),
        Some(Error("unconfirmed or redeemed ferry seat"))
    );
    assert!(
        Projection::Registration(Vec::new())
            .check_counts(1, 1)
            .is_err()
    );
    assert!(
        Projection::from_bytes(&Projection::Registration(vec![pass; BATCH_SIZE + 1]).bytes())
            .is_err()
    );
    assert!(Projection::from_bytes(&[5]).is_err());
    Ok(())
}

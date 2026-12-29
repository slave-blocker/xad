//! The caller explicitly chooses either a ferry plan or a signed public
//! transfer. A ferry retry reuses its exact registration payment.
use super::*;
use crate::transaction::{FerryRoster, FerrySeat, RenewalSubmission};

pub struct RenewalPlan {
    seat: FerrySeat,
    recipient: Address,
    fee: u64,
    registration: Option<Transaction>,
}

impl Wallet {
    /// Renew one receipt without a ferry. Relaying this transaction reveals
    /// the converted receipt value, fee and net payment to anyone who sees it.
    pub fn renew_public(
        &self,
        chain: &Ledger,
        id: OutputId,
        recipient: Address,
        fee: u64,
    ) -> Result<Transaction> {
        let spend = self.renewal_spend(chain, id, fee)?;
        require(
            spend.units(chain.next_scale())? > fee,
            "renewal does not cover fee",
        )?;
        let ring = crate::select::renewal_ring(
            || chain.ordinary_outputs(),
            id,
            chain.next_height(),
            chain.next_spend_ages(),
            &mut OsRng,
        )?;
        transaction::renew_public(
            chain,
            spend,
            ring,
            recipient,
            fee,
            self.work_level,
            &mut OsRng,
        )
    }

    /// Start a self-funded or sponsored renewal. A confirmed registration
    /// can be reused without authorizing another payment.
    pub fn renew(
        &self,
        chain: &Ledger,
        id: OutputId,
        recipient: Address,
        fee: u64,
        payer: &Wallet,
        registration_fee: u64,
    ) -> Result<RenewalPlan> {
        let seat = FerrySeat::for_output(chain, id)?;
        let spend = self.renewal_spend(chain, id, fee)?;
        require(
            spend.units(chain.next_scale())? > fee,
            "renewal does not cover fee",
        )?;
        let registration = if chain.ferry_registered(id) {
            None
        } else {
            require(
                chain.can_register_for_matching(),
                "no remaining ferry snapshot before expiry",
            )?;
            let pass = transaction::FerryReservation::new(chain, &spend)?;
            Some(payer.register_ferry(chain, vec![pass], registration_fee)?)
        };
        Ok(RenewalPlan {
            seat,
            recipient,
            fee,
            registration,
        })
    }
}

impl RenewalPlan {
    pub fn seat(&self) -> FerrySeat {
        self.seat
    }

    pub fn registration(&self) -> Option<&Transaction> {
        self.registration.as_ref()
    }

    pub fn sign(
        &self,
        owner: &Wallet,
        chain: &Ledger,
        roster: &FerryRoster,
    ) -> Result<RenewalSubmission> {
        self.seat.check(chain)?;
        owner.sign_ferry(chain, roster, self.seat.output(), self.recipient, self.fee)
    }
}

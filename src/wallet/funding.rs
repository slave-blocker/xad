use super::*;
use crate::node::Node;
use crate::protocol::Strand;
use crate::transaction::{
    FundingInvoice, FundingProof,
    fail_stop::funding::{self, Target},
};

impl Wallet {
    pub fn funding_invoice(&self) -> FundingInvoice {
        FundingInvoice::new(&self.account, &mut OsRng)
    }

    /// Only the creating transaction was checked. This is a subset of the
    /// regular wallet balance, with no assertion about earlier transactions.
    pub fn funded_coins(&self, node: &Node, strand: Strand) -> Result<Vec<Coin>> {
        let chain = node.ledger(strand);
        let records = node.funding_records(strand)?;
        let available = AvailableRings::new(chain);
        let mut coins = Vec::new();
        for &id in records {
            let Some(output) = chain.output(id) else {
                continue;
            };
            let Some(opening) = output.open(&self.account, strand, Role::Ordinary) else {
                continue;
            };
            if spent_at(chain, &opening).is_some() {
                continue;
            }
            let amount = output
                .scale()
                .value_at(opening.amount, chain.next_scale())?;
            coins.push(available.coin(id, amount)?);
        }
        Ok(coins)
    }

    pub fn send_funded(
        &self,
        node: &Node,
        strand: Strand,
        invoice: FundingInvoice,
        amount: u64,
        fee: u64,
    ) -> Result<(Transaction, FundingProof)> {
        self.proven_payment(node.ledger(strand), Target::Invoice(invoice), amount, fee)
    }

    /// Works offline with a local ledger, whether or not its node caches proofs.
    pub fn send_with_proof(
        &self,
        chain: &Ledger,
        recipient: Address,
        amount: u64,
        fee: u64,
    ) -> Result<(Transaction, FundingProof)> {
        self.proven_payment(chain, Target::Address(recipient), amount, fee)
    }

    fn proven_payment(
        &self,
        chain: &Ledger,
        recipient: Target,
        amount: u64,
        fee: u64,
    ) -> Result<(Transaction, FundingProof)> {
        let (spends, change) = self.payment_inputs(chain, amount, fee)?;
        let mut targets = vec![(recipient, amount)];
        if change > 0 {
            targets.push((Target::Address(self.address()), change));
        }
        funding::pay(chain, &spends, targets, fee, self.work_level, &mut OsRng)
    }
}

impl Wallet {
    /// Sign only the assigned group from the current confirmed snapshot.
    pub fn renewal_submission(
        &self,
        chain: &Ledger,
        id: OutputId,
    ) -> Result<transaction::RenewalSubmission> {
        self.renewal_submission_to(chain, id, self.address())
    }

    /// Send the entire converted receipt less the default fee.
    pub fn renewal_submission_to(
        &self,
        chain: &Ledger,
        id: OutputId,
        recipient: Address,
    ) -> Result<transaction::RenewalSubmission> {
        self.renewal_submission_to_with_fee(chain, id, recipient, transaction::RENEWAL_FEE)
    }

    /// The selected fee is public. The recipient receives the converted
    /// amount less this fee in a single output and can be offline.
    pub fn renewal_submission_to_with_fee(
        &self,
        chain: &Ledger,
        id: OutputId,
        recipient: Address,
        fee: u64,
    ) -> Result<transaction::RenewalSubmission> {
        let roster = chain
            .matched_ferry(id)?
            .ok_or(Error("waiting for a matched ferry"))?;
        self.sign_ferry(chain, &roster, id, recipient, fee)
    }

    /// Authorize registration without handing a sponsor any spending authority.
    pub fn ferry_reservation(
        &self,
        chain: &Ledger,
        id: OutputId,
    ) -> Result<transaction::FerryReservation> {
        let spend = self.renewal_spend(chain, id, transaction::RENEWAL_FEE)?;
        transaction::FerryReservation::new(chain, &spend)
    }

    /// Pay from this wallet's current-period funds. The old receipts stay
    /// untouched until their owners independently sign the actual ferry.
    pub fn register_ferry(
        &self,
        chain: &Ledger,
        mut seats: Vec<transaction::FerryReservation>,
        fee: u64,
    ) -> Result<Transaction> {
        require(
            chain.can_register_for_matching(),
            "no remaining ferry snapshot before expiry",
        )?;
        require(
            (1..=transaction::BATCH_SIZE).contains(&seats.len()),
            "expected 1 to 64 ferry registrations",
        )?;
        transaction::check_payment_fee(fee, seats.len())?;
        seats.sort_unstable_by_key(transaction::FerryReservation::output);
        let (inputs, change) = self.payment_inputs(chain, 1, fee)?;
        let amount = change.checked_add(1).ok_or(Error("change overflow"))?;
        transaction::build_payment(
            chain,
            &chain.decoys(),
            &inputs,
            &mut [Payment::ordinary(self.address(), amount)],
            fee,
            self.work_level,
            Some(seats),
            &mut OsRng,
        )
    }

    pub fn check_ferry(&self, chain: &Ledger, id: OutputId, fee: u64) -> Result<()> {
        require(
            chain.ferry_registered(id),
            "unconfirmed or redeemed ferry seat",
        )?;
        let spend = self.renewal_spend(chain, id, fee)?;
        require(
            spend.units(chain.next_scale())? > fee,
            "renewal does not cover fee",
        )
    }

    pub fn sign_ferry(
        &self,
        chain: &Ledger,
        roster: &transaction::FerryRoster,
        id: OutputId,
        recipient: Address,
        fee: u64,
    ) -> Result<transaction::RenewalSubmission> {
        let spend = self.renewal_spend(chain, id, fee)?;
        transaction::RenewalSubmission::for_roster(
            chain,
            roster,
            spend,
            recipient,
            fee,
            self.work_level,
        )
    }

    pub(crate) fn renewal_spend(&self, chain: &Ledger, id: OutputId, fee: u64) -> Result<Spend> {
        transaction::check_fee_bounds(fee, transaction::RENEWAL_FEE)?;
        require(
            older_period(chain.first_height(), chain.next_height())
                == Some(previous_period(id.height)),
            "renewal requires an output from the previous retained period",
        )?;
        let output = chain.output(id).ok_or(Error("missing renewal output"))?;
        let opening = output
            .open(&self.account, chain.strand(), Role::Ordinary)
            .ok_or(Error("not a wallet receipt"))?;
        require(
            spent_at(chain, &opening).is_none(),
            "already spent renewal receipt",
        )?;
        Ok(Spend {
            id,
            action: Action::Ordinary,
            opening,
        })
    }
}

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
    /// One of the 63 independent contributions. Never send the source ID.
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
        self.renewal_submission_to_with_fee(chain, id, recipient, transaction::PAYMENT_FEE)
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
        let spend = self.renewal_spend(chain, id, fee)?;
        transaction::RenewalSubmission::for_coin(chain, spend, recipient, fee, self.work_level)
    }

    /// The last sender signs the collector's prefix for exactly one parent.
    pub fn renewal_lid(
        &self,
        chain: &Ledger,
        id: OutputId,
        recipient: Address,
        fee: u64,
        prefix: Hash,
    ) -> Result<transaction::PendingLid> {
        let spend = self.renewal_spend(chain, id, fee)?;
        transaction::PendingLid::for_coin(chain, spend, recipient, fee, self.work_level, prefix)
    }

    /// Reserve an old receipt without choosing its ring partners in advance.
    /// The role, bid, recipient and work level cannot be set by the collector.
    pub fn reserve_ferry(
        &self,
        chain: &Ledger,
        id: OutputId,
        round: Hash,
        recipient: Address,
        fee: u64,
        lid: bool,
    ) -> Result<transaction::FerryBooking> {
        let spend = self.renewal_spend(chain, id, fee)?;
        transaction::FerryBooking::new(chain, &spend, round, recipient, fee, self.work_level, lid)
    }

    pub(crate) fn renewal_spend(&self, chain: &Ledger, id: OutputId, fee: u64) -> Result<Spend> {
        check_fee(fee)?;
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

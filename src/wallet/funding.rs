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
        let enough = crate::select::has_ring(chain.ordinary_outputs(), chain.next_height());
        let mut coins = Vec::new();
        for &id in records {
            let Some(output) = chain.output(id) else {
                continue;
            };
            let Some(opening) = output.open(&self.account, strand, Role::Ordinary) else {
                continue;
            };
            if chain.spent(&key_image(opening.secret).compress()) {
                continue;
            }
            let amount = output
                .scale()
                .value_at(opening.amount, chain.next_scale())?;
            coins.push(Coin {
                id,
                amount,
                spendable: amount > 0 && enough && id.eligible(chain.next_height()),
                last_spend_height: expiry(id.height)?,
            });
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
        funding::pay(chain, &spends, targets, fee, &mut OsRng)
    }
}

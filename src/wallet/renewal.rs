//! Renew one older receipt using the owner's keys and passive decoys.
use super::*;

impl Wallet {
    /// Renew privately to this wallet or another one-time destination.
    /// The public fee and known sources can still imply the amount.
    pub fn renew(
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
        transaction::renew_solo(
            chain,
            spend,
            ring,
            recipient,
            fee,
            self.work_level,
            &mut OsRng,
        )
    }

    fn renewal_spend(&self, chain: &Ledger, id: OutputId, fee: u64) -> Result<Spend> {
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

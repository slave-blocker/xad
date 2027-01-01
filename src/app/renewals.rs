use super::*;
use xad::protocol::OutputId;

impl Console {
    pub(super) fn renew(&mut self, args: &[&str]) -> Result<()> {
        let [name, s, height, index, terms @ ..] = args else {
            return Err(Error(
                "expected renew NAME STRAND HEIGHT INDEX [TO] [fee FEE]",
            ));
        };
        let chain = self.network.node(self.selected)?.ledger(strand(s)?);
        let id = OutputId {
            height: retained(chain, height)?,
            index: amount(index)?
                .try_into()
                .map_err(|_| Error("invalid output index"))?,
        };
        let wallet = self.wallet(name)?;
        let (recipient, fee) = self.renewal_terms(wallet, terms)?;
        let tx = wallet.renew(chain, id, recipient, fee)?;
        let txid = tx.id();
        self.network.submit(self.selected, tx)?;
        println!(
            "Submitted private renewal {}. Fee {fee} atoms.",
            mining::hex(&txid)
        );
        Ok(())
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/app/renewals.rs");

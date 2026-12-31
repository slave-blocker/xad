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

#[test]
fn private_renewal_is_the_only_wallet_command() -> Result<()> {
    let mut console = Console::new()?;
    assert!(HELP.contains("  renew NAME"));
    assert_eq!(
        console.command(&["renew"]),
        Err(Error(
            "expected renew NAME STRAND HEIGHT INDEX [TO] [fee FEE]"
        ))
    );
    for command in ["renew-public", "renew-ferry", "renew-share", "ferry"] {
        assert!(!HELP.contains(command));
        assert!(
            console
                .command(&[command, "missing", "0", "1", "0"])
                .is_err()
        );
    }
    assert!(
        console
            .command(&["renew", "missing", "8", "1", "0"])
            .is_err()
    );
    assert!(console.engine.is_none());
    Ok(())
}

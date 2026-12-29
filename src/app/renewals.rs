use super::*;
use xad::transaction::FerryRoster;

fn digest(hex: &str) -> Result<xad::Hash> {
    mining::decode(hex, 32)?
        .try_into()
        .map_err(|_| Error("expected 32-byte identifier"))
}

impl Console {
    pub(super) fn renew(&mut self, words: &[&str]) -> Result<()> {
        let node = self.network.node(self.selected)?;
        match words {
            ["renew-public", name, s, height, index, args @ ..] => {
                let chain = node.ledger(strand(s)?);
                let id = ferries::source(chain, height, index)?;
                let wallet = self.wallet(name)?;
                let (recipient, fee) = self.renewal_terms(wallet, args)?;
                let tx = wallet.renew_public(chain, id, recipient, fee)?;
                let s = chain.strand();
                let gross = tx.migration();
                let net = gross - fee;
                let txid = tx.id();
                self.network.submit(self.selected, tx)?;
                self.stop_ferry_after_public(name, s, id);
                println!(
                    "Submitted public renewal {}. Anyone who sees it can read {gross} atoms before fees, a {fee}-atom fee and {net} atoms delivered on confirmation.",
                    mining::hex(&txid)
                );
            }
            ["renew-public", ..] => {
                return Err(Error(
                    "expected renew-public NAME STRAND HEIGHT INDEX [TO] [fee FEE] (reveals the amount)",
                ));
            }
            ["renew-share", name, s, height, index, args @ ..] => {
                let chain = node.ledger(strand(s)?);
                let id = ferries::source(chain, height, index)?;
                self.check_unreserved(chain.strand(), id)?;
                let wallet = self.wallet(name)?;
                let submission = if let ["roster", hex, terms @ ..] = args {
                    let roster = FerryRoster::from_bytes(&mining::decode(hex, 8 * 1024)?)?;
                    let (recipient, fee) = self.renewal_terms(wallet, terms)?;
                    wallet.sign_ferry(chain, &roster, id, recipient, fee)?
                } else {
                    let (recipient, fee) = self.renewal_terms(wallet, args)?;
                    wallet.renewal_submission_to_with_fee(chain, id, recipient, fee)?
                };
                self.record_signed(self.selected, chain.strand(), id, chain.period_anchor());
                println!("{}", mining::hex(&submission.bytes()));
            }
            ["renew-add", hex] => {
                let submission = RenewalSubmission::from_bytes(&mining::decode(hex, 32 * 1024)?)?;
                let strand = submission.strand();
                let directory = submission.directory();
                let key = (self.selected, strand, directory);
                let chain = node.ledger(strand);
                let batch = if let Some(batch) = self.renewals.get_mut(&key) {
                    batch.append(chain, submission)?;
                    batch
                } else {
                    if self.renewals.len() >= 32 {
                        return Err(Error("local renewal queue full"));
                    }
                    let mut batch = RenewalBatch::new(directory);
                    batch.append(chain, submission)?;
                    self.renewals.entry(key).or_insert(batch)
                };
                println!(
                    "Directory {}   {} of {BATCH_SIZE} checked",
                    mining::hex(&directory),
                    batch.count()
                );
            }
            ["renew-close", s, hex] => {
                let key = (self.selected, strand(s)?, digest(hex)?);
                let batch = self
                    .renewals
                    .get_mut(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                batch.close(node.ledger(key.1))?;
                println!("Closed batch {}", mining::hex(&batch.commitment()?));
                self.ferry_outcome(key, true);
            }
            ["renew-submit", s, hex] => {
                self.submit_batch((self.selected, strand(s)?, digest(hex)?))?;
            }
            ["renew-drop", s, hex] => {
                let key = (self.selected, strand(s)?, digest(hex)?);
                let batch = self
                    .renewals
                    .remove(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                if batch.count() == BATCH_SIZE && batch.commitment().is_err() {
                    self.ferry_outcome(key, false);
                }
            }
            _ => return Err(Error("invalid renewal command")),
        }
        Ok(())
    }

    pub(super) fn submit_batch(&mut self, key: (Peer, Strand, xad::Hash)) -> Result<()> {
        let chain = self.network.node(key.0)?.ledger(key.1);
        let batch = self
            .renewals
            .get(&key)
            .ok_or(Error("unknown renewal directory"))?;
        let tx = batch.settle(chain)?;
        let total = tx.scale().format_xad(tx.migration().into());
        let txid = tx.id();
        let height = chain.next_height();
        self.network.submit(key.0, tx)?;
        self.ferry_submitted(key, height, txid);
        println!(
            "Batch total {total} across {BATCH_SIZE} renewals. Prepare work after public relay."
        );
        Ok(())
    }
}

#[test]
fn renewal_console_rejects_missing_state_and_malformed_messages() -> Result<()> {
    let mut console = Console::new()?;
    let id = "11".repeat(32);
    for command in [
        &["renew-add", "00"][..],
        &["renew-public", "missing", "0", "1"],
        &["renew-public", "missing", "0", "1", "0"],
        &["renew-public", "missing", "8", "1", "0", "fee", "2"],
        &["renew-close", "0", "00"],
        &["renew-close", "0", &id],
        &["renew-submit", "0", &id],
        &["renew-drop", "0", &id],
        &["renew-share", "missing", "0", "1", "0", "roster", "00"],
    ] {
        assert!(console.command(command).is_err());
    }
    assert!(console.renewals.is_empty());
    assert!(console.engine.is_none());
    Ok(())
}

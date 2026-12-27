use super::*;

fn digest(hex: &str) -> Result<xad::Hash> {
    mining::decode(hex, 32)?
        .try_into()
        .map_err(|_| Error("expected 32-byte identifier"))
}

impl Console {
    pub(super) fn renew(&mut self, words: &[&str]) -> Result<()> {
        let node = self.network.node(self.selected)?;
        match words {
            [
                cmd @ ("renew-share" | "renew-lid"),
                name,
                s,
                height,
                index,
                args @ ..,
            ] => {
                let chain = node.ledger(strand(s)?);
                let id = xad::protocol::OutputId {
                    height: retained(chain, height)?,
                    index: amount(index)?
                        .try_into()
                        .map_err(|_| Error("invalid output index"))?,
                };
                self.check_unreserved(chain.strand(), id)?;
                let wallet = self.wallet(name)?;
                if *cmd == "renew-lid" {
                    let [prefix, destination @ ..] = args else {
                        return Err(Error("missing renewal prefix"));
                    };
                    let (recipient, fee) = self.renewal_terms(wallet, destination)?;
                    let pending = wallet.renewal_lid(chain, id, recipient, fee, digest(prefix)?)?;
                    let member = pending.lid().id();
                    println!("Member {}", mining::hex(&member));
                    println!("{}", mining::hex(&pending.lid().bytes()));
                    self.pending_lids
                        .insert((name.to_string(), member), pending);
                } else {
                    let (recipient, fee) = self.renewal_terms(wallet, args)?;
                    let submission =
                        wallet.renewal_submission_to_with_fee(chain, id, recipient, fee)?;
                    println!("{}", mining::hex(&submission.bytes()));
                }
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
            ["renew-prefix", s, hex] => {
                let key = (self.selected, strand(s)?, digest(hex)?);
                let batch = self
                    .renewals
                    .get(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                println!("{}", mining::hex(&batch.prefix()?));
            }
            ["renew-close", hex] => {
                let lid = RenewalLid::from_bytes(&mining::decode(hex, 32 * 1024)?)?;
                let key = (self.selected, lid.strand(), lid.directory());
                let batch = self
                    .renewals
                    .get_mut(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                batch.close(node.ledger(key.1), lid)?;
                println!("Closed batch {}", mining::hex(&batch.commitment()?));
            }
            ["renew-release", name, id, hex] => {
                let key = (name.to_string(), digest(id)?);
                let pending = self
                    .pending_lids
                    .get(&key)
                    .ok_or(Error("unknown sender share"))?;
                let request = RenewalRequest::from_bytes(&mining::decode(hex, 32 * 1024)?)?;
                let reply = pending.release(&request, node, engine(&mut self.engine)?)?;
                println!("{}", mining::hex(&reply.bytes()));
            }
            ["renew-forget", name, id] => {
                self.pending_lids
                    .remove(&(name.to_string(), digest(id)?))
                    .ok_or(Error("unknown sender share"))?;
            }
            ["renew-request", s, hex] => {
                let key = (self.selected, strand(s)?, digest(hex)?);
                let batch = self
                    .renewals
                    .get(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                batch.commitment_at(node.ledger(key.1))?;
                let Some((peer, mining::Work::Won(solution))) = &self.merge else {
                    return Err(Error("no winning ticket"));
                };
                if *peer != self.selected {
                    return Err(Error("ticket belongs to another node"));
                }
                println!("{}", mining::hex(&batch.request(solution)?.bytes()));
            }
            ["renew-reply", s, hex, reply] => {
                let key = (self.selected, strand(s)?, digest(hex)?);
                let batch = self
                    .renewals
                    .get_mut(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                batch.commitment_at(node.ledger(key.1))?;
                let reply = RenewalReply::from_bytes(&mining::decode(reply, 256)?)?;
                batch.add_reply(reply)?;
                println!("Lid opened");
            }
            [cmd @ ("renew-submit" | "renew-drop"), s, hex] => {
                let directory = digest(hex)?;
                let key = (self.selected, strand(s)?, directory);
                let batch = self
                    .renewals
                    .get(&key)
                    .ok_or(Error("unknown renewal directory"))?;
                if *cmd == "renew-submit" {
                    let tx = batch.settle(node.ledger(key.1))?;
                    let total = tx.scale().format_xad(tx.migration().into());
                    self.network.submit(self.selected, tx)?;
                    println!("Batch total {total} across {BATCH_SIZE} renewals.");
                } else {
                    self.renewals.remove(&key);
                }
            }
            _ => return Err(Error("invalid renewal command")),
        }
        Ok(())
    }
}

#[test]
fn renewal_console_rejects_missing_state_and_malformed_messages() -> Result<()> {
    let mut console = Console::new()?;
    let id = "11".repeat(32);
    for command in [
        &["renew-close", "00"][..],
        &["renew-prefix", "0", &id],
        &["renew-request", "0", &id],
        &["renew-release", "alice", &id, "00"],
        &["renew-reply", "0", &id, "00"],
        &["renew-submit", "0", &id],
        &["renew-forget", "alice", &id],
        &["merge", "finish", "alice"],
    ] {
        assert!(console.command(command).is_err());
    }
    assert!(console.renewals.is_empty() && console.pending_lids.is_empty());
    assert!(console.engine.is_none());
    Ok(())
}

//! Only public daemon data crosses the console boundary. Ticket signing
//! keys stay in the process that owns the selected node.
use super::{Console, engine, now};
use rand_core::OsRng;
use std::fmt::Write;
use xad::ticket::Solution;
use xad::ticket::monero::{Job, MergeRequest};
use xad::{Error, Result};

pub(super) enum Work {
    Requested(MergeRequest),
    Loaded(Job),
    Won(Solution),
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").expect("writing to a string");
    }
    result
}

pub(super) fn decode(text: &str, limit: usize) -> Result<Vec<u8>> {
    let invalid = Error("invalid or oversized hexadecimal input");
    if text.len() > limit * 2
        || text.len() % 2 != 0
        || !text.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(invalid);
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| invalid))
        .collect()
}

impl Console {
    pub(super) fn mining(&mut self, words: &[&str]) -> Result<()> {
        let local = self.selected;
        if self.network.node(local)?.halt_proof().is_some() {
            return Err(Error("mining halted by verified safety proof"));
        }
        match words {
            ["prepare", seed] => {
                let seed = decode(seed, 32)?
                    .try_into()
                    .map_err(|_| Error("expected 32-byte seed"))?;
                self.reclose_ferries();
                let node = self.network.node(local)?;
                let mut request = MergeRequest::new(node.tips(), seed, &mut OsRng);
                #[cfg(feature = "paid-checkpoints")]
                request.bind_checkpoint(node)?;
                let closed = self
                    .renewals
                    .iter()
                    .filter(|((peer, _, _), _)| *peer == local)
                    .filter_map(|((_, strand, _), batch)| {
                        batch.commitment_at(node.ledger(*strand)).ok()
                    });
                let groups = node.renewal_candidates(closed);
                if !groups.is_empty() {
                    request.bind_renewals(groups)?;
                }
                println!(
                    "Aux {} {}",
                    hex(&MergeRequest::chain_id()),
                    hex(&request.commitment())
                );
                self.merge = Some((local, Work::Requested(request)));
            }
            ["load", difficulty, block, hashing] => {
                let digits = difficulty.strip_prefix("0x").unwrap_or(difficulty);
                let difficulty = u128::from_str_radix(digits, 16)
                    .map_err(|_| Error("invalid Monero difficulty"))?;
                let block = decode(block, 32 * 1024 * 1024)?;
                let hashing = decode(hashing, 96)?;
                let pending = self
                    .merge
                    .take_if(|(id, work)| *id == local && matches!(work, Work::Requested(_)));
                let Some((_, Work::Requested(request))) = pending else {
                    return Err(Error("prepare a merge request on this node first"));
                };
                let job = request.prepare(block, &hashing, difficulty)?;
                self.merge = Some((local, Work::Loaded(job)));
            }
            ["try", wallet, nonce] => {
                self.try_nonce(
                    wallet,
                    nonce.parse().map_err(|_| Error("invalid Monero nonce"))?,
                )?;
            }
            ["finish", wallet] => {
                self.wallet(wallet)?;
                let held = self
                    .merge
                    .take_if(|(peer, work)| *peer == local && matches!(work, Work::Won(_)));
                let Some((_, Work::Won(solution))) = held else {
                    return Err(Error("no winning ticket on this node"));
                };
                self.finish_win(wallet, solution)?;
            }
            _ => return Err(Error("expected merge prepare, load, try or finish")),
        }
        Ok(())
    }

    fn try_nonce(&mut self, wallet: &str, nonce: u32) -> Result<()> {
        self.wallet(wallet)?;
        let local = self.selected;
        let targets = self.network.node(local)?.difficulties()?;
        let Some((id, Work::Loaded(job))) = &mut self.merge else {
            return Err(Error("load a Monero template first"));
        };
        if *id != local {
            return Err(Error("merge job belongs to another node"));
        }
        let engine = engine(&mut self.engine)?;
        let result = job.attempt(nonce, &targets, engine)?;
        println!("Work {}", hex(&result.digest));
        println!(
            "Monero {}",
            result.monero.as_deref().map_or_else(|| "-".into(), hex)
        );
        if let Some(solution) = result.xad {
            self.merge = None;
            let covered: Vec<_> = self
                .renewals
                .iter()
                .filter(|((peer, strand, _), batch)| {
                    *peer == local && *strand == solution.strand() && batch.covers(&solution)
                })
                .map(|(key, _)| *key)
                .collect();
            for &key @ (_, strand, directory) in &covered {
                match self.open_ferry(key, &solution) {
                    Ok(true) => println!(
                        "Ferry {} submitted. Use merge finish when public.",
                        hex(&directory)
                    ),
                    Err(error) => eprintln!(
                        "Ticket held. Ferry {} was not submitted ({error}).",
                        hex(&directory)
                    ),
                    Ok(false) => println!(
                        "Winning ticket held. Use renew-request {} {}",
                        strand.index(),
                        hex(&directory)
                    ),
                }
            }
            if !covered.is_empty() {
                self.merge = Some((local, Work::Won(solution)));
            } else {
                self.finish_win(wallet, solution)?;
            }
        } else {
            println!("XAD -");
        }
        Ok(())
    }

    fn finish_win(&mut self, wallet: &str, solution: Solution) -> Result<()> {
        let local = self.selected;
        let time = now()?;
        let miner = self.wallet(wallet)?.address();
        let block = self.network.assemble(local, solution, time, miner)?;
        let strand = block.strand().index();
        let height = block.number();
        self.network
            .node_mut(local)?
            .accept(block, engine(&mut self.engine)?, time)?;
        println!("XAD {strand} {height}");
        Ok(())
    }
}

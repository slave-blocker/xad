//! Console access to the selected node's optional local checkpoint.
use super::{Console, amount, files, mining};
use xad::node::Node;
use xad::{Error, Result};

pub(super) fn help() {
    println!(
        "  zerosync                           Show the verified eight-strand checkpoint
  zerosync sync                      Sync from the peer with the most verified SHA-256d work
  zerosync fetch ID                  Check a linked peer's receipt against local history
  zerosync export NAME | zerosync import NAME
                                     Save or check {}/zerosync/NAME.packet",
        files::DATA_DIR
    );
    println!(
        "  window zerosync STRAND|all HEIGHTS|full
                                     Keep proof slaves for {} masters by default
                                     Live receipts and boundary proofs stay available",
        xad::ledger::DEFAULT_ZEROSYNC_WINDOW
    );
    #[cfg(feature = "zerosync-prover")]
    println!(
        "  zerosync conserve WALLET NAME [MAX]  Prove up to MAX public rows (default 20)
  zerosync prove WALLET [NAME]        Include NAME.audit in the next checkpoint"
    );
}

pub(super) fn status(node: &Node) {
    if let Some(settled) = node.settled_checkpoint() {
        println!(
            "Settled checkpoint {}   cumulative SHA-256d work 0x{}",
            mining::hex(&settled.id()),
            mining::hex(settled.chainwork()),
        );
        if let Ok(rows) = node.unproved_conservation() {
            println!(
                "Unproved conservation rows   {rows}   heights {:?}",
                settled.conservation_heights()
            );
        }
        match node.uncheckpointed_masters() {
            Ok(count) => println!(
                "Uncovered masters across all strands   {count}   minimum for next proof {}",
                xad::zerosync::MIN_CHECKPOINT_MASTERS
            ),
            Err(error) => println!("Cannot count uncovered masters ({error})"),
        }
    }
    if let Some(proof) = node.zerosync() {
        let position = if proof.is_current(node) {
            "current"
        } else {
            "earlier checkpoint"
        };
        println!(
            "SHA-256d work 0x{}   bits {}   next {}",
            mining::hex(proof.chainwork()),
            proof.difficulty_bits(),
            proof.next_difficulty_bits()
        );
        println!(
            "ZeroSync verified ({position})   checkpoints {}   heights {:?}   {} bytes",
            proof.checkpoints(),
            proof.heights(),
            proof.as_bytes().len()
        );
    } else {
        println!("ZeroSync   no verified receipt");
    }
}

impl Console {
    pub(super) fn zerosync(&mut self, words: &[&str]) -> Result<()> {
        let local = self.selected;
        let before = self.network.node(local)?.zerosync().map(|p| p.id());
        match words {
            [] => (),
            ["sync"] => {
                if self.network.node(local)?.retained_work()? == 0 {
                    println!(
                        "After a cut, sync trusts the strongest available settled SHA-256d history for discarded data and rechecks retained blocks."
                    );
                }
                if let Some(peer) = self.network.synchronize_zerosync(
                    local,
                    super::engine(&mut self.engine)?,
                    super::now()?,
                )? {
                    println!("Checked peer {peer}");
                } else {
                    println!("No preferred checkpoint offered");
                }
            }
            ["fetch", id] => {
                if !self.network.fetch_zerosync(local, amount(id)?)? {
                    println!("No preferred checkpoint offered");
                }
            }
            ["import", name] => {
                let wire = files::import_checkpoint(name)?;
                if !self.network.node_mut(local)?.import_zerosync(&wire)? {
                    println!("Kept the preferred checkpoint");
                }
            }
            ["export", name] => {
                let proof = self
                    .network
                    .node(local)?
                    .zerosync()
                    .ok_or(Error("no verified ZeroSync receipt"))?;
                files::export_checkpoint(name, proof)?;
                println!("Saved {}/zerosync/{name}.packet", files::DATA_DIR);
            }
            #[cfg(feature = "zerosync-prover")]
            ["conserve", wallet, name, args @ ..] if args.len() <= 1 => {
                let address = self.wallet(wallet)?.address();
                let limit = args
                    .first()
                    .map(|n| amount(n))
                    .transpose()?
                    .unwrap_or(xad::zerosync::MIN_CHECKPOINT_MASTERS);
                conserve(self.network.node(local)?, address, name, limit)?;
            }
            #[cfg(feature = "zerosync-prover")]
            ["prove", wallet, args @ ..] if args.len() <= 1 => {
                let address = self.wallet(wallet)?.address();
                prove(
                    self.network.node_mut(local)?,
                    address,
                    args.first().copied(),
                )?;
            }
            #[cfg(not(feature = "zerosync-prover"))]
            ["prove" | "conserve", ..] => {
                return Err(Error("start ./zerosync/run.sh shell for CPU proving"));
            }
            _ => return Err(Error("invalid zerosync command, type help")),
        }
        if !matches!(words, ["sync"])
            && before != self.network.node(local)?.zerosync().map(|p| p.id())
        {
            self.network.relay_zerosync(local)?;
        }
        let node = self.network.node(local)?;
        status(node);
        if let Some(proof) = node.zerosync() {
            println!("SHA-256d checkpoint ID   {}", mining::hex(&proof.id()));
            match node.proof_terms() {
                Ok((covered, atoms)) => println!(
                    "New coverage   ZeroSync {}   conservation {}\nClaimable on strand {}   ZeroSync {} atoms   conservation {} atoms",
                    covered.checkpoint(),
                    covered.conservation(),
                    proof.paying_strand().index(),
                    atoms.checkpoint(),
                    atoms.conservation()
                ),
                Err(error) => println!("No eligible checkpoint ({error})"),
            }
        }
        println!("Native retained work   {}", node.retained_work()?);
        Ok(())
    }
}

#[cfg(feature = "zerosync-prover")]
fn conserve(node: &Node, address: xad::output::Address, name: &str, limit: u64) -> Result<()> {
    files::conservation_target(name)?;
    let request = node.conservation_request(address, limit)?;
    let server = std::env::var_os("RISC0_SERVER_PATH")
        .ok_or(Error("start the console with ./zerosync/run.sh shell"))?;
    println!(
        "Proving conservation for {} masters on CPU.",
        request.masters()
    );
    let (wire, report) = request.prove(&files::guest()?, server).map_err(|error| {
        eprintln!("{error:#}");
        Error("conservation proving failed")
    })?;
    files::export_conservation(name, &wire)?;
    println!(
        "Saved {}/zerosync/{name}.audit in {:?}. Include it with zerosync prove WALLET {name}.",
        files::DATA_DIR,
        report.proving
    );
    Ok(())
}

#[cfg(feature = "zerosync-prover")]
fn prove(node: &mut Node, address: xad::output::Address, contribution: Option<&str>) -> Result<()> {
    let request = match contribution {
        Some(name) => node.combined_request(address, &files::import_conservation(name)?)?,
        None => node.zerosync_request(address)?,
    };
    let guest = files::guest()?;
    let server = std::env::var_os("RISC0_SERVER_PATH")
        .ok_or(Error("start the console with ./zerosync/run.sh shell"))?;
    println!("Proving a frozen eight-strand view on CPU. This can take several minutes.");
    let (wire, report) = request.prove(&guest, server).map_err(|error| {
        eprintln!("{error:#}");
        Error("ZeroSync proving failed")
    })?;
    if !node.import_zerosync(&wire)? {
        println!("Kept the preferred checkpoint");
    }
    println!(
        "Nonce search {:?}   CPU proof {:?}",
        report.search, report.proving
    );
    Ok(())
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/app/zerosync.rs");

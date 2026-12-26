//! Console access to the selected node's optional local checkpoint.
use super::{Console, amount, files, mining};
use xad::node::Node;
use xad::{Error, Result};

pub(super) fn help() {
    println!(
        "  zerosync                           Show the verified eight-strand checkpoint
  zerosync fetch ID                  Check a linked peer's receipt against local history
  zerosync export NAME | zerosync import NAME
                                     Save or check a .xad-expiry/zerosync/NAME.packet"
    );
    #[cfg(feature = "zerosync-prover")]
    println!("  zerosync prove                     Prove the current view locally on CPU");
}

pub(super) fn status(node: &Node) {
    if let Some(proof) = node.zerosync() {
        let position = if proof.is_current(node) {
            "current"
        } else {
            "retained prefix"
        };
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
        match words {
            [] => (),
            ["fetch", id] => {
                if !self.network.fetch_zerosync(local, amount(id)?)? {
                    println!("No newer receipt offered");
                }
            }
            ["import", name] => {
                let wire = files::import_checkpoint(name)?;
                if !self.network.node_mut(local)?.import_zerosync(&wire)? {
                    println!("Verified receipt does not advance this view");
                }
            }
            ["export", name] => {
                let proof = self
                    .network
                    .node(local)?
                    .zerosync()
                    .ok_or(Error("no verified ZeroSync receipt"))?;
                files::export_checkpoint(name, proof)?;
                println!("Saved .xad-expiry/zerosync/{name}.packet");
            }
            #[cfg(feature = "zerosync-prover")]
            ["prove"] => prove(self.network.node_mut(local)?)?,
            #[cfg(not(feature = "zerosync-prover"))]
            ["prove"] => return Err(Error("start the CPU prover with ./zerosync/run.sh shell")),
            _ => return Err(Error("invalid zerosync command, type help")),
        }
        let node = self.network.node(local)?;
        status(node);
        if let Some(proof) = node.zerosync() {
            println!("SHA-256d checkpoint ID   {}", mining::hex(&proof.id()));
        }
        println!("Native retained work   {}", node.retained_work()?);
        Ok(())
    }
}

#[cfg(feature = "zerosync-prover")]
fn prove(node: &mut Node) -> Result<()> {
    let request = node.zerosync_request()?;
    let guest = files::guest()?;
    let server = std::env::var_os("RISC0_SERVER_PATH")
        .ok_or(Error("start the console with ./zerosync/run.sh shell"))?;
    println!("Proving a frozen eight-strand view on CPU. This can take several minutes.");
    let (wire, report) = request.prove(&guest, server).map_err(|error| {
        eprintln!("{error:#}");
        Error("ZeroSync proving failed")
    })?;
    node.import_zerosync(&wire)?;
    println!(
        "Nonce search {:?}   CPU proof {:?}",
        report.search, report.proving
    );
    Ok(())
}

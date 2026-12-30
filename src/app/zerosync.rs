//! Console access to the selected node's optional local checkpoint.
use super::{Console, amount, files, mining};
use xad::node::Node;
use xad::{Error, Result};

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn proof_windows_are_independent_per_strand_and_node() -> Result<()> {
    use xad::protocol::{HISTORY_LIMIT, Strand};
    let mut console = Console::new()?;
    console.network.add(1, Node::new())?;
    console.command(&["window", "all", "720"])?;
    console.command(&["window", "zerosync", "all", "0"])?;
    console.command(&["window", "zerosync", "2", "full"])?;
    console.command(&["storage", "2"])?;
    assert!(
        console
            .command(&["window", "zerosync", "all", "691201"])
            .is_err()
    );
    for s in Strand::all() {
        let chain = console.network.node(0)?.ledger(s);
        assert_eq!(chain.slave_window(), 720);
        assert_eq!(
            chain.zerosync_window(),
            if s.index() == 2 { HISTORY_LIMIT } else { 0 }
        );
        assert_eq!(console.network.node(1)?.ledger(s).zerosync_window(), 4320);
    }
    Ok(())
}

pub(super) fn help() {
    println!(
        "  zerosync                           Show the verified eight-strand checkpoint
  zerosync sync                      Sync from the peer with the most verified SHA-256d work
  zerosync fetch ID                  Check a linked peer's receipt against local history
  zerosync export NAME | zerosync import NAME
                                     Save or check {}/zerosync/NAME.packet",
        files::DATA_DIR
    );
    #[cfg(feature = "paid-checkpoints")]
    println!(
        "  window zerosync STRAND|all HEIGHTS|full
                                     Keep proof slaves for {} masters by default
                                     Live receipts and boundary proofs stay available",
        xad::ledger::DEFAULT_ZEROSYNC_WINDOW
    );
    #[cfg(all(feature = "zerosync-prover", feature = "paid-checkpoints"))]
    println!("  zerosync prove WALLET              Prove for this public reward address");
    #[cfg(all(feature = "zerosync-prover", not(feature = "paid-checkpoints")))]
    println!("  zerosync prove                     Prove the current view locally on CPU");
}

pub(super) fn status(node: &Node) {
    #[cfg(feature = "paid-checkpoints")]
    if let Some(settled) = node.settled_checkpoint() {
        println!(
            "Settled checkpoint {}   cumulative SHA-256d work 0x{}",
            mining::hex(&settled.id()),
            mining::hex(settled.chainwork()),
        );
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
                #[cfg(feature = "paid-checkpoints")]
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
            #[cfg(all(feature = "zerosync-prover", feature = "paid-checkpoints"))]
            ["prove", wallet] => {
                let address = self.wallet(wallet)?.address();
                prove(self.network.node_mut(local)?, address)?;
            }
            #[cfg(all(feature = "zerosync-prover", not(feature = "paid-checkpoints")))]
            ["prove"] => prove(self.network.node_mut(local)?)?,
            #[cfg(all(not(feature = "zerosync-prover"), feature = "paid-checkpoints"))]
            ["prove"] | ["prove", _] => {
                return Err(Error(
                    "start ./zerosync/run.sh shell and use zerosync prove WALLET",
                ));
            }
            #[cfg(all(not(feature = "zerosync-prover"), not(feature = "paid-checkpoints")))]
            ["prove"] => {
                return Err(Error(
                    "start the CPU prover with ./zerosync/run.sh v2-shell",
                ));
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
            #[cfg(feature = "paid-checkpoints")]
            match node.paid_terms() {
                Ok((covered, atoms)) => println!(
                    "New coverage {covered} masters, claimable {atoms} atoms on strand {}",
                    proof.paying_strand().index()
                ),
                Err(error) => println!("No eligible checkpoint ({error})"),
            }
        }
        println!("Native retained work   {}", node.retained_work()?);
        Ok(())
    }
}

#[cfg(feature = "zerosync-prover")]
fn prove(
    node: &mut Node,
    #[cfg(feature = "paid-checkpoints")] address: xad::output::Address,
) -> Result<()> {
    let request = node.zerosync_request(
        #[cfg(feature = "paid-checkpoints")]
        address,
    )?;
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

//! Exercise the public XAD node and network APIs with real development blocks.
#![forbid(unsafe_code)]

#[path = "../tests/zerosync/fixture.rs"]
mod fixture;

use anyhow::{Result, ensure};
use std::path::Path;
use std::time::Instant;
use xad::network::Network;
use xad::node::Node;
use xad::ticket::RandomX;
use xad::zerosync::Checkpoint;

#[cfg(feature = "zerosync-prover")]
fn produce(node: &mut Node, path: &Path) -> Result<()> {
    use std::io::Write;
    let guest = std::fs::read(std::env::var("XAD_ZEROSYNC_GUEST")?)?;
    let request = node.zerosync_request()?;
    println!(
        "Proving a fresh view at native work {}",
        node.retained_work()?
    );
    let (wire, report) = request.prove(&guest, std::env::var("RISC0_SERVER_PATH")?)?;
    ensure!(node.import_zerosync(&wire)?, "unchanged receipt");
    let mut out = std::fs::File::create_new(path)?;
    out.write_all(&wire)?;
    out.sync_all()?;
    println!(
        "{} bytes   search {:?}   proof {:?}   {} user cycles   {} total cycles",
        wire.len(),
        report.search,
        report.proving,
        report.user_cycles,
        report.total_cycles
    );
    Ok(())
}

fn checkpoint(node: &mut Node, dir: &Path, file: &str, prove: bool) -> Result<()> {
    let path = dir.join(file);
    if prove {
        #[cfg(feature = "zerosync-prover")]
        return produce(node, &path);
        #[cfg(not(feature = "zerosync-prover"))]
        anyhow::bail!("enable zerosync-prover to generate receipts");
    }
    let bytes = std::fs::read(path)?;
    let start = Instant::now();
    ensure!(node.import_zerosync(&bytes)?);
    println!(
        "{} bytes   local verification {:?}",
        bytes.len(),
        start.elapsed()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/zerosync");
    let (dir, prove, resume) = match args.as_slice() {
        [] => (data, false, false),
        [flag, out] if flag == "--prove" => {
            std::fs::create_dir(out)?;
            (out.into(), true, false)
        }
        [flag, out] if flag == "--resume" => {
            ensure!(
                !Path::new(out).join("second.packet").try_exists()?,
                "second receipt already exists"
            );
            (out.into(), true, true)
        }
        _ => anyhow::bail!("usage: zerosync [--prove NEW_DIRECTORY | --resume FIRST_DIRECTORY]"),
    };
    let mut blocks = fixture::blocks()?;
    let rest = blocks.split_off(8);
    let mut source = Node::new();
    let mut work = RandomX::new()?;
    fixture::replay(&mut source, &mut work, blocks)?;
    checkpoint(&mut source, &dir, "first.packet", prove && !resume)?;
    let first = source.zerosync().unwrap();
    ensure!(first.is_current(&source) && first.checkpoints() == 1);
    fixture::replay(&mut source, &mut work, rest)?;
    ensure!(!source.zerosync().unwrap().is_current(&source));
    checkpoint(&mut source, &dir, "second.packet", prove)?;
    drop(work);

    let mut network = Network::default();
    network.add(1, source)?;
    network.add(2, Node::new())?;
    network.connect(1, 2)?;
    // A valid receipt alone cannot advance an empty XAD node.
    ensure!(network.fetch_zerosync(2, 1).is_err());
    ensure!(network.node(2)?.retained_work()? == 0);
    ensure!(network.synchronize_all(2, 1, &mut RandomX::new()?, fixture::NOW)?);
    let receiver = network.node(2)?;
    let proof: &Checkpoint = receiver
        .zerosync()
        .ok_or_else(|| anyhow::anyhow!("no checked receipt"))?;
    ensure!(proof.is_current(receiver));
    ensure!(proof.checkpoints() == 2);
    let work = u64::from_be_bytes(proof.chainwork()[32..].try_into()?);
    ensure!(proof.chainwork()[..32] == [0; 32] && work == 2 << 20);
    println!(
        "SHA-256d work {work}, next difficulty {} bits",
        proof.next_difficulty_bits()
    );
    ensure!(receiver.tips() == network.node(1)?.tips());
    ensure!(receiver.retained_work()? == 15);
    println!(
        "Node 2 verified {} checkpoints, heights {:?}, native RandomX work {}",
        proof.checkpoints(),
        proof.heights(),
        receiver.retained_work()?
    );
    let mut wrong = proof.as_bytes().to_vec();
    wrong[16 + 72] = 1;
    ensure!(network.receive_zerosync(2, 1, &wrong).is_err());
    ensure!(network.node(2)?.zerosync().unwrap().checkpoints() == 2);
    println!("Modified checkpoint count rejected. Native work and prior receipt preserved.");
    Ok(())
}

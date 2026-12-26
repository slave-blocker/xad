//! Exercise the public XAD node and network APIs with real development blocks.
#![forbid(unsafe_code)]

#[cfg(feature = "paid-checkpoints")]
mod paid_demo;

#[cfg(not(feature = "paid-checkpoints"))]
#[path = "../tests/zerosync/fixture.rs"]
mod fixture;

use anyhow::Result;
#[cfg(any(not(feature = "paid-checkpoints"), feature = "zerosync-prover"))]
use {anyhow::ensure, std::time::Instant, xad::node::Node, xad::ticket::RandomX};
#[cfg(not(feature = "paid-checkpoints"))]
use {std::path::Path, xad::network::Network, xad::zerosync::Checkpoint};

#[cfg(all(feature = "zerosync-prover", not(feature = "paid-checkpoints")))]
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

#[cfg(not(feature = "paid-checkpoints"))]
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

#[cfg(feature = "zerosync-prover")]
fn timings() -> Result<()> {
    use std::hint::black_box;
    use std::time::Duration;
    use xad::codec::Encode;

    let mut node = Node::new();
    let mut engine = RandomX::new()?;
    #[cfg(not(feature = "paid-checkpoints"))]
    let (now, packet) = {
        let mut prefix = fixture::blocks()?;
        let rest = prefix.split_off(8);
        fixture::replay(&mut node, &mut engine, prefix)?;
        ensure!(node.import_zerosync(include_bytes!("../tests/zerosync/first.packet"))?);
        fixture::replay(&mut node, &mut engine, rest)?;
        (
            fixture::NOW,
            include_bytes!("../tests/zerosync/second.packet"),
        )
    };
    #[cfg(feature = "paid-checkpoints")]
    let (now, packet, payee) = {
        use xad::block::Block;
        use xad::codec::Decode;
        let now = 1_800_000_120;
        let first = Block::from_bytes(include_bytes!("../tests/paid/first.block"))?;
        node.accept(first, &mut engine, now)?;
        let packet = include_bytes!("../tests/paid/next.packet");
        let payee = xad::zerosync::Checkpoint::verify(packet)?.beneficiary();
        (now, packet, payee)
    };

    // Time the recursive request before admitting the second receipt.
    // The request owns a copy of the previous packet.
    let mut capture = [Duration::ZERO; 101];
    let mut encode = [Duration::ZERO; 101];
    let mut bytes = Vec::new();
    for (view, snapshot) in capture.iter_mut().zip(&mut encode) {
        let start = Instant::now();
        let request = black_box(node.zerosync_request(
            #[cfg(feature = "paid-checkpoints")]
            payee,
        )?);
        *view = start.elapsed();
        drop(request);

        bytes.clear();
        let start = Instant::now();
        black_box(node.snapshot(&mut bytes)?);
        *snapshot = start.elapsed();
    }
    capture.sort_unstable();
    encode.sort_unstable();
    println!(
        "101 runs, median eight-tip capture {:?}, native snapshot to RAM {:?}",
        capture[50], encode[50]
    );

    bytes.clear();
    let pins = node.snapshot(&mut bytes)?;
    println!(
        "{} snapshot bytes plus {} pin bytes",
        bytes.len(),
        pins.bytes().len()
    );
    let start = Instant::now();
    let mut restored = Node::restore(&mut bytes.as_slice(), &pins, &mut engine, now)?;
    let restore = start.elapsed();
    ensure!(restored.tips() == node.tips());
    #[cfg(not(feature = "paid-checkpoints"))]
    ensure!(restored.zerosync().is_none());
    let start = Instant::now();
    ensure!(restored.import_zerosync(packet)?);
    let verify = start.elapsed();
    ensure!(restored.zerosync().unwrap().is_current(&restored));
    println!("Native restore {restore:?}, separate receipt import {verify:?}");
    #[cfg(feature = "paid-checkpoints")]
    time_bootstrap(restored, &mut engine, now)?;
    Ok(())
}

#[cfg(all(feature = "zerosync-prover", feature = "paid-checkpoints"))]
fn time_bootstrap(mut source: Node, engine: &mut RandomX, now: u64) -> Result<()> {
    use std::time::Duration;
    use xad::network::Network;
    use xad::protocol::{STRANDS, Strand};
    use xad::ticket::Candidate;
    use xad::wallet::Wallet;

    // Settle the saved successor, then mine one ordinary master on each
    // remaining strand. Exclude all setup and mining from the measurement.
    let miner = Wallet::new();
    let payer = source.mining_checkpoint()?.paying_strand();
    for count in 1..STRANDS {
        let settle = count == 1;
        let difficulties = source.difficulties()?;
        let solution = loop {
            let mut candidate = Candidate::new(source.tips(), &mut rand_core::OsRng);
            if settle {
                candidate.bind_checkpoint(&source)?;
            }
            if let Ok(solution) = candidate.attempt(0, &difficulties, engine)
                && (!settle || solution.strand() == payer)
                && source.ledger(solution.strand()).height() == 0
            {
                break solution;
            }
        };
        let block = source.assemble(solution, now, &miner)?;
        source.accept(block, engine, now)?;
    }
    ensure!(source.ledger(payer).audit_supply()?.prover_issued == 1);
    ensure!(
        Strand::all()
            .into_iter()
            .all(|s| source.ledger(s).height() == 1)
    );
    let mut network = Network::default();
    network.add(0, source)?;
    let mut samples = [Duration::ZERO; 5];
    for (i, sample) in samples.iter_mut().enumerate() {
        let local = (i + 1) as xad::relay::Peer;
        network.add(local, Node::new())?;
        network.connect(local, 0)?;
        let start = Instant::now();
        ensure!(network.synchronize_zerosync(local, engine, now)? == Some(0));
        *sample = start.elapsed();
        ensure!(network.node(local)?.tips() == network.node(0)?.tips());
        ensure!(
            network
                .node(local)?
                .ledger(payer)
                .audit_supply()?
                .prover_issued
                == 1
        );
    }
    samples.sort_unstable();
    println!(
        "5 fresh nodes, one peer, 8 masters, warm RandomX, median ZeroSync bootstrap {:?}",
        samples[2]
    );
    Ok(())
}

#[cfg(feature = "paid-checkpoints")]
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => paid_demo::main(),
        #[cfg(feature = "zerosync-prover")]
        [flag] if flag == "--timings" => timings(),
        _ => anyhow::bail!("use ./zerosync/run.sh prove-demo to generate paid checkpoints"),
    }
}

#[cfg(not(feature = "paid-checkpoints"))]
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/zerosync");
    let (dir, prove, resume) = match args.as_slice() {
        [] => (data, false, false),
        #[cfg(feature = "zerosync-prover")]
        [flag] if flag == "--timings" => return timings(),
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
        _ => anyhow::bail!(
            "usage: zerosync [--timings | --prove NEW_DIRECTORY | --resume FIRST_DIRECTORY]"
        ),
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

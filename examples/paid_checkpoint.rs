//! Generate a paid checkpoint, then verify all three disposable wallets.
use anyhow::{Result, ensure};
use std::io::Write;
use std::path::Path;
use xad::block::Block;
use xad::codec::{Decode, Encode, Reader};
use xad::node::Node;
use xad::protocol::Strand;
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;
use xad::zerosync::MIN_CHECKPOINT_MASTERS;

const NOW: u64 = 1_800_000_000;

fn mine(node: &mut Node, rx: &mut RandomX, time: u64, target: Strand, bind: bool) -> Result<Block> {
    let difficulties = node.difficulties()?;
    let solution = loop {
        let mut ticket = Candidate::new(node.tips(), &mut rand_core::OsRng);
        if bind {
            ticket.bind_checkpoint(node)?;
        }
        let solution = ticket
            .attempt(0, &difficulties, rx)
            .map_err(|_| anyhow::anyhow!("expected development difficulty one"))?;
        if solution.strand() == target {
            break solution;
        }
    };
    let miner = Wallet::new();
    let block = node.assemble(solution, time, miner.address())?;
    node.accept(Block::from_bytes(&block.bytes())?, rx, time)?;
    ensure!(miner.balance(node.ledger(block.strand()))?.total == 264_000);
    Ok(block)
}

// Settle genesis on strand zero, then mine without a receipt. Spread the
// batch over seven strands, leaving the successor's payer empty for the demo.
fn batch(node: &mut Node, rx: &mut RandomX, path: &Path) -> Result<()> {
    if path.exists() {
        let bytes = std::fs::read(path)?;
        let mut input = Reader::new(&bytes);
        for _ in 0..MIN_CHECKPOINT_MASTERS {
            node.accept(Block::decode(&mut input)?, rx, NOW)?;
        }
        ensure!(input.remaining() == 0, "trailing batch data");
    } else {
        let strands = [0, 2, 3, 4, 5, 6, 7];
        let mut bytes = Vec::new();
        for i in 0..MIN_CHECKPOINT_MASTERS {
            let target = Strand::new(strands[i as usize % strands.len()])?;
            let time = NOW - (MIN_CHECKPOINT_MASTERS - i) * 20;
            mine(node, rx, time, target, i == 0)?.encode(&mut bytes);
        }
        std::fs::File::create_new(path)?.write_all(&bytes)?;
    }
    ensure!(node.uncheckpointed_masters()? == MIN_CHECKPOINT_MASTERS);
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, rest @ ..] = args.as_slice() else {
        anyhow::bail!(
            "usage: paid_checkpoint NEW_PACKET [GENESIS_PACKET BATCH_BLOCKS [EXTRA_BLOCK]]"
        )
    };
    let guest = std::fs::read(std::env::var("XAD_ZEROSYNC_GUEST")?)?;
    let mut node = Node::new();
    let payee = Wallet::new();
    let auditor = Wallet::new();
    let server = std::env::var("RISC0_SERVER_PATH")?;
    let mut rx = RandomX::new()?;
    ensure!(matches!(rest.len(), 0 | 2 | 3));
    let mut masters = 0;
    if let [genesis, blocks, ..] = rest {
        ensure!(node.import_zerosync(&std::fs::read(genesis)?)?);
        batch(&mut node, &mut rx, Path::new(blocks))?;
        masters = MIN_CHECKPOINT_MASTERS;
    }
    // One more master yields a competing proof with equal checkpoint work.
    if let [_, _, extra] = rest {
        if Path::new(extra).exists() {
            node.accept(Block::from_bytes(&std::fs::read(extra)?)?, &mut rx, NOW)?;
        } else {
            let block = mine(&mut node, &mut rx, NOW, Strand::new(7)?, false)?;
            std::fs::File::create_new(extra)?.write_all(&block.bytes())?;
        }
        masters += 1;
    }
    // A competing checkpoint can cover an extra master while using the
    // same independently produced 20-master contribution.
    let mut created = false;
    let request = if let [_, blocks, ..] = rest {
        let path = Path::new(blocks).with_extension("audit");
        let contribution = if path.exists() {
            std::fs::read(&path)?
        } else {
            println!("Proving public conservation for {MIN_CHECKPOINT_MASTERS} masters");
            let request = node.conservation_request(auditor.address(), MIN_CHECKPOINT_MASTERS)?;
            let (bytes, report) = request.prove(&guest, &server)?;
            println!(
                "Verified {} bytes of off-chain work {report:?}",
                bytes.len()
            );
            std::fs::File::create_new(&path)?.write_all(&bytes)?;
            created = true;
            bytes
        };
        node.combined_request(payee.address(), &contribution)?
    } else {
        node.zerosync_request(payee.address())?
    };
    println!("Proving {masters} newly checkpointed masters");
    let (wire, report) = request.prove(&guest, &server)?;
    ensure!(node.import_zerosync(&wire)?);
    ensure!(node.zerosync().unwrap().beneficiary() == payee.address());
    std::fs::File::create_new(path)?.write_all(&wire)?;
    println!("Verified paid checkpoint {} bytes {report:?}", wire.len());
    let (covered, amount) = node.proof_terms()?;
    ensure!(covered == amount && amount.checkpoint() == masters);
    ensure!(amount.conservation() == masters.min(MIN_CHECKPOINT_MASTERS));
    let payer = node.mining_checkpoint()?.paying_strand();
    let paid = mine(&mut node, &mut rx, NOW + 120, payer, true)?;
    let ledger = node.ledger(paid.strand());
    ensure!(payee.balance(ledger)?.total == amount.checkpoint().into());
    ensure!(payee.scan_for_scammers(ledger)?.is_none());
    if created {
        ensure!(auditor.balance(ledger)?.total == amount.conservation().into());
        ensure!(auditor.scan_for_scammers(ledger)?.is_none());
    }
    ensure!(ledger.audit_supply()?.prover_issued == amount.total());
    ensure!(ledger.audit_supply()?.issued == 264000 + amount.total());
    ensure!(node.proof_terms()?.1.total() == 0);
    println!(
        "Verified {} bytes, miner 264000 atoms, ZeroSync {} atoms, conservation {} atoms",
        paid.bytes().len(),
        amount.checkpoint(),
        amount.conservation()
    );
    Ok(())
}

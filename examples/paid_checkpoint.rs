//! Generate a paid checkpoint and test its payout with disposable addresses.
use anyhow::{Result, ensure};
use std::io::Write;
use std::path::Path;
use xad::block::Block;
use xad::codec::{Decode, Encode};
use xad::node::Node;
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;

fn mine(node: &mut Node, rx: &mut RandomX, time: u64) -> Result<Block> {
    let target = node.mining_checkpoint()?.paying_strand();
    let solution = loop {
        let mut ticket = Candidate::new(node.tips(), &mut rand_core::OsRng);
        ticket.bind_checkpoint(node)?;
        let solution = ticket
            .attempt(0, &node.difficulties()?, rx)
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

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, rest @ ..] = args.as_slice() else {
        anyhow::bail!(
            "usage: paid_checkpoint NEW_PACKET [GENESIS_PACKET FIRST_BLOCK [SECOND_BLOCK]]"
        )
    };
    let guest = std::fs::read(std::env::var("XAD_ZEROSYNC_GUEST")?)?;
    let mut node = Node::new();
    let payee = Wallet::new();
    let mut rx = RandomX::new()?;
    ensure!(matches!(rest.len(), 0 | 2 | 3));
    let mut masters = 0;
    if let [genesis, block, ..] = rest {
        ensure!(node.import_zerosync(&std::fs::read(genesis)?)?);
        let first = if Path::new(block).exists() {
            let first = Block::from_bytes(&std::fs::read(block)?)?;
            node.accept(first.clone(), &mut rx, 1_800_000_000)?;
            first
        } else {
            let first = mine(&mut node, &mut rx, 1_800_000_000)?;
            std::fs::File::create_new(block)?.write_all(&first.bytes())?;
            first
        };
        println!(
            "First master on strand {}, {} bytes",
            first.strand().index(),
            first.bytes().len()
        );
        masters += 1;
    }
    // A second master referencing the same root gives a competing proof
    // with equal checkpoint work and greater native coverage.
    if let [_, _, second] = rest {
        let block = mine(&mut node, &mut rx, 1_800_000_120)?;
        std::fs::File::create_new(second)?.write_all(&block.bytes())?;
        masters += 1;
    }
    let (wire, report) = node
        .zerosync_request(payee.address())?
        .prove(&guest, std::env::var("RISC0_SERVER_PATH")?)?;
    ensure!(node.import_zerosync(&wire)?);
    ensure!(node.zerosync().unwrap().beneficiary() == payee.address());
    std::fs::File::create_new(path)?.write_all(&wire)?;
    println!("Verified paid checkpoint {} bytes {report:?}", wire.len());
    let (covered, amount) = node.paid_terms()?;
    ensure!((covered, amount) == (masters, masters));
    let paid = mine(&mut node, &mut rx, 1_800_000_120 + 120 * masters)?;
    let ledger = node.ledger(paid.strand());
    ensure!(payee.balance(ledger)?.total == amount.into());
    ensure!(payee.scan_for_scammers(ledger)?.is_none());
    ensure!(ledger.audit_supply()?.prover_issued == amount);
    ensure!(ledger.audit_supply()?.issued == 264000 + amount);
    println!(
        "Verified full miner payment 264000 atoms plus separate prover payment {amount} atoms"
    );
    Ok(())
}

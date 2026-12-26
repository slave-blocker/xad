//! Check a paid genesis ticket and its successor without running a prover.
use anyhow::{Result, ensure};
use xad::block::Block;
use xad::codec::{Decode, Encode};
use xad::network::Network;
use xad::node::Node;
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;

pub fn main() -> Result<()> {
    let now = 1_800_000_120;
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let first = Block::from_bytes(include_bytes!("../tests/paid/first.block"))?;
    node.accept(first, &mut rx, now)?;
    let mut net = Network::default();
    net.add(0, node)?;
    net.add(1, Node::new())?;
    net.connect(0, 1)?;
    ensure!(net.synchronize_all(1, 0, &mut rx, now)?);
    let source = net.node_mut(0)?;
    println!(
        "Before extension, new coverage and claimable atoms {:?}",
        source.paid_terms()?
    );
    ensure!(source.import_zerosync(include_bytes!("../tests/paid/next.packet"))?);
    ensure!(net.fetch_zerosync(1, 0)?);
    let source = net.node_mut(0)?;
    let proof = source.mining_checkpoint()?;
    println!(
        "After extension, {} checkpoints, {} bits, new coverage and claimable atoms {:?}",
        proof.checkpoints(),
        proof.difficulty_bits(),
        source.paid_terms()?
    );
    let solution = loop {
        let mut ticket = Candidate::new(source.tips(), &mut rand_core::OsRng);
        ticket.bind_checkpoint(source)?;
        let solution = ticket
            .attempt(0, &source.difficulties()?, &mut rx)
            .map_err(|_| anyhow::anyhow!("no development solution"))?;
        if solution.strand() == proof.paying_strand() {
            break solution;
        }
    };
    let miner = Wallet::new();
    let block = source.assemble(solution, now, miner.address())?;
    let strand = block.strand();
    source.accept(Block::from_bytes(&block.bytes())?, &mut rx, now)?;
    ensure!(miner.balance(source.ledger(strand))?.total == 264_000);
    ensure!(source.ledger(strand).audit_supply()?.prover_issued == 1);
    ensure!(net.synchronize_all(1, 0, &mut rx, now)?);
    ensure!(net.node(0)?.tips() == net.node(1)?.tips());
    println!(
        "Accepted on both nodes, 264000 miner atoms plus 1 prover atom, relay observations {:?}",
        net.checkpoint_service(1, 0)
    );
    Ok(())
}

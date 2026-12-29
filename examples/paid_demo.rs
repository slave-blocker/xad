//! Check the unpaid genesis receipt and a full batch without running a prover.
#[path = "../tests/paid/fixture.rs"]
pub(crate) mod fixture;

use anyhow::{Result, ensure};
use xad::block::Block;
use xad::codec::{Decode, Encode};
use xad::network::Network;
use xad::node::Node;
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;
use xad::zerosync::MIN_CHECKPOINT_MASTERS;

pub fn main() -> Result<()> {
    let now = fixture::NOW + 120;
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    fixture::replay(&mut node, &mut rx)?;
    ensure!(node.uncheckpointed_masters()? == MIN_CHECKPOINT_MASTERS);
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
    ensure!(source.import_zerosync(fixture::NEXT)?);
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
    ensure!(source.ledger(strand).audit_supply()?.prover_issued == MIN_CHECKPOINT_MASTERS);
    ensure!(source.uncheckpointed_masters()? == 1);
    ensure!(net.synchronize_all(1, 0, &mut rx, now)?);
    ensure!(net.node(0)?.tips() == net.node(1)?.tips());
    println!(
        "Accepted on both nodes, 264000 miner atoms plus {MIN_CHECKPOINT_MASTERS} prover atoms, relay observations {:?}",
        net.checkpoint_service(1, 0)
    );
    Ok(())
}

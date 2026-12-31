//! An isolated payment at height 61 on the paid network. All branches
//! share a validated prefix, then relay and mine independently.
use super::Node;
use crate::block::Block;
use crate::codec::{Decode, Encode};
use crate::network::Network;
use crate::protocol::{INITIAL_SUBSIDY, MINER_SHARE, Strand};
use crate::ticket::{Candidate, RandomX, Solution};
use crate::transaction::by_version;
use crate::transaction::{Transaction, WorkLevel};
use crate::wallet::Wallet;
use crate::zerosync::{MIN_CHECKPOINT_MASTERS, fixture};
use crate::{Error, Result};
use rand_core::OsRng;
use std::time::Instant;

const START: u64 = 1_800_000_000;

fn ticket(node: &Node, engine: &mut RandomX, strand: Strand, pay: bool) -> Result<Solution> {
    let difficulties = node.difficulties()?;
    for _ in 0..512 {
        let mut candidate = Candidate::new(node.tips(), &mut OsRng);
        if pay {
            candidate.bind_checkpoint(node)?;
        }
        if let Ok(solution) = candidate.attempt(0, &difficulties, engine)
            && solution.strand() == strand
        {
            return Ok(solution);
        }
    }
    Err(Error("no ticket for the payment strand"))
}

#[test]
#[ignore = "mines 60 RandomX masters and four independent payment blocks"]
fn wallet_to_block() -> Result<()> {
    let mut engine = RandomX::new()?;
    let strand = Strand::new(1)?;
    let mut base = Node::new();
    fixture::replay(&mut base, &mut engine)?;
    let mut sender = Wallet::new();
    let other = Wallet::new();
    for height in 1..=60 {
        let now = START + height * 120;
        let solution = ticket(&base, &mut engine, strand, false)?;
        let miner = if height == 1 { &sender } else { &other };
        let block = base.assemble(solution, now, miner)?;
        base.accept(block, &mut engine, now)?;
    }
    let chain = base.ledger(strand);
    assert_eq!(
        sender.balance(chain)?.spendable,
        u128::from(INITIAL_SUBSIDY)
    );
    // The full 2 -> 2 wire crosses the first 16 KiB relay band.
    for (inputs, outputs, amount, fee, size) in [
        (1, 1, MINER_SHARE - 1, 1, by_version(11_224, 10_414)),
        (2, 1, 2 * MINER_SHARE - 1, 1, by_version(15_287, 14_477)),
        (1, 2, MINER_SHARE / 2, 1, by_version(16_039, 14_658)),
        (2, 2, MINER_SHARE + 1, 2, by_version(20_103, 18_720)),
    ] {
        let recipient = Wallet::new();
        let pay = inputs == 2 && outputs == 2;
        // A new receipt and the largest payment cross the base weight.
        sender.set_work_level(WorkLevel::new(u8::from(pay))?);
        let start = Instant::now();
        let tx = sender.send(chain, recipient.address(), amount, fee)?;
        let create = start.elapsed();
        let wire = tx.bytes();
        assert_eq!(wire.len(), size);
        let copy = Transaction::from_bytes(&wire)?;
        assert_eq!(copy.bytes(), wire);
        assert_eq!(copy.images().count(), inputs);
        assert_eq!(copy.outputs().len(), outputs);
        assert_eq!(
            base.relay_quote(strand, wire.len(), copy.work_level())?
                .minimum_fee,
            fee
        );
        let start = Instant::now();
        chain.validate_transaction(&copy)?;
        let verify = start.elapsed();
        let proof = copy.conservation_bytes();
        println!(
            "{inputs}->{outputs} other={} proof={proof} total={} create={create:?} validate={verify:?}",
            wire.len() - proof,
            wire.len()
        );
        let mut net = Network::default();
        net.add(0, Node::with_history(base.history.clone()))?;
        net.add(1, Node::with_history(base.history.clone()))?;
        net.connect(0, 1)?;
        net.submit(0, copy)?;
        net.tick(600_000)?;
        let id = tx.id();
        let miner = Wallet::new();
        let node = net.node_mut(1)?;
        assert_eq!(node.public_transaction(strand, &id).unwrap().bytes(), wire);
        if pay {
            assert!(node.import_zerosync(fixture::NEXT)?);
        }
        let solution = ticket(node, &mut engine, strand, pay)?;
        let now = START + 61 * 120;
        let block = node.assemble(solution, now, &miner)?;
        assert_eq!(block.slave_count(), 2 + usize::from(pay));
        assert_eq!(block.slave(0).unwrap().transactions()[0].bytes(), wire);
        assert_eq!(block.fees()?, fee);
        assert_eq!(block.reward(), INITIAL_SUBSIDY + fee);
        let bonus = if pay { MIN_CHECKPOINT_MASTERS } else { 0 };
        assert_eq!(block.master().prover_reward(), bonus);
        assert_eq!(block.coinbase().outputs().len(), 16 + usize::from(pay));
        assert_eq!(block.bytes().len() > chain.weight_baseline(), pay);
        node.accept(Block::from_bytes(&block.bytes())?, &mut engine, now)?;
        assert!(net.synchronize_all(0, 1, &mut engine, now)?);
        assert_eq!(net.node(0)?.tips(), net.node(1)?.tips());
        for peer in [0, 1] {
            let supply = net.audit_supply(peer, strand)?;
            assert_eq!(supply.remaining, 61 * INITIAL_SUBSIDY + bonus);
            assert_eq!(supply.prover_issued, bonus);
            // Prune just one peer. Both must keep the same spent serials.
            if peer == 0 {
                net.node_mut(peer)?.set_slave_window(strand, 0)?;
                assert_eq!(net.audit_supply(peer, strand)?, supply);
            }
            let node = net.node(peer)?;
            assert!(node.halt_proof().is_none());
            assert!(node.public_transaction(strand, &id).is_none());
            let ledger = node.ledger(strand);
            assert_eq!(tx.serials().count(), inputs);
            assert!(
                tx.serials()
                    .all(|s| ledger.spend_height(&s.marker()) == Some(61))
            );
            assert!(
                tx.images()
                    .all(|image| ledger.spend_height(&image) == Some(61))
            );
            assert!(ledger.validate_transaction(&tx).is_err());
            assert_eq!(recipient.balance(ledger)?.total, u128::from(amount));
            assert_eq!(
                miner.balance(ledger)?.total,
                u128::from(INITIAL_SUBSIDY + fee)
            );
            assert_eq!(
                sender.balance(ledger)?.total,
                u128::from(INITIAL_SUBSIDY - amount - fee)
            );
        }
    }
    Ok(())
}

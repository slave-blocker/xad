//! Release benchmark of the detached proof only. The ledger, rings,
//! outputs, normal signatures and base validation are outside the timers.
use super::*;
use crate::{
    node::Node,
    protocol::{BOOTSTRAP_OUTPUTS, REWARD_AGE, SPEND_AGE},
    ticket::{VerifyWork, test_solution},
    wallet::Wallet,
};
use rand_core::OsRng;
use std::time::{Duration, Instant};

const SAMPLES: usize = 5;

struct TestWork;
impl VerifyWork for TestWork {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

fn spend(chain: &Ledger, account: &Account, height: u64, index: u32) -> Spend {
    let id = OutputId { height, index };
    let opening = chain
        .output(id)
        .unwrap()
        .open(account, chain.strand(), Role::Ordinary)
        .unwrap();
    Spend {
        id,
        action: Action::Ordinary,
        opening,
    }
}

struct Sample {
    create: Duration,
    verify: Duration,
    payment: usize,
    proof: usize,
}

fn sample(chain: &Ledger, inputs: &[Spend], split: bool) -> Result<Sample> {
    let mut rng = OsRng;
    let ids = inputs.iter().map(|s| s.id).collect::<Vec<_>>();
    let rings = select::rings(&chain.decoys(), &ids, chain.next_height(), &mut rng)?;
    let total = inputs.iter().map(|s| s.opening.amount).sum::<u64>();
    let fee = PAYMENT_FEE;
    let mut amounts = vec![total - fee];
    if split {
        amounts[0] -= 100;
        amounts.push(100);
    }
    let mut outputs = Vec::new();
    let mut openings = Zeroizing::new(Vec::new());
    for amount in amounts {
        let address = Account::generate(&mut rng).address();
        let (output, mask) = Payment::ordinary(address, amount).seal(
            chain.strand(),
            chain.next_scale(),
            &mut rng,
        )?;
        outputs.push(output);
        openings.push((amount, mask));
    }

    let start = Instant::now();
    let proof = prove(chain, inputs, &rings, &openings, &mut rng)?;
    let nonce = proof.nonce();
    let create = start.elapsed();

    let tx = finish(
        chain,
        inputs,
        &rings,
        outputs,
        openings,
        RingPolicy::Payment,
        Some(nonce),
        fee,
        WorkLevel::default(),
        &mut rng,
    )?;
    let bytes = tx.bytes();
    let decoded = Transaction::from_bytes(&bytes)?;
    chain.validate_transaction(&decoded)?;

    let start = Instant::now();
    let received = FundingProof::from_bytes(proof.as_bytes())?;
    received.verify(chain, &decoded)?;
    let verify = start.elapsed();
    Ok(Sample {
        create,
        verify,
        payment: bytes.len(),
        proof: proof.as_bytes().len(),
    })
}

fn measure(chain: &Ledger, sources: &[Spend]) -> Result<Vec<usize>> {
    let mut proof_lengths = Vec::new();
    for (count, split) in [(1, false), (1, true), (2, false), (2, true)] {
        let inputs = &sources[..count];
        let label = format!(
            "height={} {}in/{}out",
            chain.next_height(),
            count,
            1 + usize::from(split)
        );
        let warm = sample(chain, inputs, split)?;
        proof_lengths.push(warm.proof);
        let mut creation = [Duration::ZERO; SAMPLES];
        let mut verification = [Duration::ZERO; SAMPLES];
        let mut sizes = [0; SAMPLES];
        for i in 0..SAMPLES {
            let run = sample(chain, inputs, split)?;
            assert_eq!(run.proof, warm.proof);
            creation[i] = run.create;
            verification[i] = run.verify;
            sizes[i] = run.payment;
            println!(
                "{label} trial={} create={:?} verify={:?} tx={} proof={}",
                i + 1,
                run.create,
                run.verify,
                run.payment,
                run.proof
            );
        }
        creation.sort_unstable();
        verification.sort_unstable();
        sizes.sort_unstable();
        println!(
            "{label} median create={:?} verify={:?} tx={}..{} proof={}",
            creation[SAMPLES / 2],
            verification[SAMPLES / 2],
            sizes[0],
            sizes[SAMPLES - 1],
            warm.proof
        );
    }
    Ok(proof_lengths)
}

#[test]
#[ignore = "manual release benchmark with full slave history"]
fn benchmark_optional_funding() -> Result<()> {
    let mut node = Node::new();
    let strand = Strand::new(0)?;
    let owner = Account::generate(&mut OsRng);
    let miner = Wallet::new();
    let mut reward_lengths = Vec::new();
    for height in 1..=REWARD_AGE + SPEND_AGE {
        let ticket = test_solution(node.tips());
        let block = if height == 1 {
            node.assemble(ticket, height * 120, owner.address())?
        } else {
            node.assemble(ticket, height * 120, &miner)?
        };
        node.accept_with(block, &mut TestWork, height * 120)?;
        if height == REWARD_AGE {
            let chain = node.ledger(strand);
            let rewards = (0..BOOTSTRAP_OUTPUTS)
                .map(|i| spend(chain, &owner, 1, i as u32))
                .collect::<Vec<_>>();
            reward_lengths = measure(chain, &rewards)?;
            // Confirm real ordinary transfers without any previous proofs.
            let index = chain.decoys();
            for source in rewards {
                let mut payments = [Payment::ordinary(
                    owner.address(),
                    source.opening.amount - PAYMENT_FEE,
                )];
                let tx = build(
                    node.ledger(strand),
                    &index,
                    &[source],
                    &mut payments,
                    PAYMENT_FEE,
                    &mut OsRng,
                )?;
                node.submit(tx, 0)?;
            }
            node.tick(u64::MAX / 2);
        }
    }
    let chain = node.ledger(strand);
    for height in 1..=chain.height() {
        let block = chain.block(height).expect("missing full block");
        for i in 0..block.slave_count() {
            block
                .master()
                .check_slave(i, chain.slave(height, i).expect("missing slave"))?;
        }
    }
    let receipts = [0, 1].map(|i| spend(chain, &owner, REWARD_AGE + 1, FIRST_PAYMENT_INDEX + i));
    // The detached proof has the same layout for rewards and receipts.
    assert_eq!(measure(chain, &receipts)?, reward_lengths);
    Ok(())
}

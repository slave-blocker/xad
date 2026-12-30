use super::*;
use crate::transaction::by_version;
use crate::{
    block::Block, codec::Decode, network::Network, protocol::MINER_SHARE, ticket::test_solution,
    transaction::FundingInvoice, wallet::Wallet,
};

struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

fn accept(node: &mut Node, block: &Block) {
    node.accept_with(
        Block::from_bytes(&block.bytes()).unwrap(),
        &mut Work,
        block.timestamp(),
    )
    .unwrap();
}

// Every slave must remain available, including both the payment slaves
// and the miner slave. Check each body against its signed master.
fn assert_full_history(chain: &Ledger) {
    for height in 1..=chain.height() {
        let block = chain.block(height).expect("missing full block");
        for index in 0..block.master().slave_count() {
            let slave = chain.slave(height, index).expect("missing slave body");
            block.master().check_slave(index, slave).unwrap();
        }
    }
}

#[test]
fn full_history_optional_attachment_and_respend() {
    let s = Strand::new(0).unwrap();
    let mut node = Node::new();
    let owner = Wallet::new();
    let buyer = Wallet::new();
    assert_eq!(node.funding_mode(), FundingMode::Off);
    assert!(owner.funded_coins(&node, s).is_err());

    for height in 1..=60 {
        let block = node
            .assemble(test_solution(node.tips()), height * 120, &owner)
            .unwrap();
        accept(&mut node, &block);
    }
    assert_full_history(node.ledger(s));
    node.set_funding_mode(FundingMode::Relay);
    let mut peer = Node::with_history(node.history.clone());
    peer.set_funding_mode(FundingMode::Miner);
    let ordinary = Node::with_history(node.history.clone());
    let mut network = Network::default();
    network.add(0, node).unwrap();
    network.add(1, peer).unwrap();
    network.add(2, ordinary).unwrap();
    network.connect(0, 1).unwrap();
    network.connect(2, 0).unwrap();
    assert_eq!(network.funding_mode(0, 1).unwrap(), FundingMode::Miner);
    assert_eq!(network.funding_mode(0, 2).unwrap(), FundingMode::Off);
    let node = network.node(0).unwrap();
    let invoice = buyer.funding_invoice().bytes();
    assert_eq!(invoice.len(), 184);
    let invoice = FundingInvoice::from_bytes(&invoice).unwrap();
    assert_eq!(owner.funded_coins(node, s).unwrap().len(), 0);
    assert!(
        owner
            .send_funded(node, s, invoice.clone(), 16 * MINER_SHARE + 1, 1)
            .is_err()
    );
    let (multi, extra) = owner
        .send_with_proof(node.ledger(s), buyer.address(), MINER_SHARE + 1, 1)
        .unwrap();
    assert_eq!(multi.images().count(), 2);
    assert_eq!(multi.bytes().len(), by_version(20_103, 18_720));
    node.check_funding(&multi, &extra).unwrap();
    let (tx, proof) = owner
        .send_funded(node, s, invoice, MINER_SHARE - 101, 1)
        .unwrap();
    let id = tx.id();
    // An invoice carries a 32-byte nonce and retains its own wire layout.
    assert_eq!(tx.bytes().len(), by_version(16_039, 14_658) + 32);
    assert!(tx.outputs().iter().all(|o| o.binding.is_some()));
    assert_eq!(tx.conservation_bytes(), by_version(13_114, 11_733));
    let mut bad = proof.as_bytes().to_vec();
    bad[0] ^= 1;
    let bad = FundingProof::from_bytes(&bad).unwrap();
    assert!(node.check_funding(&tx, &bad).is_err());
    assert!(network.node(2).unwrap().check_funding(&tx, &proof).is_err());
    assert!(
        network
            .node(2)
            .unwrap()
            .ledger(s)
            .validate_transaction(&tx)
            .is_ok()
    );
    // Cross the old relay reset with a live public transaction.
    let interval = crate::node::templates::INTERVAL_MS;
    let former_reset = 1u64 << 24;
    network
        .tick((former_reset - 1) * interval - 600_000)
        .unwrap();
    network.submit_funded(0, tx.clone(), proof.clone()).unwrap();
    network.tick(600_000).unwrap();
    let miner = network.node(1).unwrap();
    let key = miner.template_key();
    let first = miner.pools[s.index()].entries[&id].advertised.unwrap();
    assert!(first > 0 && first < former_reset);
    network.tick(2 * interval).unwrap();
    let miner = network.node(1).unwrap();
    assert!(miner.template_key() == key);
    assert_eq!(miner.template_status(s).0, former_reset + 1);
    assert_eq!(miner.pools[s.index()].entries[&id].advertised, Some(first));
    assert!(miner.attachment(s, &id).is_some());
    assert!(network.node(2).unwrap().attachment(s, &id).is_none());
    let marker = tx.serials().next().unwrap().marker();
    let block = miner
        .assemble(test_solution(miner.tips()), 61 * 120, &owner)
        .unwrap();
    assert_eq!(block.fees().unwrap(), 1);
    assert!(block.coinbase().outputs()[0].binding.is_none());
    for peer in 0..=2 {
        let receiver = network.node_mut(peer).unwrap();
        accept(receiver, &block);
        assert_full_history(receiver.ledger(s));
    }
    let node = network.node(0).unwrap();
    assert!(network.node(1).unwrap().confirmed_funding(s, &id).is_some());
    assert_eq!(node.tips(), network.node(2).unwrap().tips());
    assert!(node.confirmed_funding(s, &id).is_some());
    for peer in 0..=2 {
        assert_eq!(
            network.node(peer).unwrap().ledger(s).spend_height(&marker),
            Some(61)
        );
    }
    assert!(node.ledger(s).validate_transaction(&tx).is_err());
    assert_eq!(
        buyer.funded_coins(node, s).unwrap()[0].amount,
        MINER_SHARE - 101
    );
    assert_eq!(
        owner
            .funded_coins(node, s)
            .unwrap()
            .iter()
            .map(|c| c.amount)
            .sum::<u64>(),
        100
    );
    let late = network.node_mut(2).unwrap();
    late.set_funding_mode(FundingMode::Relay);
    assert!(buyer.funded_coins(late, s).unwrap().is_empty());
    assert_eq!(
        buyer.balance(late.ledger(s)).unwrap().total,
        u128::from(MINER_SHARE - 101)
    );
    assert!(late.import_funding(s, 61, id, bad).is_err());
    assert!(buyer.funded_coins(late, s).unwrap().is_empty());
    network.fetch_funding(2, 0, s, 61, id).unwrap();
    let node = network.node_mut(2).unwrap();
    assert_eq!(buyer.funded_coins(node, s).unwrap().len(), 1);
    // The embedded proof remains mandatory with the optional cache off.
    node.set_funding_mode(FundingMode::Off);
    let alice = Wallet::new();
    let plain = owner.send(node.ledger(s), alice.address(), 500, 1).unwrap();
    let ordinary_id = plain.id();
    let original = plain.bytes();
    node.submit(plain, 0).unwrap();
    node.tick(u64::MAX / 2);
    for height in 62..=71 {
        let block = node
            .assemble(test_solution(node.tips()), height * 120, &owner)
            .unwrap();
        accept(node, &block);
    }
    assert_full_history(node.ledger(s));
    assert!(
        node.ledger(s)
            .block(62)
            .unwrap()
            .transactions()
            .any(|tx| tx.bytes() == original)
    );
    assert!(node.confirmed_funding(s, &ordinary_id).is_none());
    assert_eq!(alice.balance(node.ledger(s)).unwrap().spendable, 500);
    let (tx, extra) = alice
        .send_with_proof(node.ledger(s), owner.address(), 499, 1)
        .unwrap();
    assert!(tx.outputs()[0].binding.is_some());
    assert_eq!(tx.conservation_bytes(), by_version(8_728, 7_918));
    crate::transaction::fail_stop::funding::check_exact_transfer(node.ledger(s), &tx, &extra);
    node.set_funding_mode(FundingMode::Relay);
    assert!(alice.funded_coins(node, s).unwrap().is_empty());
    assert!(buyer.funded_coins(node, s).unwrap().is_empty());
    node.check_funding(&tx, &extra).unwrap();
    assert!(node.check_funding(&tx, &proof).is_err());
    let ordinary = alice.send(node.ledger(s), buyer.address(), 499, 1).unwrap();
    assert!(tx.serials().eq(ordinary.serials()));
    let marker = tx.serials().next().unwrap().marker();
    assert_eq!(node.ledger(s).spend_height(&marker), None);
    node.submit_funded(tx, extra, 0).unwrap();
    assert!(node.submit(ordinary, 0).is_err());
}

#[test]
fn keep_new_cutoff_receipts_and_forget_detached_receipts() {
    use crate::protocol::{HISTORY_LIMIT, RETAIN};
    let mut cache = FundingCache::default();
    let proof = FundingProof::from_bytes(&[1]).unwrap();
    for (id, h) in [(0, RETAIN), (1, RETAIN + 1), (2, HISTORY_LIMIT)] {
        cache.confirmed.insert([id; 32], (h, proof.clone()));
    }
    cache.retain_history(HISTORY_LIMIT, HISTORY_LIMIT - 1, false);
    assert!(!cache.confirmed.contains_key(&[0; 32]));
    assert!(cache.confirmed.contains_key(&[1; 32]));
    assert!(cache.confirmed.contains_key(&[2; 32]));
    cache.retain_history(HISTORY_LIMIT + 1, HISTORY_LIMIT - 1, true);
    assert!(cache.confirmed.contains_key(&[1; 32]));
    assert!(!cache.confirmed.contains_key(&[2; 32]));
}

#[test]
fn capability_and_blob_limits() {
    for mode in [FundingMode::Off, FundingMode::Relay, FundingMode::Miner] {
        assert_eq!(FundingMode::from_bytes(&mode.bytes()), Ok(mode));
    }
    assert!(FundingMode::from_bytes(&[2]).is_err());
    assert!(FundingMode::from_bytes(&[1, 3]).is_err());
    assert!(FundingProof::from_bytes(&[]).is_err());
    assert!(FundingProof::from_bytes(&vec![0; 1_200_001]).is_err());
}

#[test]
fn quiet_strand_reaches_maturity_after_cut_without_a_batch() -> Result<()> {
    use crate::protocol::{HISTORY_LIMIT, REWARD_AGE, TAIL_SUBSIDY};
    let s = Strand::new(0)?;
    let mut node = Node::new();
    *node.history.ledger_mut(s) =
        Ledger::test_parent_at_cut(s, HISTORY_LIMIT, 0, Default::default())?;
    let before = node.ledger(s).supply().remaining;
    let miner = Wallet::new();
    let receiver = Wallet::new();
    for offset in 1..=REWARD_AGE {
        let time = (HISTORY_LIMIT + offset) * 120;
        let block = node.assemble(test_solution(node.tips()), time, miner.address())?;
        assert_eq!(block.number(), offset);
        assert_eq!(block.transactions().count(), 0);
        assert_eq!(block.outputs().count(), 16);
        assert_eq!(block.reward(), TAIL_SUBSIDY);
        assert!((0..16).all(|slot| block.master().reward_amount(slot) == Some(375)));
        accept(&mut node, &block);
    }
    let chain = node.ledger(s);
    assert_eq!(chain.pool_balance(HISTORY_LIMIT), Some(before));
    assert_eq!(chain.supply().remaining, before + REWARD_AGE * TAIL_SUBSIDY);
    assert_eq!(miner.balance(chain)?.spendable, u128::from(TAIL_SUBSIDY));
    let tx = miner.send(chain, receiver.address(), 100, 1)?;
    node.submit(tx, 0)?;
    node.tick(600_000);
    let time = (HISTORY_LIMIT + REWARD_AGE + 1) * 120;
    let block = node.assemble(test_solution(node.tips()), time, miner.address())?;
    assert_eq!(
        block.coinbase().outputs().len(),
        if cfg!(feature = "paid-checkpoints") {
            16
        } else {
            14
        }
    );
    assert_eq!(block.reward(), TAIL_SUBSIDY + 1);
    accept(&mut node, &block);
    assert_eq!(receiver.balance(node.ledger(s))?.total, 100);
    Ok(())
}

#[test]
fn compact_payments_include_their_proofs_in_slaves() -> Result<()> {
    const FEE: u64 = 1;
    let s = Strand::new(0)?;
    let mut node = Node::new();
    let mut owner = Wallet::new();
    let buyer = Wallet::new();
    let second = Wallet::new();
    let third = Wallet::new();
    for height in 1..=60 {
        let miner = match height {
            2 => &second,
            3 => &third,
            _ => &owner,
        };
        let block = node.assemble(test_solution(node.tips()), height * 120, miner)?;
        accept(&mut node, &block);
    }
    let chain = node.ledger(s);
    assert!(owner.send(chain, buyer.address(), 0, FEE).is_err());
    owner.set_work_level(crate::transaction::WorkLevel::new(1)?);
    let mut first = None;
    for (n, m, amount, proof_bytes, wire_bytes) in [
        (
            1,
            1,
            MINER_SHARE - FEE,
            by_version(8_728, 7_918),
            by_version(11_224, 10_414),
        ),
        (
            2,
            1,
            2 * MINER_SHARE - FEE,
            by_version(11_590, 10_780),
            by_version(15_287, 14_477),
        ),
        (
            1,
            2,
            MINER_SHARE / 2,
            by_version(13_114, 11_733),
            by_version(16_039, 14_658),
        ),
        (
            2,
            2,
            MINER_SHARE + FEE,
            by_version(15_977, 14_594),
            by_version(20_103, 18_720),
        ),
    ] {
        let tx = owner.send(chain, buyer.address(), amount, FEE)?;
        let bytes = tx.bytes();
        let copy = Transaction::from_bytes(&bytes)?;
        assert_eq!(copy.bytes(), bytes);
        assert_eq!(copy.images().count(), n);
        assert_eq!(copy.outputs().len(), m);
        assert_eq!(copy.migration(), 0);
        assert_eq!(usize::from(bytes[0]), by_version(14, 15));
        assert_eq!(bytes.len(), wire_bytes);
        assert_eq!(copy.conservation_bytes(), proof_bytes);
        assert!(copy.outputs().iter().all(|o| o.binding.is_some()));
        for (i, output) in copy.outputs().iter().enumerate() {
            assert_eq!(output.first_split, m == 2 && i == 0);
        }
        chain.validate_transaction(&copy)?;
        if (n, m) == (2, 2) {
            // A one-atom bid remains valid in a block. Relay charges for
            // the complete transaction, which now exceeds 16 KiB.
            let mut peer = Node::with_history(node.history.clone());
            assert_eq!(
                peer.relay_quote(s, bytes.len(), copy.work_level())?
                    .minimum_fee,
                2
            );
            assert_eq!(
                peer.submit(copy.clone(), 0).err(),
                Some(crate::Error(
                    "insufficient relay fee per byte for this work level"
                ))
            );
        }
        if (n, m) == (1, 2) {
            first = Some(copy);
        }
    }
    let tx = first.unwrap();
    assert_eq!(tx.work_level().level(), 1);
    owner.set_work_level(crate::transaction::WorkLevel::default());
    let id = tx.id();
    assert_eq!(node.funding_mode(), FundingMode::Off);
    node.submit(tx, 0)?;
    node.tick(u64::MAX / 2);
    let block = node.assemble(test_solution(node.tips()), 61 * 120, &owner)?;
    assert_eq!(
        block.coinbase().outputs().len(),
        if cfg!(feature = "paid-checkpoints") {
            16
        } else {
            14
        }
    );
    let weight = block.bytes().len();
    block.check_sender_budget(weight, weight - 1)?;
    assert!(
        block
            .check_sender_budget(weight, weight * 10 / 11 - 1)
            .is_err()
    );
    assert!(
        block
            .transactions()
            .any(|t| t.id() == id && t.conservation_bytes() > 0)
    );
    accept(&mut node, &block);
    assert_eq!(
        buyer.balance(node.ledger(s))?.total,
        u128::from(MINER_SHARE / 2)
    );
    let quiet = node.assemble(test_solution(node.tips()), 62 * 120, owner.address())?;
    assert_eq!(quiet.coinbase().outputs().len(), 16);
    accept(&mut node, &quiet);

    // Three independent spends create five outputs including two change outputs.
    let supported = owner.send(node.ledger(s), buyer.address(), MINER_SHARE - FEE, FEE)?;
    node.submit(supported.clone(), 0)?;
    for (sender, fee) in [(&second, 3), (&third, 6)] {
        let tx = sender.send(node.ledger(s), buyer.address(), 500, fee)?;
        node.submit(tx, 0)?;
    }
    node.tick(u64::MAX / 2);
    // Four independent peers endorse only the cheapest payment. It can
    // enter omission review but must still follow both better bids.
    let mut votes = Vec::new();
    for peer in 1..=templates::QUORUM as u64 {
        let mut voter = Node::with_history(node.history.clone());
        voter.submit(supported.clone(), 0)?;
        voter.tick(600_000);
        let wire = voter.ballot(peer, s, 1);
        votes.push(templates::Ballot::open(
            &wire,
            peer,
            voter.template_key(),
            s,
            1,
        )?);
    }
    let ballots: Vec<_> = votes.iter().collect();
    node.agree(s, 1, &ballots, &BTreeSet::from([supported.id()]));
    assert_eq!(node.template_status(s), (1, templates::QUORUM, 1));
    let block = node.assemble(test_solution(node.tips()), 63 * 120, owner.address())?;
    assert_eq!(
        block
            .transactions()
            .map(Transaction::fee)
            .collect::<Vec<_>>(),
        [6, 3, 1]
    );
    let paid = cfg!(feature = "paid-checkpoints");
    let rewards = if paid { 16 } else { 11 };
    assert_eq!(block.outputs().count(), rewards + 5);
    assert_eq!(block.coinbase().outputs().len(), rewards);
    assert_eq!(block.reward(), 264_010);
    let weight = block.bytes().len();
    block.check_sender_budget(weight, weight)?;
    assert!(block.check_sender_budget(weight, weight - 1).is_err());
    assert_eq!(block.master().check_output_count(4).is_ok(), paid);
    assert_eq!(block.master().check_output_count(6).is_ok(), paid);
    for slot in 0..rewards as u32 {
        assert_eq!(
            block.master().reward_amount(slot),
            Some(if paid { 16_500 } else { 24_000 } + u64::from(slot < 10))
        );
    }
    for (limit, fits) in [
        (block.bytes().len(), true),
        (block.bytes().len() - 1, false),
    ] {
        let mut packing =
            crate::block::Packing::for_chain(node.ledger(s), limit - block.extra_bytes());
        assert_eq!(
            block
                .transactions()
                .all(|tx| packing.push_public(tx, tx.bytes().len())),
            fits
        );
    }
    accept(&mut node, &block);

    // Mature the buyer's four receipts. Their different values exercise
    // the v12 wallet's choice of inputs and change independently of size.
    for height in 64..=72 {
        let block = node.assemble(test_solution(node.tips()), height * 120, &owner)?;
        accept(&mut node, &block);
    }
    check_payment_selection(&node, s, &buyer, &owner)
}

fn check_payment_selection(node: &Node, s: Strand, buyer: &Wallet, owner: &Wallet) -> Result<()> {
    let chain = node.ledger(s);
    let large = MINER_SHARE - 1;
    let receipts: Vec<_> = buyer
        .coins(chain)?
        .into_iter()
        .filter(|coin| coin.spendable)
        .map(|coin| (coin.id, coin.amount))
        .collect();
    let amounts: Vec<_> = receipts.iter().map(|&(_, amount)| amount).collect();
    assert_eq!(amounts, [MINER_SHARE / 2, 500, 500, large]);
    // One receipt could cover the first two requests. An exact pair
    // could cover the third. v12 spends the first and last in all four.
    for needed in [large, large - 1, large + 500, large + 501] {
        let fee = 2;
        let tx = buyer.send(chain, owner.address(), needed - fee, fee)?;
        assert_eq!(tx.fee(), fee);
        assert_eq!(tx.images().count(), 2);
        assert_eq!(tx.outputs().len(), 2);
        let bytes = tx.bytes();
        assert_eq!(bytes.len(), by_version(20_103, 18_720));
        let mut branch = Node::with_history(node.history.clone());
        branch.submit(Transaction::from_bytes(&bytes)?, 0)?;
        branch.tick(u64::MAX / 2);
        let block = branch.assemble(test_solution(branch.tips()), 73 * 120, owner)?;
        accept(&mut branch, &block);
        let remaining = buyer.coins(branch.ledger(s))?;
        assert_eq!(remaining.len(), 3);
        assert_eq!(remaining[0].id, receipts[1].0);
        assert_eq!(remaining[1].id, receipts[2].0);
        assert_eq!(remaining[2].id.height, 73);
        assert_eq!(remaining[2].amount, MINER_SHARE / 2 + large - needed);
    }
    Ok(())
}

#[test]
fn funding_cache_retains_only_the_common_prefix_at_wrap() {
    use crate::protocol::{LOOP_START, MAX_HEIGHT, RETAIN};
    let mut cache = FundingCache::default();
    let proof = FundingProof::from_bytes(&[1]).unwrap();
    for (i, h) in [
        MAX_HEIGHT - RETAIN,
        MAX_HEIGHT - 1,
        MAX_HEIGHT,
        LOOP_START + 1,
    ]
    .into_iter()
    .enumerate()
    {
        cache.confirmed.insert([i as u8; 32], (h, proof.clone()));
    }
    cache.retain_history(LOOP_START + 2, MAX_HEIGHT - 1, true);
    assert_eq!(cache.confirmed.len(), 1);
    assert!(cache.confirmed.contains_key(&[1; 32]));
}

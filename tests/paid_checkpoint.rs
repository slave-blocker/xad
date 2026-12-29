#![cfg(feature = "paid-checkpoints")]

#[path = "paid/fixture.rs"]
mod fixture;

use fixture::{BATCH, NEXT, NOW, replay};
use rand_core::OsRng;
use xad::block::{Block, SLAVE_TARGET_BYTES, SignedMaster, Slave};
use xad::codec::{Decode, Encode, Reader};
use xad::ledger::DEFAULT_ZEROSYNC_WINDOW;
use xad::network::Network;
use xad::node::Node;
use xad::protocol::{HISTORY_LIMIT, Strand, TARGET_SECONDS};
use xad::ticket::{Candidate, RandomX};
use xad::wallet::Wallet;
use xad::zerosync::Checkpoint;
use xad::{Error, Result};

const EXTRA: &[u8] = include_bytes!("paid/slaves/extra.block");
const WIDER: &[u8] = include_bytes!("paid/slaves/twenty-one.packet");

fn mine_on(
    node: &Node,
    rx: &mut RandomX,
    time: u64,
    miner: &Wallet,
    target: Option<usize>,
    bind: bool,
) -> Result<Block> {
    for _ in 0..512 {
        let mut candidate = Candidate::new(node.tips(), &mut OsRng);
        if bind {
            candidate.bind_checkpoint(node)?;
        }
        if let Ok(solution) = candidate.attempt(0, &node.difficulties()?, rx)
            && target.is_none_or(|s| solution.strand().index() == s)
        {
            return node.assemble(solution, time, miner.address());
        }
    }
    Err(Error("no development ticket"))
}

fn mine(node: &Node, rx: &mut RandomX, time: u64, miner: &Wallet) -> Result<Block> {
    mine_on(node, rx, time, miner, None, true)
}

#[test]
fn previous_guest_cannot_authorize_short_successors() {
    // The old guest allowed one- and two-master successors. Reject it even
    // when the proof is embedded in the old genesis settlement.
    for packet in [
        include_bytes!("paid/next.packet").as_slice(),
        include_bytes!("paid/wider.packet").as_slice(),
    ] {
        assert!(matches!(
            Checkpoint::verify(packet),
            Err(Error("wrong ZeroSync guest"))
        ));
    }
    for inline in [
        include_bytes!("paid/first.block").as_slice(),
        include_bytes!("paid/batch.blocks").as_slice(),
        include_bytes!("paid/extra.block").as_slice(),
    ] {
        assert!(matches!(
            Block::from_bytes(inline),
            Err(Error("unsupported master format"))
        ));
    }
}

#[test]
fn proof_has_one_signed_bounded_slot_before_the_coinbase() -> Result<()> {
    let first = fixture::blocks()?.remove(0);
    let master = SignedMaster::from_bytes(&first.master().bytes())?;
    assert_eq!(master.checkpoint_slave_index(), Some(0));
    assert_eq!(master.slave_count(), 2);
    assert!(master.bytes().len() < 1024);
    let proof = first.slave(0).unwrap();
    assert!(proof.bytes().len() > SLAVE_TARGET_BYTES);
    assert_eq!(proof.transaction_count(), 0);
    assert!(proof.coinbase().is_none());
    assert_eq!(proof.checkpoint().unwrap().id(), master.checkpoint_id());
    assert!(first.slave(1).unwrap().coinbase().is_some());
    assert_eq!(first.transaction_count(), 1);
    let mut body = proof.bytes();
    assert!(master.decode_slave(0, &body).is_ok());
    assert!(master.decode_slave(1, &body).is_err());
    assert!(
        master
            .decode_slave(0, &first.slave(1).unwrap().bytes())
            .is_err()
    );
    assert!(Block::from_bytes(&master.bytes()).is_err());
    let mut swapped = master.bytes();
    first.slave(1).unwrap().encode(&mut swapped);
    swapped.extend_from_slice(&body);
    assert!(Block::from_bytes(&swapped).is_err());
    *body.last_mut().unwrap() ^= 1;
    assert!(master.decode_slave(0, &body).is_err());
    assert!(Slave::from_bytes(&body).is_err());
    body[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Slave::from_bytes(&body),
        Err(Error("oversize checkpoint attachment"))
    ));
    body[12..16].fill(0);
    assert!(matches!(
        Slave::from_bytes(&body),
        Err(Error("empty checkpoint slave"))
    ));
    Ok(())
}

#[test]
fn proof_pruning_preserves_signed_history_and_requires_authenticated_recovery() -> Result<()> {
    let mut node = Node::new();
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    replay(&mut node, &mut rx)?;
    let s = Strand::new(1)?;
    assert_eq!(DEFAULT_ZEROSYNC_WINDOW * TARGET_SECONDS, 6 * 86_400);
    assert_eq!(node.ledger(s).zerosync_window(), 4320);
    assert!(node.set_zerosync_window(s, HISTORY_LIMIT + 1).is_err());
    node.set_zerosync_window(s, 3)?;
    node.set_slave_window(s, 0)?;
    let first = mine_on(&node, &mut rx, NOW + 120, &miner, Some(1), true)?;
    node.accept(first.clone(), &mut rx, NOW + 120)?;
    let first_id = node.ledger(s).tip();
    let repeated = mine_on(&node, &mut rx, NOW + 240, &miner, Some(1), true)?;
    assert_eq!(repeated.master().checkpoint_slave_index(), None);
    assert_eq!(
        repeated.master().checkpoint_id(),
        first.master().checkpoint_id()
    );
    node.accept(repeated, &mut rx, NOW + 240)?;
    // Same guest, different signed native history. Old inline fixtures
    // cannot supply successors to the chain with proof slaves.
    for old in [
        include_bytes!("paid/twenty.packet").as_slice(),
        include_bytes!("paid/twenty-one.packet").as_slice(),
    ] {
        assert!(node.import_zerosync(old).is_err());
    }
    assert!(node.import_zerosync(NEXT)?);
    let paid = mine_on(&node, &mut rx, NOW + 360, &miner, Some(1), true)?;
    let paid_id = paid.master().checkpoint_id();
    node.accept(paid, &mut rx, NOW + 360)?;
    assert!(node.ledger(s).slave(1, 0).is_some());
    assert_eq!(node.ledger(s).storage_stats().local_zerosync_slaves, 2);
    let mut full = Vec::new();
    let full_pins = node.snapshot(&mut full)?;
    let mut archive = Node::restore(&mut full.as_slice(), &full_pins, &mut rx, NOW + 360)?;
    archive.set_zerosync_window(s, HISTORY_LIMIT)?;
    let now = NOW + 480;
    let last = mine_on(&node, &mut rx, now, &miner, Some(1), false)?;
    node.accept(last.clone(), &mut rx, now)?;
    archive.accept(last, &mut rx, now)?;
    let tips = node.tips();
    let chain = node.ledger(s);
    let stats = chain.storage_stats();
    assert_eq!(stats.local_zerosync_slaves, 1);
    assert_eq!(stats.pruned_zerosync_slaves, 1);
    assert_eq!(stats.pruned_slaves, 1);
    assert!(stats.stored_bytes + 250_000 < stats.original_bytes);
    assert_eq!(
        stats.original_bytes,
        archive.ledger(s).storage_stats().stored_bytes
    );
    assert!(chain.slave(1, 0).is_none());
    assert!(chain.slave(1, 1).unwrap().coinbase().is_some());
    assert!(chain.block(1).is_none());
    assert!(chain.replay().is_err());
    assert_eq!(chain.block_id(1), Some(first_id));
    assert!(chain.master(1).unwrap().bytes() == first.master().bytes());
    assert_eq!(node.settled_checkpoint().unwrap().id(), paid_id);
    assert_eq!(chain.audit_supply()?.prover_issued, 20);
    assert_eq!(miner.scan_report(chain)?.pruned_masters, 0);
    assert_eq!(chain.difficulty()?, archive.ledger(s).difficulty()?);
    assert_eq!(chain.weight_limit(), archive.ledger(s).weight_limit());
    assert_eq!(node.tips(), archive.tips());
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let mut live = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, now)?;
    assert_eq!(live.ledger(s).storage_stats(), stats);
    assert_eq!(live.ledger(s).zerosync_window(), 3);
    assert_eq!(live.ledger(s).slave_window(), 0);
    assert_eq!(live.settled_checkpoint().unwrap().id(), paid_id);
    assert_eq!(live.paid_terms()?, (0, 0));
    let header = first.master().bytes();
    let at = bytes
        .windows(header.len())
        .position(|w| w == header)
        .unwrap()
        + header.len();
    assert!(matches!(
        Slave::decode(&mut Reader::new(&bytes[at..])),
        Err(Error("nonzero reserved slave field"))
    ));
    assert!(matches!(
        Block::decode(&mut Reader::new(&bytes[at - header.len()..])),
        Err(Error("nonzero reserved slave field"))
    ));
    bytes[at + 20] ^= 1;
    assert!(matches!(
        Node::restore(&mut bytes.as_slice(), &pins, &mut rx, now),
        Err(Error("unrecognized compact record"))
    ));
    // A window of zero still protects the live settlement.
    live.set_zerosync_window(s, 0)?;
    assert!(live.ledger(s).slave(3, 0).is_some());
    let mut net = Network::default();
    net.add(0, live)?;
    net.add(1, archive)?;
    assert!(net.audit(0, s, &mut rx, now).is_err());
    assert!(net.fetch_slave(0, s, 1, 0).is_err());
    let fresh = Node::new();
    let genesis = fresh.tips();
    net.add(2, fresh)?;
    net.connect(2, 0)?;
    assert_eq!(
        net.synchronize_zerosync(2, &mut rx, now),
        Err(Error("no connected peer has the required slave"))
    );
    assert_eq!(net.node(2)?.tips(), genesis);
    net.connect(2, 1)?;
    assert!(net.synchronize_zerosync(2, &mut rx, now)?.is_some());
    assert_eq!(net.node(2)?.tips(), tips);
    net.connect(0, 1)?;
    let fetched = net.fetch_slave(0, s, 1, 0)?;
    assert!(fetched.bytes() == first.slave(0).unwrap().bytes());
    assert_eq!(net.audit(0, s, &mut rx, now)?.verified_blocks, 4);
    assert!(net.node(0)?.ledger(s).slave(1, 0).is_none());
    assert_eq!(net.refill(0, s, 1), Err(Error("outside slave window")));
    net.node_mut(0)?.set_zerosync_window(s, HISTORY_LIMIT)?;
    net.refill(0, s, 1)?;
    let local = net.node(0)?;
    assert!(local.ledger(s).block(1).unwrap().bytes() == first.bytes());
    assert_eq!(local.ledger(s).storage_stats().pruned_slaves, 0);
    assert!(local.ledger(s).replay().is_ok());
    assert_eq!(local.tips(), tips);
    assert_eq!(local.ledger(s).audit_supply()?.prover_issued, 20);
    Ok(())
}

#[test]
fn combined_progress_follows_settlement_and_preserves_late_masters() -> Result<()> {
    let mut node = Node::new();
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    // The unpaid root can always be requested.
    #[cfg(feature = "zerosync-prover")]
    assert!(node.zerosync_request(miner.address()).is_ok());
    for (i, block) in fixture::blocks()?.into_iter().enumerate() {
        node.accept(block, &mut rx, NOW)?;
        let count = i as u64 + 1;
        assert_eq!(node.uncheckpointed_masters()?, count);
        #[cfg(feature = "zerosync-prover")]
        assert_eq!(node.zerosync_request(miner.address()).is_ok(), count >= 20);
    }
    let next = Checkpoint::verify(NEXT)?;
    assert_eq!(next.heights(), &[3, 0, 3, 3, 3, 3, 3, 2]);
    // A master arriving while the receipt is being produced stays unclaimed.
    node.accept(Block::from_bytes(EXTRA)?, &mut rx, NOW)?;
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.uncheckpointed_masters()?, 21);
    assert_eq!(node.paid_terms()?, (20, 20));
    let payer = next.paying_strand().index();
    let pay = mine_on(&node, &mut rx, NOW + 120, &miner, Some(payer), true)?;
    node.accept(pay, &mut rx, NOW + 120)?;
    assert_eq!(node.paid_terms()?, (0, 0));
    // Both the extra master and the one settling the proof count next time.
    for count in 2..=20 {
        assert_eq!(node.uncheckpointed_masters()?, count);
        #[cfg(feature = "zerosync-prover")]
        assert_eq!(node.zerosync_request(miner.address()).is_ok(), count >= 20);
        if count < 20 {
            let time = NOW + 120 * count;
            let block = mine_on(&node, &mut rx, time, &miner, None, false)?;
            node.accept(block, &mut rx, time)?;
        }
    }
    Ok(())
}

#[test]
fn randomx_alone_mines_with_or_without_a_cached_receipt() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut node = Node::new();
    let first = mine(&node, &mut rx, NOW, &miner)?;
    let strand = first.strand();
    assert_eq!(first.master().checkpoint_id(), [0; 32]);
    assert_eq!(first.master().prover_reward(), 0);
    node.accept(Block::from_bytes(&first.bytes())?, &mut rx, NOW)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert_eq!(node.ledger(strand).audit_supply()?.issued, 264000);
    assert!(node.zerosync().is_none());
    let mut node = Node::new();
    replay(&mut node, &mut rx)?;
    assert!(node.import_zerosync(NEXT)?);
    let next = mine_on(&node, &mut rx, NOW + 120, &miner, Some(1), false)?;
    assert_eq!(next.master().checkpoint_id(), [0; 32]);
    node.accept(next, &mut rx, NOW + 120)?;
    assert_eq!(node.paid_terms()?, (20, 20));
    Ok(())
}

#[test]
fn the_proof_binds_the_payee_and_the_ticket_binds_its_checkpoint() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    let mut blocks = fixture::blocks()?.into_iter();
    let first = blocks.next().unwrap();
    let mut altered = first.bytes();
    altered[1 + 8 + 8 + 8 * 32] ^= 1;
    assert!(matches!(
        Block::from_bytes(&altered),
        Err(Error("wrong checkpoint ID"))
    ));
    assert_eq!(node.retained_work()?, 0);
    let mut wrong_count = first.bytes();
    wrong_count[1 + 8 + 8 + 8 * 32 + 32] = 1;
    assert!(
        node.accept(Block::from_bytes(&wrong_count)?, &mut rx, NOW)
            .is_err()
    );
    assert!(BATCH.starts_with(&first.bytes()));
    let first_id = first.master().checkpoint_id();
    let first_strand = first.strand();
    node.accept(first, &mut rx, NOW)?;
    assert_eq!(node.paid_terms()?, (0, 0));
    let chain = node.ledger(first_strand);
    let replay = chain.replay()?;
    assert!(replay.verify(chain.replay_anchor(), NOW, &mut rx).is_err());
    let checked = replay.verify_against(chain.replay_anchor(), NOW, &mut rx, &node)?;
    assert_eq!(checked.tip(), chain.tip());
    let before = node.zerosync().unwrap();
    assert_eq!(before.id(), first_id);
    assert_eq!(before.checkpoints(), 1);
    let mut changed = NEXT.to_vec();
    changed[16 + 788..16 + 788 + 152].copy_from_slice(&before.beneficiary().bytes());
    assert!(Checkpoint::verify(&changed).is_err());
    let next = Checkpoint::verify(NEXT)?;
    assert_eq!(NEXT[16 + 128 + 4..16 + 128 + 36], first_id);
    assert!(next.chainwork() > before.chainwork());
    assert!(node.import_zerosync(NEXT).is_err());
    for block in blocks {
        node.accept(block, &mut rx, NOW)?;
    }
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (20, 20));
    let miner = Wallet::new();
    let block = mine_on(
        &node,
        &mut rx,
        NOW + 120,
        &miner,
        Some(next.paying_strand().index()),
        true,
    )?;
    assert_eq!(block.master().prover_reward(), 20);
    assert_eq!(block.master().reward(), 264000);
    assert_eq!(block.master().reward_amount(16), Some(20));
    let strand = block.strand();
    assert_eq!(block.master().checkpoint_id(), next.id());
    assert_eq!(block.master().checkpoint_coverage(), 20);
    node.accept(Block::from_bytes(&block.bytes())?, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert!(miner.scan_for_scammers(node.ledger(strand))?.is_none());
    assert_eq!(node.ledger(strand).audit_supply()?.issued, 264020);
    assert_eq!(node.paid_terms()?, (0, 0));
    node.set_slave_window(strand, 0)?;
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let restored = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, NOW + 120)?;
    assert_eq!(restored.tips(), node.tips());
    assert_eq!(restored.mining_checkpoint()?.id(), next.id());
    assert_eq!(restored.paid_terms()?, node.paid_terms()?);
    Ok(())
}

#[test]
fn fresh_zerosync_requires_settlement_and_checks_the_native_tail_atomically() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut net = Network::default();
    let miner = Wallet::new();
    let mut pending = Node::new();
    replay(&mut pending, &mut rx)?;
    pending.accept(Block::from_bytes(EXTRA)?, &mut rx, NOW)?;
    assert!(pending.import_zerosync(WIDER)?);
    assert_eq!(pending.settled_checkpoint().unwrap().checkpoints(), 1);
    net.add(1, pending)?;

    let mut settled = Node::new();
    let strand = xad::protocol::Strand::new(0)?;
    replay(&mut settled, &mut rx)?;
    assert!(settled.import_zerosync(NEXT)?);
    let proof = Checkpoint::verify(NEXT)?;
    let payer = proof.paying_strand();
    let payment = mine_on(
        &settled,
        &mut rx,
        NOW + 120,
        &miner,
        Some(payer.index()),
        true,
    )?;
    settled.accept(payment.clone(), &mut rx, NOW + 120)?;
    let later = NOW + 7_500;
    let tail = mine_on(&settled, &mut rx, later, &miner, Some(2), false)?;
    settled.accept(tail, &mut rx, later)?;
    net.add(2, settled)?;

    let mut fresh = Node::new();
    fresh.set_slave_window(strand, 0)?;
    fresh.set_zerosync_window(strand, 17)?;
    let genesis = fresh.tips();
    net.add(0, fresh)?;
    net.connect(0, 1)?;
    net.connect(0, 2)?;
    // The wider pending offer wins ordinary relay ranking, but cannot
    // supersede a settled anchor even when that source fails replay.
    assert_eq!(net.heaviest_zerosync_peer(0)?, Some(1));
    assert_eq!(
        net.synchronize_zerosync(0, &mut rx, NOW),
        Err(Error("block too far in future"))
    );
    assert_eq!(net.node(0)?.tips(), genesis);
    assert!(net.node(0)?.zerosync().is_none());
    assert_eq!(net.checkpoint_service(0, 2), (0, 0));

    assert_eq!(net.synchronize_zerosync(0, &mut rx, later)?, Some(2));
    let local = net.node(0)?;
    assert_eq!(local.tips(), net.node(2)?.tips());
    assert_eq!(local.retained_work()?, net.node(2)?.retained_work()?);
    assert_eq!(local.ledger(strand).slave_window(), 0);
    assert_eq!(local.ledger(strand).zerosync_window(), 17);
    assert_eq!(local.ledger(payer).audit_supply()?.issued, 264020);
    assert_eq!(local.mining_checkpoint()?.id(), proof.id());
    assert_eq!(net.checkpoint_service(0, 2), (1, 0));
    assert_eq!(net.synchronize_zerosync(0, &mut rx, later)?, None);

    // At the earlier local time another supplier can still provide the
    // same settlement without the future-dated tail.
    let mut alternate = Node::new();
    replay(&mut alternate, &mut rx)?;
    alternate.accept(payment, &mut rx, NOW + 120)?;
    net.add(3, alternate)?;
    net.add(4, Node::new())?;
    net.connect(4, 2)?;
    net.connect(4, 3)?;
    assert_eq!(net.synchronize_zerosync(4, &mut rx, NOW)?, Some(3));
    assert_eq!(net.node(4)?.tips(), net.node(3)?.tips());
    assert_eq!(net.checkpoint_service(4, 2), (0, 0));
    assert_eq!(net.checkpoint_service(4, 3), (1, 0));
    assert!(net.synchronize_all(4, 2, &mut rx, later)?);
    assert_eq!(net.node(4)?.tips(), net.node(2)?.tips());
    Ok(())
}

#[test]
fn only_checked_advances_earn_relay_credit() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut net = Network::default();
    net.add(0, Node::new())?;
    net.add(1, Node::new())?;
    net.connect(0, 1)?;
    assert!(net.receive_zerosync(1, 0, NEXT).is_err());
    assert_eq!(net.checkpoint_service(1, 0), (0, 0));
    replay(net.node_mut(0)?, &mut rx)?;
    assert!(net.synchronize_all(1, 0, &mut rx, NOW)?);
    assert_eq!(net.checkpoint_service(1, 0), (1, 0));
    net.tick(5000)?;
    assert!(net.node_mut(0)?.import_zerosync(NEXT)?);
    assert!(net.fetch_zerosync(1, 0)?);
    assert!(!net.receive_zerosync(1, 0, NEXT)?);
    assert_eq!(net.checkpoint_service(1, 0), (2, 5000));
    assert_eq!(net.checkpoint_service(0, 1), (0, 0));
    net.disconnect(1, 0)?;
    assert_eq!(net.checkpoint_service(1, 0), (0, 0));
    Ok(())
}

#[test]
fn stale_references_continue_past_twenty_and_omit_repeated_seals() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    replay(&mut node, &mut rx)?;
    let miner = Wallet::new();
    let mut seen = [false; 8];
    seen[0] = true; // only the first master bound genesis
    for height in 1u64..=22 {
        let (actual, bonus) = node.paid_terms()?;
        assert_eq!(bonus, 0);
        assert_eq!(actual, 0);
        let time = NOW + height * 120;
        let block = mine(&node, &mut rx, time, &miner)?;
        let strand = block.strand();
        let i = strand.index();
        assert_eq!(block.bytes().len() < 10_000, seen[i]);
        seen[i] = true;
        let before = miner.balance(node.ledger(strand))?.total;
        node.accept(Block::from_bytes(&block.bytes())?, &mut rx, time)?;
        let earned = miner.balance(node.ledger(strand))?.total - before;
        assert_eq!(earned, 264000);
    }
    assert_eq!(node.paid_terms()?, (0, 0));
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (20, 20));
    let block = mine_on(&node, &mut rx, NOW + 23 * 120, &miner, Some(1), true)?;
    assert_eq!(block.master().prover_reward(), 20);
    node.accept(block, &mut rx, NOW + 23 * 120)?;
    assert_eq!(node.paid_terms()?, (0, 0));
    Ok(())
}

#[test]
fn later_receipt_arrival_does_not_change_a_valid_tickets_payout() -> Result<()> {
    let mut rx = RandomX::new()?;
    let mut node = Node::new();
    replay(&mut node, &mut rx)?;
    let miner = Wallet::new();
    let pending = mine(&node, &mut rx, NOW + 120, &miner)?;
    let strand = pending.strand();
    assert_eq!(pending.master().checkpoint_coverage(), 0);
    assert!(node.import_zerosync(NEXT)?);
    assert_eq!(node.paid_terms()?, (20, 20));
    node.accept(pending, &mut rx, NOW + 120)?;
    assert_eq!(miner.balance(node.ledger(strand))?.total, 264000);
    assert_eq!(node.paid_terms()?, (20, 20));
    Ok(())
}

#[test]
fn parallel_references_pay_once_even_after_omission_and_restore() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut node = Node::new();
    replay(&mut node, &mut rx)?;
    assert!(node.import_zerosync(NEXT)?);
    // Eight tickets use exactly the same parent vector. Deliver the paying
    // strand last so arrival order cannot affect the allocation.
    let mut parallel = Vec::new();
    for index in [0, 2, 3, 4, 5, 6, 7, 1] {
        let block = mine_on(&node, &mut rx, NOW + 120, &miner, Some(index), true)?;
        assert_eq!(
            block.master().prover_reward(),
            if index == 1 { 20 } else { 0 }
        );
        parallel.push(block);
    }
    for block in parallel {
        if block.strand().index() == 1 {
            // Seven more masters arrived but this receipt still covers
            // exactly twenty new masters relative to its proof parent.
            assert_eq!(node.paid_terms()?, (20, 20));
            assert_eq!(block.master().checkpoint_coverage(), 20);
            assert_eq!(block.master().prover_reward(), 20);
        }
        node.accept(Block::from_bytes(&block.bytes())?, &mut rx, NOW + 120)?;
    }
    let strand = Checkpoint::verify(NEXT)?.paying_strand();
    let skip = mine_on(&node, &mut rx, NOW + 240, &miner, Some(1), false)?;
    node.accept(skip, &mut rx, NOW + 240)?;
    let mut bytes = Vec::new();
    let pins = node.snapshot(&mut bytes)?;
    let mut restored = Node::restore(&mut bytes.as_slice(), &pins, &mut rx, NOW + 240)?;
    let again = mine_on(&restored, &mut rx, NOW + 360, &miner, Some(1), true)?;
    assert_eq!(again.master().prover_reward(), 0);
    restored.accept(again, &mut rx, NOW + 360)?;
    assert_eq!(restored.ledger(strand).audit_supply()?.prover_issued, 20);
    let mut issued = 0;
    for s in xad::protocol::Strand::all() {
        issued += restored.ledger(s).audit_supply()?.prover_issued;
    }
    assert_eq!(issued, 20);
    Ok(())
}

#[test]
fn delayed_claim_keeps_its_value_and_a_reorg_removes_the_payment() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut local = Node::new();
    let mut peer = Node::new();
    for n in [&mut local, &mut peer] {
        replay(n, &mut rx)?;
    }
    assert!(local.import_zerosync(NEXT)?);
    let delayed = mine_on(&local, &mut rx, NOW + 120, &miner, Some(2), true)?;
    local.accept(delayed, &mut rx, NOW + 120)?;
    let claim = mine_on(&local, &mut rx, NOW + 240, &miner, Some(1), true)?;
    let s = claim.strand();
    assert_eq!(claim.master().prover_reward(), 20);
    local.accept(claim, &mut rx, NOW + 240)?;
    assert_eq!(local.ledger(s).audit_supply()?.prover_issued, 20);
    for i in 1..=3 {
        let block = mine_on(&peer, &mut rx, NOW + 120 * i, &miner, Some(1), false)?;
        peer.accept(block, &mut rx, NOW + 120 * i)?;
    }
    let mut net = Network::default();
    net.add(0, local)?;
    net.add(1, peer)?;
    net.connect(0, 1)?;
    assert!(net.synchronize_all(0, 1, &mut rx, NOW + 360)?);
    assert_eq!(net.node(0)?.ledger(s).audit_supply()?.prover_issued, 0);
    Ok(())
}

#[test]
fn wider_sibling_wins_locally_until_a_paying_master_settles() -> Result<()> {
    let mut rx = RandomX::new()?;
    let miner = Wallet::new();
    let mut net = Network::default();
    let narrow = Checkpoint::verify(NEXT)?;
    let wide = Checkpoint::verify(WIDER)?;
    assert_eq!(narrow.chainwork(), wide.chainwork());
    assert_eq!(narrow.checkpoints(), wide.checkpoints());
    assert_eq!(narrow.paying_strand(), wide.paying_strand());
    let payer = wide.paying_strand();
    for (peer, receipt, amount) in [(0, NEXT, 20), (1, WIDER, 21)] {
        let mut node = Node::new();
        replay(&mut node, &mut rx)?;
        node.accept(Block::from_bytes(EXTRA)?, &mut rx, NOW)?;
        assert!(node.import_zerosync(receipt)?);
        assert_eq!(node.paid_terms()?, (amount, amount));
        net.add(peer, node)?;
    }
    net.connect(0, 1)?;
    let old_ticket = mine_on(
        net.node(0)?,
        &mut rx,
        NOW + 240,
        &miner,
        Some(payer.index()),
        true,
    )?;
    assert_eq!(net.heaviest_zerosync_peer(0)?, Some(1));
    assert_eq!(net.heaviest_zerosync_peer(1)?, None);
    assert_eq!(net.relay_zerosync(1)?, 1);
    assert_eq!(net.checkpoint_service(0, 1), (0, 0));
    for peer in [0, 1] {
        let node = net.node_mut(peer)?;
        assert!(!node.import_zerosync(NEXT)?);
        assert_eq!(node.mining_checkpoint()?.id(), wide.id());
        assert_eq!(node.paid_terms()?, (21, 21));
    }

    // One node receives the already signed narrow claim first. Preference
    // must not turn local receipt arrival order into a consensus rule.
    let a = net.node_mut(0)?;
    a.accept(old_ticket, &mut rx, NOW + 240)?;
    assert_eq!(a.ledger(payer).audit_supply()?.prover_issued, 20);
    assert!(!a.import_zerosync(WIDER)?);
    assert_eq!(a.mining_checkpoint()?.id(), narrow.id());
    assert_eq!(a.paid_terms()?, (0, 0));
    assert_eq!(net.heaviest_zerosync_peer(0)?, None);
    assert!(!net.fetch_zerosync(0, 1)?);

    // From the same parents a fresh ticket chooses the wider proof.
    let b = net.node_mut(1)?;
    let claim = mine_on(b, &mut rx, NOW + 240, &miner, Some(payer.index()), true)?;
    assert_eq!(claim.master().checkpoint_id(), wide.id());
    assert_eq!(claim.master().prover_reward(), 21);
    b.accept(claim, &mut rx, NOW + 240)?;
    assert_eq!(b.ledger(payer).audit_supply()?.prover_issued, 21);
    assert!(!b.import_zerosync(NEXT)?);
    assert_eq!(b.paid_terms()?, (0, 0));
    Ok(())
}

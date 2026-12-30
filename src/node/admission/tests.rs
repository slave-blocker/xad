use super::*;
use crate::codec::Decode;
use crate::protocol::MINER_SHARE;
use crate::relay::{Direction, Packet, Phase};
use crate::ticket::{VerifyWork, test_solution};
use crate::transaction::by_version;
use crate::wallet::Wallet;

fn bid(id: u8, fee: u64, bytes: usize, level: usize) -> Bid {
    Bid {
        id: [id; 32],
        fee,
        bytes,
        level,
    }
}

fn plan(limits: Limits, bids: &[Bid], bytes: usize, level: u8) -> Result<Plan> {
    let mut usage = Usage::default();
    for b in bids {
        usage.add(b.level, b.bytes);
    }
    assert!(usage.fits(limits));
    Plan::public(
        limits,
        usage,
        bids.iter().copied(),
        bytes,
        WorkLevel::new(level)?,
    )
}

#[test]
fn relay_quotes_round_up_and_bound_untrusted_sizes() -> Result<()> {
    let node = Node::new();
    let strand = Strand::new(0)?;
    let quote = |bytes| node.relay_quote(strand, bytes, WorkLevel::default());
    assert!(quote(0).is_err());
    assert!(quote(usize::MAX).is_err());
    for (bytes, fee) in [
        (1, 1),
        (16_384, 1),
        (16_385, 2),
        (by_version(712_248, 660_408), by_version(44, 41) as u64),
    ] {
        let q = quote(bytes)?;
        assert_eq!(q.minimum_fee, fee);
        assert_eq!(q.public_bytes, 0);
        assert_eq!(q.evictions, 0);
        assert_eq!(q.base_bytes, BATCH_BLOCK_FLOOR);
        assert_eq!(q.limit_bytes, 2 * q.base_bytes);
    }
    Ok(())
}

#[test]
fn relay_work_opens_only_the_authorized_bands() -> Result<()> {
    let limits = Limits {
        base: 100_003,
        count: 100,
    };
    for level in 0..=MAX_LEVEL {
        let cap = limits.base * (10 + usize::from(level)) / 10;
        let bids = [bid(1, 100, limits.base, 0)];
        let extra = cap - limits.base;
        if extra != 0 {
            let at = plan(limits, &bids, extra, level)?;
            assert!(at.victims.is_empty());
            assert_eq!(at.fee, extra.div_ceil(BYTES_PER_ATOM) as u64);
        }
        let over = plan(limits, &bids, extra + 1, level)?;
        assert!(over.victims.contains(&[1; 32]));
        assert!(plan(limits, &[], cap + 1, level).is_err());
    }
    Ok(())
}

#[test]
fn relay_eviction_requires_beating_every_rate_and_frees_the_right_band() -> Result<()> {
    let limits = Limits {
        base: 100_000,
        count: 8,
    };
    let bids = [
        bid(1, 9, 60_000, 0),
        bid(2, 4, 40_000, 0),
        bid(3, 7, 100_000, 10),
    ];
    // The cheapest overall bid is ineligible for removal from the base.
    let low = plan(limits, &bids, 40_000, 0)?;
    assert_eq!(low.victims, BTreeSet::from([[2; 32]]));
    assert_eq!(low.fee, 5);
    let both = plan(limits, &bids, 80_000, 0)?;
    assert_eq!(both.victims, BTreeSet::from([[1; 32], [2; 32]]));
    assert_eq!(both.fee, 13);
    let high = plan(limits, &bids, 40_000, 10)?;
    assert_eq!(high.victims, BTreeSet::from([[3; 32]]));
    assert_eq!(high.fee, 3);
    let count = plan(Limits { count: 2, ..limits }, &bids[..2], 1000, 1)?;
    assert_eq!(count.victims, BTreeSet::from([[2; 32]]));
    // Ties never displace a resident. BTree ordering is deterministic.
    let equal = [bid(2, 1, 10_000, 0), bid(1, 1, 10_000, 0)];
    let tie = plan(Limits { count: 2, ..limits }, &equal, 10_000, 0)?;
    assert_eq!(tie.fee, 2);
    assert_eq!(tie.victims, BTreeSet::from([[1; 32]]));
    let highest = bid(1, crate::amount::CAPACITY - 1, 100_000, 0);
    assert!(plan(limits, &[highest], highest.bytes, 0).is_err());
    Ok(())
}

#[test]
fn relay_quotes_match_the_cheapest_feasible_subset() -> Result<()> {
    // Independent check of the eviction algorithm. Try every subset of
    // residents at one atom below the quoted bid in a mixed-level queue.
    let limits = Limits {
        base: 100,
        count: 5,
    };
    let bids = [
        bid(1, 3, 35, 0),
        bid(2, 5, 65, 0),
        bid(3, 2, 25, 3),
        bid(4, 8, 41, 7),
        bid(5, 1, 33, 10),
    ];
    for level in 0..=MAX_LEVEL {
        for bytes in [1, 10, 25, 40, 65, 90, 100, limits.ceiling(level.into())] {
            let quote = plan(limits, &bids, bytes, level)?;
            let fits = |fee: u64, removed: u32| {
                let mut usage = Usage::default();
                usage.add(level.into(), bytes);
                for (i, old) in bids.iter().enumerate() {
                    if removed & (1 << i) == 0 {
                        usage.add(old.level, old.bytes);
                    } else if fee * old.bytes as u64 <= old.fee * bytes as u64 {
                        return false;
                    }
                }
                usage.fits(limits)
            };
            let mask = bids.iter().enumerate().fold(0, |mask, (i, old)| {
                mask | (u32::from(quote.victims.contains(&old.id)) << i)
            });
            assert!(fits(quote.fee, mask));
            // The winning condition is monotone in the incoming fee.
            assert!(!(0..1 << bids.len()).any(|m| fits(quote.fee - 1, m)));
        }
    }
    Ok(())
}

struct Work;
impl VerifyWork for Work {
    fn digest(&mut self, _: Option<Hash>, _: &[u8]) -> Hash {
        [0; 32]
    }
}

#[test]
fn relay_pressure_keeps_stems_private_and_eviction_atomic() -> Result<()> {
    let mut node = Node::new();
    let strand = Strand::new(0)?;
    let other = Strand::new(1)?;
    let owners = [Wallet::new(), Wallet::new(), Wallet::new()];
    let recipient = Wallet::new();
    for h in 1..=62 {
        let time = h * 120;
        let miner = &owners[(h as usize - 1) % owners.len()];
        let block = node.assemble(test_solution(node.tips()), time, miner)?;
        node.accept_with(block, &mut Work, time)?;
    }
    let pay = |i: usize, fee| {
        owners[i].send(
            node.ledger(strand),
            recipient.address(),
            MINER_SHARE - fee,
            fee,
        )
    };
    let first = pay(0, 1)?;
    let conflict = pay(0, 3)?;
    let equal = pay(1, 1)?;
    let middle = pay(1, 2)?;
    let best = pay(2, 3)?;
    let bytes = first.bytes().len();
    for tx in [&conflict, &equal, &middle, &best] {
        assert_eq!(bytes, tx.bytes().len());
    }
    let estimate = |n: &Node| n.relay_quote(strand, bytes, WorkLevel::default());
    let mut peer = Node::with_history(node.history.clone());
    peer.submit(first.clone(), 0)?;
    let cheap_block = peer.assemble(test_solution(peer.tips()), 63 * 120, &recipient)?;
    assert_eq!(cheap_block.transactions().count(), 1);
    node.submit(first.clone(), 0)?;
    // Reserve all but one slot to simulate contention without generating
    // megabytes of unrelated signed proofs. The actual bids are real.
    let base = estimate(&node)?.base_bytes;
    node.pools[0].public_usage.add(0, base - bytes);
    let full = estimate(&node)?;
    assert_eq!((full.minimum_fee, full.evictions), (2, 1));
    assert_eq!(
        node.relay_quote(other, bytes, WorkLevel::default())?
            .public_bytes,
        0
    );
    assert_eq!(
        node.relay_quote(strand, bytes, WorkLevel::new(1)?)?
            .evictions,
        0
    );
    assert!(node.submit(equal, 0).is_err());
    assert!(node.submit(conflict, 0).is_err());
    let mut altered = middle.bytes();
    altered[2..7].copy_from_slice(&5u64.to_le_bytes()[..5]);
    assert!(node.submit(Transaction::from_bytes(&altered)?, 0).is_err());
    assert_eq!(estimate(&node)?, full);
    assert!(node.public_transaction(strand, &first.id()).is_some());

    node.connect(1, Direction::Outgoing)?;
    node.pools[0].stem_usage.add(0, base);
    assert!(node.submit(middle.clone(), 1_000_000).is_err());
    assert_eq!(estimate(&node)?, full);
    node.pools[0].stem_usage.remove(0, base);
    let stem = node
        .submit(middle.clone(), 1_000_000)?
        .expect("one outgoing peer");
    assert_eq!(stem.packet.phase, Phase::Stem);
    assert_eq!(estimate(&node)?, full);
    assert_eq!(node.inventory(strand).ids(), &BTreeSet::from([first.id()]));
    assert_eq!(node.pools[0].stem_usage.count, 1);

    // A public bid arrives before the embargo expires. Only now can the
    // original resident be displaced. The stem must compete on promotion.
    let packet = Packet {
        phase: Phase::Fluff,
        transaction: best.clone().into(),
    };
    node.receive(1, packet, 1_000_001)?;
    assert_eq!(estimate(&node)?.minimum_fee, 4);
    node.tick(u64::MAX);
    assert_eq!(node.inventory(strand).ids(), &BTreeSet::from([best.id()]));
    assert_eq!(node.pools[0].stem_usage, Usage::default());

    // Restore the space and retry both removed payments. No stale key
    // images, serials or destination keys may block them.
    node.pools[0].public_usage.remove(0, base - bytes);
    node.disconnect(1);
    node.submit(first.clone(), 2_000_000)?;
    node.submit(middle.clone(), 2_000_000)?;
    assert_eq!(node.inventory(strand).ids().len(), 3);

    // A looped stem that still wins displaces the public resident only
    // when it is promoted. Keep this node full for the block check.
    peer.pools[0].public_usage.add(0, base - bytes);
    peer.connect(2, Direction::Outgoing)?;
    let forwarded = peer.submit(best.clone(), 1_000_000)?.expect("stem");
    assert_eq!(estimate(&peer)?, full);
    peer.receive(2, forwarded.packet, 1_000_001)?;
    assert_eq!(peer.inventory(strand).ids(), &BTreeSet::from([best.id()]));
    assert_eq!(peer.pools[0].stem_usage, Usage::default());
    // The local queue rejects this bid, yet accepts it in a valid block.
    assert!(peer.submit(first.clone(), 1_000_002).is_err());
    assert_eq!(estimate(&peer)?.minimum_fee, 4);
    peer.accept_with(cheap_block, &mut Work, 63 * 120)?;
    assert_eq!(estimate(&peer)?.public_bytes, bytes);
    assert!(peer.public_transaction(strand, &best.id()).is_some());
    assert!(peer.public_transaction(strand, &first.id()).is_none());
    Ok(())
}

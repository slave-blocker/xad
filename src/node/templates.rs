//! Short-lived mining policy. Neither signatures nor peer observations enter
//! a block, a snapshot, a work comparison or a historical ledger replay.
use super::{Node, Pool};
use crate::block::{Block, Packing};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{Compressed, G, Point, Scalar, random},
    hash,
    relation::Proof,
};
use crate::ledger::Ledger;
use crate::protocol::Strand;
use crate::relay::{Inventory, Peer};
use crate::{Error, Hash, Result, require};
use rand_core::OsRng;
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub(crate) const INTERVAL_MS: u64 = 5_000;
pub(crate) const PANEL: usize = 5;
pub(crate) const QUORUM: usize = 4;
pub(crate) const MIN_SCORE: u16 = 9_500;

pub(super) struct Signer {
    secret: Zeroizing<Scalar>,
    public: Point,
}

impl Signer {
    pub(super) fn new() -> Self {
        let secret = Zeroizing::new(random(&mut OsRng));
        Self {
            public: G * *secret,
            secret,
        }
    }

    pub(super) fn sign_ferry(&self, message: &Hash) -> Proof {
        Proof::sign_ferry(message, *self.secret, &mut OsRng)
    }
}

/// One verified ballot per direct peer, strand and window. The public key
/// comes from the isolated transport's remote endpoint, never the packet.
pub(crate) struct Ballot {
    pub inventory: Inventory,
    pub parent: Hash,
    first: Vec<u64>,
    signer: Compressed,
    round: u64,
}

impl Ballot {
    pub fn open(bytes: &[u8], peer: Peer, key: Point, strand: Strand, round: u64) -> Result<Self> {
        let mut input = Reader::new(bytes);
        require(u64::decode(&mut input)? == peer, "wrong template peer")?;
        require(u64::decode(&mut input)? == round, "stale template")?;
        let parent = input.array()?;
        let inventory = Inventory::decode(&mut input)?;
        require(inventory.strand == strand, "wrong template strand")?;
        let mut first = Vec::with_capacity(inventory.ids().len());
        for _ in inventory.ids() {
            let seen = u64::decode(&mut input)?;
            require((1..=round).contains(&seen), "invalid template age")?;
            first.push(seen);
        }
        let message = hash(
            b"relay/inventory",
            &[&bytes[..bytes.len() - input.remaining()]],
        );
        let proof = Proof::decode(&mut input)?;
        require(input.remaining() == 0, "trailing template bytes")?;
        proof.verify_template(&message, key)?;
        Ok(Self {
            inventory,
            parent,
            first,
            signer: key.compress(),
            round,
        })
    }
}

impl Node {
    pub(crate) fn template_key(&self) -> Point {
        self.signer.public
    }

    pub(crate) fn ballot(&mut self, peer: Peer, strand: Strand, round: u64) -> Vec<u8> {
        let mut bytes = peer.bytes();
        round.encode(&mut bytes);
        self.ledger(strand).tip().encode(&mut bytes);
        self.inventory(strand).encode(&mut bytes);
        // Same canonical ID order as Inventory. A stem starts aging only
        // when it is first announced publicly.
        for entry in self.pools[strand.index()].entries.values_mut() {
            if entry.embargo.is_none() {
                entry.advertised.get_or_insert(round).encode(&mut bytes);
            }
        }
        let message = hash(b"relay/inventory", &[&bytes]);
        Proof::sign_template(&message, *self.signer.secret, &mut OsRng).encode(&mut bytes);
        bytes
    }

    pub(crate) fn knows_payment(&self, strand: Strand, id: &Hash) -> bool {
        self.pools[strand.index()].entries.contains_key(id)
    }
}

#[derive(Default)]
pub(super) struct Agreement {
    round: u64,
    voters: usize,
    ordered: Vec<Hash>,
    // A competing block may be retried after one window, even if an
    // identical set of transactions wins the next round.
    deferred: BTreeMap<Hash, u64>,
}

impl Agreement {
    pub(super) fn forget(&mut self, victims: &BTreeSet<Hash>) {
        self.ordered.retain(|id| !victims.contains(id));
    }

    pub(super) fn expire(&mut self, now: u64) {
        if self.round != now / INTERVAL_MS {
            self.round = now / INTERVAL_MS;
            self.ordered.clear();
            self.voters = 0;
        }
    }
}

#[test]
fn deferred_decisions_survive_the_old_round_limit() -> Result<()> {
    let mut network = crate::network::Network::default();
    let strand = Strand::all()[0];
    let block = [42; 32];
    let round = (1u64 << 24) - 1;
    network.add(0, Node::new())?;
    network.tick(round * INTERVAL_MS)?;
    let node = network.node_mut(0)?;
    assert!(node.review(vec![(strand, block)]).is_err());
    network.tick(INTERVAL_MS)?;
    let agreement = &network.node(0)?.pools[strand.index()].agreement;
    assert_eq!(agreement.round, round + 1);
    assert_eq!(agreement.deferred.get(&block), Some(&round));
    Ok(())
}

/// The fourth public observation determines age. A single early report
/// cannot move a payment ahead of others. Each ballot has unique IDs.
fn supported(ballots: &[&Ballot]) -> Vec<Hash> {
    let mut ages = BTreeMap::<Hash, Vec<u64>>::new();
    for ballot in ballots {
        for (&id, &first) in ballot.inventory.ids().iter().zip(&ballot.first) {
            ages.entry(id).or_default().push(first);
        }
    }
    let mut ordered = Vec::new();
    for (id, mut rounds) in ages {
        if rounds.len() >= QUORUM {
            rounds.sort_unstable();
            ordered.push((rounds[QUORUM - 1], id));
        }
    }
    ordered.sort_unstable();
    ordered.into_iter().map(|(_, id)| id).collect()
}

// Compare exact fee rates without rounding fractional atoms or using
// floating point. The largest product fits in u128 on 64-bit targets.
pub(super) fn bid_order(a: (u64, usize), b: (u64, usize)) -> std::cmp::Ordering {
    let left = u128::from(a.0) * b.1 as u128;
    let right = u128::from(b.0) * a.1 as u128;
    right.cmp(&left)
}

#[test]
fn fee_rate_bids_use_exact_integer_comparisons() {
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(bid_order((10, 15_000), (8, 8_000)), Greater);
    assert_eq!(bid_order((9, 15_000), (8, 15_000)), Less);
    assert_eq!(bid_order((3, 15_000), (4, 20_000)), Equal);
    assert_eq!(bid_order((u64::MAX, 10_000), (u64::MAX - 1, 10_000)), Less);
}

impl Pool {
    /// Assembly and short-lived omission review agree on the same winners.
    /// A peer endorsement breaks ties, never overrides a higher fee rate.
    pub(super) fn select(
        &self,
        chain: &Ledger,
        proof_bytes: usize,
        pays_prover: bool,
        renewals: &[Hash],
        ages: crate::protocol::SpendAges,
    ) -> (Packing, BTreeSet<Hash>) {
        let mut selected = Packing::for_ticket(chain, proof_bytes, pays_prover);
        selected.ages = ages;
        let ranks: BTreeMap<_, _> = self
            .agreement
            .ordered
            .iter()
            .enumerate()
            .map(|(rank, &id)| (id, rank))
            .collect();
        let mut public: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, pending)| pending.embargo.is_none())
            .map(|(id, pending)| {
                let rank = ranks.get(id).copied().unwrap_or(usize::MAX);
                (*id, pending, rank)
            })
            .collect();
        // The map and stable sort preserve transaction ID order on a tie.
        public.sort_by(|(_, a, ra), (_, b, rb)| {
            bid_order((a.tx.miner_fee(), a.bytes), (b.tx.miner_fee(), b.bytes))
                .then_with(|| ra.cmp(rb))
                .then_with(|| {
                    a.advertised
                        .unwrap_or(u64::MAX)
                        .cmp(&b.advertised.unwrap_or(u64::MAX))
                })
        });

        let mut reviewed = BTreeSet::new();
        for (id, pending, rank) in public {
            if let Some(commitment) = pending.tx.renewal_commitment() {
                if renewals.binary_search(&commitment).is_err() {
                    continue;
                }
            }
            // Both placement paths check the same work requirement. A
            // rejected bid leaves room for the next eligible candidate.
            if rank != usize::MAX && selected.push_priority(&pending.tx, pending.bytes) {
                reviewed.insert(id);
            } else {
                selected.push_public(&pending.tx, pending.bytes);
            }
        }
        (selected, reviewed)
    }
}

impl Node {
    pub(crate) fn drop_templates(&mut self) {
        for pool in &mut self.pools {
            pool.agreement = Agreement::default();
        }
    }

    pub(crate) fn agree(
        &mut self,
        strand: Strand,
        round: u64,
        ballots: &[&Ballot],
        local_ids: &BTreeSet<Hash>,
    ) {
        let parent = self.ledger(strand).tip();
        let mut signers = BTreeSet::new();
        let panel: Vec<_> = ballots
            .iter()
            .copied()
            .filter(|vote| {
                vote.round == round
                    && vote.parent == parent
                    && vote.inventory.strand == strand
                    && signers.insert(vote.signer)
            })
            .take(PANEL)
            .collect();
        let pool = &mut self.pools[strand.index()];
        let agreement = &mut pool.agreement;
        agreement.round = round;
        agreement.voters = panel.len();
        agreement.ordered.clear();
        if panel.len() >= QUORUM {
            agreement.ordered = supported(&panel)
                .into_iter()
                .filter(|id| local_ids.contains(id))
                .collect();
        }
    }

    /// Latest window, qualifying peers and reviewed payments for native work.
    pub fn template_status(&self, strand: Strand) -> (u64, usize, usize) {
        let pool = &self.pools[strand.index()];
        let renewals = self.renewal_candidates([]);
        let extra = crate::ticket::renewal_bytes(&renewals);
        #[cfg(feature = "paid-checkpoints")]
        let (extra, pays_prover) = {
            let terms = self.paid_terms().ok();
            let proof = self.zerosync().filter(|_| terms.is_some());
            let attachment = proof.filter(|proof| {
                self.ledger(strand)
                    .active_checkpoint()
                    .is_none_or(|old| old.id() != proof.id())
            });
            let pays = proof.is_some_and(|p| p.paying_strand() == strand)
                && terms.is_some_and(|(_, reward)| reward > 0);
            (extra + crate::block::checkpoint_bytes(attachment), pays)
        };
        #[cfg(not(feature = "paid-checkpoints"))]
        let pays_prover = false;
        let (_, ids) = pool.select(
            self.ledger(strand),
            extra,
            pays_prover,
            &renewals,
            self.ledger(strand).next_spend_ages(),
        );
        (pool.agreement.round, pool.agreement.voters, ids.len())
    }

    pub(crate) fn omission(&self, block: &Block) -> Option<(Strand, Hash)> {
        let strand = block.strand();
        let chain = self.ledger(strand);
        let pool = &self.pools[strand.index()];
        if pool.agreement.ordered.is_empty()
            || block.master().parent() != chain.tip()
            || block.height() != chain.next_height()
        {
            return None;
        }
        let (_, mut required) = pool.select(
            chain,
            block.extra_bytes(),
            block.master().prover_reward() > 0,
            block.master().renewals(),
            block.master().spend_ages(),
        );
        for tx in block.transactions() {
            required.remove(&tx.id());
        }
        if required.is_empty() {
            return None;
        }
        let id = block.master().raw_id();
        let policy = &pool.agreement;
        if policy
            .deferred
            .get(&id)
            .is_some_and(|first| *first < policy.round)
        {
            return None;
        }
        Some((strand, id))
    }

    /// Only fully verified candidates reach this point. A retry in a later
    /// round must still pass all the normal chain checks.
    pub(crate) fn review(&mut self, omissions: Vec<(Strand, Hash)>) -> Result<()> {
        if omissions.is_empty() {
            return Ok(());
        }
        for (strand, id) in omissions {
            let policy = &mut self.pools[strand.index()].agreement;
            if policy.deferred.len() >= 64 && !policy.deferred.contains_key(&id) {
                policy.deferred.pop_first();
            }
            policy.deferred.insert(id, policy.round);
        }
        Err(Error(
            "payment omitted, retry after the next template round",
        ))
    }
}

#[test]
fn renewal_candidates_deduplicate_and_stop_at_the_ticket_limit() {
    let node = Node::new();
    let limit = crate::ticket::MAX_RENEWALS;
    let duplicates = (0..limit + 10).rev().flat_map(|i| {
        let mut id = [0; 32];
        id[..8].copy_from_slice(&i.to_be_bytes());
        [id, id]
    });
    let groups = node.renewal_candidates(duplicates);
    assert_eq!(groups.len(), limit);
    assert!(groups.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(&groups[0][..8], &10usize.to_be_bytes());
    assert_eq!(crate::ticket::renewal_bytes(&groups), 4 + 32 * limit);
    assert_eq!(crate::ticket::renewal_bytes(&[]), 0);
}

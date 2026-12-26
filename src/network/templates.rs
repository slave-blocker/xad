//! One immutable snapshot per signing endpoint. Exchange public IDs over
//! direct links only. The transport authenticates the source of each packet.
use super::Network;
use crate::codec::{Decode, Encode};
use crate::node::templates::{Ballot, MIN_SCORE, PANEL};
use crate::protocol::Strand;
use crate::relay::{Packet, Peer, Phase};
use crate::{Hash, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const FETCH_LIMIT: usize = 64;

impl Network {
    // Public inventory similarity remains the first criterion, even for
    // peers with a long record of supplying verified checkpoints.
    fn template_rank(
        &self,
        local: Peer,
        remote: Peer,
        score: crate::relay::Reputation,
    ) -> impl Ord + use<> {
        #[cfg(not(feature = "zerosync"))]
        let _ = (local, remote);
        (
            Reverse(score.basis_points),
            #[cfg(feature = "zerosync")]
            Reverse(self.checkpoint_service(local, remote)),
            Reverse(score.observations),
        )
    }

    pub(super) fn exchange_templates(&mut self, round: u64) -> Result<()> {
        let peers: Vec<_> = self
            .nodes
            .keys()
            .copied()
            .filter(|&p| self.nodes[&p].halt_proof().is_none() && self.peers(p).next().is_some())
            .collect();
        for strand in Strand::all() {
            if !peers
                .iter()
                .any(|p| !self.nodes[p].inventory(strand).ids().is_empty())
            {
                continue;
            }
            // Freeze all ballots before any peer fetches missing transactions.
            let mut snapshots = BTreeMap::new();
            for &peer in &peers {
                let signer = self.node_mut(peer)?;
                let bytes = signer.ballot(peer, strand, round);
                let snapshot = Ballot::open(&bytes, peer, signer.template_key(), strand, round)?;
                snapshots.insert(peer, snapshot);
            }
            for &local in &peers {
                self.update_template(local, strand, round, &snapshots)?;
            }
        }
        Ok(())
    }

    fn update_template(
        &mut self,
        local: Peer,
        strand: Strand,
        round: u64,
        snapshots: &BTreeMap<Peer, Ballot>,
    ) -> Result<()> {
        let parent = snapshots[&local].parent;
        let mut candidates = Vec::new();
        let mut missing = BTreeMap::new();
        let links: Vec<_> = self.peers(local).collect();
        for remote in links {
            let Some(ballot) = snapshots.get(&remote) else {
                continue;
            };
            if ballot.parent != parent {
                continue;
            }
            let node = self.node_mut(local)?;
            node.observe(remote, &ballot.inventory)?;
            for id in ballot.inventory.ids() {
                if missing.len() == FETCH_LIMIT {
                    break;
                }
                if !node.knows_payment(strand, id) {
                    missing.entry(*id).or_insert(remote);
                }
            }
            let score = node.strand_reputation(remote, strand);
            if score.observations > 0 && score.basis_points >= MIN_SCORE {
                candidates.push((self.template_rank(local, remote, score), remote));
            }
        }
        // A newly fetched payment must pass the normal relay checks and
        // wait for the next local public snapshot before it can be reserved.
        self.fetch_payments(local, strand, missing)?;
        candidates.sort_unstable();
        let panel = self.panel(local, candidates.into_iter().map(|(_, peer)| peer));
        let ballots: Vec<_> = panel.iter().map(|peer| &snapshots[peer]).collect();
        let own = snapshots[&local].inventory.ids();
        self.node_mut(local)?.agree(strand, round, &ballots, own);
        Ok(())
    }

    fn panel(&self, local: Peer, ranked: impl Iterator<Item = Peer>) -> Vec<Peer> {
        // Pick the highest-scoring link in each latency range first.
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut others = Vec::new();
        for peer in ranked {
            let bucket = match self.links[&(local, peer)] {
                0..=25 => 0,
                26..=60 => 1,
                61..=100 => 2,
                101..=200 => 3,
                _ => 4,
            };
            if seen.insert(bucket) {
                selected.push(peer);
            } else {
                others.push(peer);
            }
        }
        selected.extend(others.into_iter().take(PANEL - selected.len()));
        selected
    }

    fn fetch_payments(
        &mut self,
        local: Peer,
        strand: Strand,
        missing: BTreeMap<Hash, Peer>,
    ) -> Result<()> {
        for (id, remote) in missing {
            let Some(tx) = self.node(remote)?.public_transaction(strand, &id) else {
                continue;
            };
            let bytes = Packet {
                phase: Phase::Fluff,
                transaction: tx.clone().into(),
            }
            .bytes();
            let packet = Packet::from_bytes(&bytes)?;
            let now = self.clock;
            // A conflict or full pool at the recipient is local to this ID.
            if self.node_mut(local)?.receive(remote, packet, now).is_ok() {
                self.transfer_attachment(remote, local, strand, id);
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "zerosync"))]
#[test]
fn paid_relay_credit_breaks_mempool_ties_until_idle() {
    use crate::relay::Reputation;
    let mut net = Network::default();
    let score = Reputation {
        observations: 1,
        basis_points: 9000,
    };
    let established = Reputation {
        observations: 50,
        ..score
    };
    let closer = Reputation {
        basis_points: 9001,
        ..score
    };
    net.record_delivery(1, 2, [1; 40]);
    net.clock += 1000;
    net.record_delivery(1, 2, [2; 40]);
    net.record_delivery(1, 2, [2; 40]);
    assert_eq!(net.checkpoint_service(1, 2), (2, 1000));
    assert!(net.template_rank(1, 2, score) < net.template_rank(1, 3, established));
    assert!(net.template_rank(1, 3, closer) < net.template_rank(1, 2, score));
    net.clock += 3_600_000;
    net.record_delivery(1, 2, [1; 40]);
    assert_eq!(net.checkpoint_service(1, 2), (0, 0));
    assert!(net.template_rank(1, 3, established) < net.template_rank(1, 2, score));
    net.record_delivery(1, 2, [3; 40]);
    assert_eq!(net.checkpoint_service(1, 2), (1, 0));
}

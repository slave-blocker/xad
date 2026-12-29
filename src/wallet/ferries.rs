//! Assemble and compare complete candidate lists on the wallet's own tip.
//! The miner reports signed seat notices. Counts are derived locally.
use super::Wallet;
use crate::codec::{Decode, Encode};
use crate::network::Network;
use crate::protocol::{OutputId, Strand};
use crate::relay::Peer;
use crate::transaction::{BATCH_SIZE, FerryRoster, RENEWAL_FEE};
use crate::wallet::FerryReadiness;
use crate::{Hash, Result};
use std::cmp::Reverse;
use std::collections::BTreeMap;

const _: () = assert!(BATCH_SIZE == u64::BITS as usize);

/// A snapshot for one exact roster. Each bit identifies a distinct output,
/// never a wallet identity. A receipt can appear in many miners' views.
pub struct FerryCandidate {
    pub choice: usize,
    pub partition: Hash,
    pub roster: FerryRoster,
    own: u64,
    reports: BTreeMap<Peer, u64>,
    receipts: BTreeMap<Peer, usize>,
}

impl Wallet {
    pub fn ferry_candidates(
        &self,
        network: &Network,
        local: Peer,
        strand: Strand,
        id: OutputId,
    ) -> Result<Vec<FerryCandidate>> {
        self.check_ferry(network.node(local)?.ledger(strand), id, RENEWAL_FEE)?;
        FerryCandidate::discover(network, local, strand, id)
    }
}

impl FerryCandidate {
    /// Query only the local node and its direct links. Verify each distinct
    /// notice against the wallet's ledger even if several miners return it.
    pub fn discover(
        network: &Network,
        local: Peer,
        strand: Strand,
        id: OutputId,
    ) -> Result<Vec<Self>> {
        let observer = network.node(local)?;
        observer.ensure_running()?;
        let chain = observer.ledger(strand);
        let Some(round) = chain.ferry_round()? else {
            return Ok(Vec::new());
        };
        let mut candidates = Vec::new();
        for (index, (partition, ids)) in round.choices(id).enumerate() {
            let Some(roster) = chain.ferry_candidate(id, partition)? else {
                continue;
            };
            let mut reports = BTreeMap::new();
            let mut own = 0;
            for (position, &seat) in ids.iter().enumerate() {
                let bit = 1u64 << position;
                if seat == id {
                    own = bit;
                }
                let mut verified = None;
                for peer in std::iter::once(local).chain(network.peers(local)) {
                    let Some(signal) = network.ferry_signal(peer, strand, partition, seat) else {
                        continue;
                    };
                    if signal.directory() != roster.directory() || signal.tip() != chain.tip() {
                        continue;
                    }
                    if !reports.contains_key(&peer) {
                        let Some(offer) = network.ferry_proposal(peer, strand, partition, seat)
                        else {
                            continue;
                        };
                        if offer.roster().directory() != roster.directory()
                            || offer.round() != partition
                            || network.node(peer)?.verify_ferry_proposal(offer).is_err()
                            || offer.check_view(chain).is_err()
                        {
                            continue;
                        }
                    }
                    let bytes = signal.bytes();
                    if verified.as_ref() != Some(&bytes) {
                        let decoded = FerryReadiness::from_bytes(&bytes)?;
                        if decoded.verify(chain, network.elapsed_ms()).is_err() {
                            continue;
                        }
                        verified = Some(bytes);
                    }
                    *reports.entry(peer).or_insert(0) |= bit;
                }
            }
            // Only request neighbor work when this collector could board.
            // A receipt attests delivery of a public roster, never a seat.
            let mut receipts = BTreeMap::new();
            for (&peer, &mask) in &reports {
                if mask.count_ones() as usize >= BATCH_SIZE - 1 {
                    let invitation = network.confirm_ferry(peer, partition, &roster)?;
                    let count = network.verify_ferry_invitation(local, peer, &invitation)?;
                    receipts.insert(peer, count);
                }
            }
            candidates.push(Self {
                choice: index + 1,
                partition,
                roster,
                own,
                reports,
                receipts,
            });
        }
        // A wallet looking to board cares first about the other 63 seats
        // sharing one collector. A split set of reports cannot close a ferry.
        candidates.sort_by_key(|c| {
            Reverse((
                c.other_ready(),
                c.ready(),
                c.best_receipts(),
                c.unique_ready(),
            ))
        });
        Ok(candidates)
    }

    /// None means no invitation requested. A verified solo proposal has zero receipts.
    pub fn receipts_at(&self, peer: Peer) -> Option<usize> {
        self.receipts.get(&peer).copied()
    }

    pub fn best_receipts(&self) -> Option<usize> {
        self.best_collector()
            .and_then(|peer| self.receipts_at(peer))
    }

    pub fn observers(&self) -> usize {
        self.reports.len()
    }

    pub fn unique_ready(&self) -> usize {
        self.reports
            .values()
            .fold(0u64, |seen, mask| seen | mask)
            .count_ones() as usize
    }

    pub fn ready_at(&self, peer: Peer) -> usize {
        self.reports
            .get(&peer)
            .copied()
            .unwrap_or_default()
            .count_ones() as usize
    }

    pub fn collectors(&self) -> impl Iterator<Item = Peer> + '_ {
        self.reports.keys().copied()
    }

    pub fn best_collector(&self) -> Option<Peer> {
        self.reports
            .iter()
            .max_by_key(|&(&peer, &mask)| {
                (
                    (mask & !self.own).count_ones(),
                    mask.count_ones(),
                    self.receipts_at(peer),
                    Reverse(peer),
                )
            })
            .map(|(&peer, _)| peer)
    }

    pub fn ready(&self) -> usize {
        self.best_collector().map_or(0, |p| self.ready_at(p))
    }

    pub fn other_ready(&self) -> usize {
        self.reports
            .values()
            .map(|&mask| (mask & !self.own).count_ones() as usize)
            .max()
            .unwrap_or(0)
    }

    pub fn missing_only_me(&self) -> bool {
        self.other_ready() == BATCH_SIZE - 1 && self.ready() == BATCH_SIZE - 1
    }
}

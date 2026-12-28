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
use std::collections::{BTreeMap, BTreeSet};

const _: () = assert!(BATCH_SIZE == u64::BITS as usize);

#[derive(Default)]
pub struct FerryFilter<'a> {
    pub pin: Option<Peer>,
    pub companions: &'a [OutputId],
    pub directory: Option<Hash>,
    /// Only count invitations that collectors have already published.
    pub passive: bool,
}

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
        Self::discover_for(network, local, strand, id, FerryFilter::default())
    }

    pub fn discover_for(
        network: &Network,
        local: Peer,
        strand: Strand,
        id: OutputId,
        filter: FerryFilter<'_>,
    ) -> Result<Vec<Self>> {
        let observer = network.node(local)?;
        observer.ensure_running()?;
        let chain = observer.ledger(strand);
        let Some(round) = chain.ferry_round()? else {
            return Ok(Vec::new());
        };
        let peers = std::iter::once(local)
            .chain(network.peers(local))
            .filter(|&p| filter.pin.is_none_or(|selected| selected == p))
            .collect::<Vec<_>>();
        let mut candidates = Vec::new();
        let mut verified = BTreeSet::new();
        let mut directories = BTreeSet::new();
        for (index, (partition, ids)) in round.choices(id).enumerate() {
            if !filter
                .companions
                .iter()
                .all(|other| ids.binary_search(other).is_ok())
            {
                continue;
            }
            let Some(roster) = chain.ferry_candidate(id, partition)? else {
                continue;
            };
            if filter.directory.is_some_and(|d| d != roster.directory())
                || !directories.insert(roster.directory())
            {
                continue;
            }
            let mut reports = BTreeMap::new();
            let mut own = 0;
            for (position, &seat) in ids.iter().enumerate() {
                let bit = 1u64 << position;
                if seat == id {
                    own = bit;
                }
                for &peer in &peers {
                    let Some(signal) = network.ferry_signal(peer, strand, partition, seat) else {
                        continue;
                    };
                    if signal.tip() != chain.tip() || !signal.includes(round, partition) {
                        continue;
                    }
                    // Verify each signed bitmap once across peers AND directories.
                    let bytes = signal.bytes();
                    if !verified.contains(&bytes) {
                        let decoded = FerryReadiness::from_bytes(&bytes)?;
                        if decoded.verify(chain, network.elapsed_ms()).is_err() {
                            continue;
                        }
                        verified.insert(bytes);
                    }
                    *reports.entry(peer).or_insert(0u64) |= bit;
                }
            }
            let mut receipts = BTreeMap::new();
            for &peer in &peers {
                if let Some(count) =
                    network.ferry_advertisement(local, peer, strand, roster.directory())
                {
                    receipts.insert(peer, count);
                } else if !filter.passive
                    && reports
                        .get(&peer)
                        .is_some_and(|mask| mask.count_ones() as usize >= BATCH_SIZE - 1)
                {
                    // Solicit an invitation only for a near-complete roster.
                    let invitation = network.invite_ferry(peer, partition, &roster)?;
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
        // Never pool disjoint sets of notices to manufacture a ready ferry.
        candidates.sort_by_key(|c| {
            (
                Reverse((
                    c.other_ready(),
                    c.ready(),
                    c.best_receipts(),
                    c.unique_ready(),
                )),
                c.roster.directory(),
            )
        });
        Ok(candidates)
    }

    pub fn advertisers(&self) -> usize {
        self.receipts.len()
    }

    /// Advertisers of this directory holding this seat's current readiness.
    pub fn carriers(&self) -> impl Iterator<Item = Peer> + '_ {
        self.reports.iter().filter_map(|(&peer, mask)| {
            (mask & self.own != 0 && self.receipts.contains_key(&peer)).then_some(peer)
        })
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
            .keys()
            .chain(self.receipts.keys())
            .copied()
            .max_by_key(|&peer| {
                let mask = self.reports.get(&peer).copied().unwrap_or_default();
                (
                    (mask & !self.own).count_ones(),
                    mask.count_ones(),
                    self.receipts_at(peer),
                    Reverse(peer),
                )
            })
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

/// Count unique directories in a single wallet snapshot. Advertisers
/// and propagation receipts never add seats or spending authorizations.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FerryCoverage {
    pub eligible: usize,
    pub advertised: usize,
    /// An advertiser of this exact directory also has the owner's notice.
    pub carried: usize,
    pub ready: usize,
    pub signalled: usize,
    pub propagated: usize,
}

impl FerryCoverage {
    pub fn measure(candidates: &[FerryCandidate]) -> Self {
        let mut coverage = Self::default();
        for c in candidates {
            coverage.eligible += 1;
            coverage.advertised += usize::from(c.advertisers() > 0);
            coverage.carried += usize::from(c.carriers().next().is_some());
            coverage.ready += usize::from(c.other_ready() == BATCH_SIZE - 1);
            coverage.signalled += usize::from(c.reports.values().any(|mask| mask & c.own != 0));
            coverage.propagated += usize::from(c.receipts.values().any(|&count| count > 0));
        }
        coverage
    }
}

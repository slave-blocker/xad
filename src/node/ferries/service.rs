//! Wallet observations of signed solicitations and their public outcomes.
//! A proposal requests one signature per seat. Replaying a proposal does
//! not create a second request or a second successful departure.
use super::{BATCH_SIZE, FerryReputation, FerryRoster, Hash, Node, OutputId, Strand};
use crate::ledger::Ledger;
use std::collections::BTreeSet;

const MAX_PAYMENT_SIGNATURES: usize = 3;

pub(super) struct Request {
    anchor: Hash,
    seats: [OutputId; BATCH_SIZE],
    submitted: Option<(u64, Hash)>,
    published: bool,
    seen_current: bool,
}

impl Request {
    pub(super) fn new(roster: &FerryRoster, anchor: Hash) -> Self {
        Self {
            anchor,
            seats: std::array::from_fn(|i| roster.seats()[i].output()),
            submitted: None,
            published: false,
            seen_current: false,
        }
    }

    fn submitted(&mut self, height: u64, id: Hash) {
        if self.submitted != Some((height, id)) {
            self.submitted = Some((height, id));
            self.seen_current = false;
        }
    }
}

#[derive(Default, Debug)]
pub struct FerryService {
    pub requests: usize,
    pub accepted: usize,
    pub published: usize,
    pub settled: usize,
    pub published_groups: usize,
    pub settled_groups: usize,
}

impl FerryService {
    /// Local defaults. One complete group can bootstrap a quiet strand.
    /// Additional signatures require current public evidence and a history
    /// of converting requests to real, confirmed payments.
    fn allowance(&self, live: usize) -> usize {
        if live == 0
            || self.settled_groups == 0
            || 2 * self.published < self.accepted
            || 2 * self.settled < self.published
            || 3 * self.settled < self.requests
        {
            return 1;
        }
        if self.settled_groups >= 2 && 2 * self.settled >= self.requests {
            MAX_PAYMENT_SIGNATURES
        } else {
            2
        }
    }

    pub fn efficiency_percent(&self) -> usize {
        (100 * self.settled)
            .checked_div(self.requests)
            .unwrap_or_default()
    }
}

impl FerryReputation {
    /// Link the coordinator's accepted submission to a reviewed directory.
    /// This earns no publication credit while the transaction is private.
    pub fn submitted(&mut self, strand: Strand, directory: Hash, height: u64, txid: Hash) {
        if let Some(request) = self.recent.iter_mut().rev().find_map(|((s, _, d), row)| {
            if *s == strand && *d == directory {
                row.request.as_mut()
            } else {
                None
            }
        }) {
            request.submitted(height, txid);
        }
    }

    /// The caller checks the link. Match actual transaction IDs, excluding
    /// private stems at both ends and transactions from another branch.
    pub fn shared_public(local: &Node, peer: &Node, strand: Strand) -> BTreeSet<Hash> {
        if local.halt_proof().is_some()
            || peer.halt_proof().is_some()
            || local.ledger(strand).tip() != peer.ledger(strand).tip()
        {
            return BTreeSet::new();
        }
        peer.public_ferries(strand)
            .filter_map(|(id, _)| local.public_transaction(strand, &id).map(|_| id))
            .collect()
    }

    pub fn observe_public(&mut self, strand: Strand, shared: &BTreeSet<Hash>) {
        for ((s, _, _), row) in &mut self.recent {
            if *s == strand
                && let Some(request) = &mut row.request
                && let Some((_, id)) = request.submitted
                && shared.contains(&id)
            {
                request.published = true;
                request.seen_current = true;
            }
        }
    }

    pub fn service(&self, chain: &Ledger) -> FerryService {
        self.tally(chain.strand(), |h, id| chain.ferry_confirmed_at(h, id))
    }

    fn tally(&self, strand: Strand, confirmed: impl Fn(u64, &Hash) -> bool) -> FerryService {
        let mut service = FerryService::default();
        let mut accepted = BTreeSet::new();
        let mut published = BTreeSet::new();
        let mut settled = BTreeSet::new();
        let mut public_groups = BTreeSet::new();
        let mut settled_groups = BTreeSet::new();
        for ((s, _, directory), row) in &self.recent {
            let Some(request) = &row.request else {
                continue;
            };
            if *s != strand {
                continue;
            }
            service.requests += BATCH_SIZE;
            let ids = request.seats.iter().map(|&id| (request.anchor, id));
            accepted.extend(ids.clone());
            if request.published {
                public_groups.insert(*directory);
                published.extend(ids.clone());
            }
            if request.seen_current
                && let Some((height, txid)) = request.submitted
                && confirmed(height, &txid)
            {
                settled_groups.insert(*directory);
                settled.extend(ids);
            }
        }
        service.accepted = accepted.len();
        service.published = published.len();
        service.settled = settled.len();
        service.published_groups = public_groups.len();
        service.settled_groups = settled_groups.len();
        service
    }

    pub fn signature_limit(&self, service: &FerryService, live: usize) -> usize {
        if !self.clean() || self.value() <= 0 {
            return 1;
        }
        service.allowance(live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::BLOCKS_PER_MONTH;

    fn proposal(score: &mut FerryReputation, n: u8, first: u32) -> Result<(), crate::Error> {
        let row = score.observation((Strand::new(0)?, [n; 32], [n; 32]));
        row.request = Some(Box::new(Request {
            anchor: [7; 32],
            seats: std::array::from_fn(|i| OutputId {
                height: 1 + (i / 4) as u64 * BLOCKS_PER_MONTH,
                index: first + (i % 4) as u32,
            }),
            submitted: None,
            published: false,
            seen_current: false,
        }));
        row.first_match_timely = Some(true);
        Ok(())
    }

    #[test]
    fn ferry_miss_limits_signatures_without_adding_requests_or_service() -> crate::Result<()> {
        let peer = Node::new();
        let s = Strand::new(0)?;
        let mut score = FerryReputation::default();
        score.track_peer(&peer);
        proposal(&mut score, 1, 0)?;
        score.closed(s, [1; 32], [1; 32]);
        score.submitted(s, [1; 32], 4, [11; 32]);
        score.observe_public(s, &BTreeSet::from([[11; 32]]));
        assert_eq!(score.signature_limit(&score.tally(s, |_, _| true), 1), 2);

        assert!(score.missed_opportunity(&peer, s, [2; 32], [2; 32]));
        score.submitted(s, [2; 32], 5, [12; 32]);
        score.observe_public(s, &BTreeSet::from([[12; 32]]));
        let history = score.tally(s, |_, _| true);
        assert_eq!((history.requests, history.accepted), (64, 64));
        assert_eq!((history.published_groups, history.settled_groups), (1, 1));
        assert_eq!(score.value(), 2);
        assert_eq!(score.signature_limit(&history, 1), 1);
        Ok(())
    }

    #[test]
    fn ferry_service_requires_live_evidence_and_deduplicates_overlapping_seats() -> crate::Result<()>
    {
        let s = Strand::new(0)?;
        let mut score = FerryReputation::default();
        proposal(&mut score, 1, 0)?;
        proposal(&mut score, 2, 1)?;
        score.submitted(s, [1; 32], 4, [11; 32]);
        let public = BTreeSet::from([[11; 32]]);
        score.observe_public(Strand::new(1)?, &public);
        assert_eq!(score.tally(s, |_, _| true).published, 0);
        score.observe_public(s, &public);
        score.observe_public(s, &public);
        let history = score.tally(s, |h, id| h == 4 && *id == [11; 32]);
        assert_eq!((history.requests, history.accepted), (128, 80));
        assert_eq!((history.published, history.settled), (64, 64));
        assert_eq!(history.efficiency_percent(), 50);
        assert_eq!(score.signature_limit(&history, 0), 1);
        assert_eq!(score.signature_limit(&history, 1), 2);
        // A new closure must itself go public. A publication under the
        // old parent does not establish that this variant was relayed.
        score.submitted(s, [1; 32], 5, [12; 32]);
        assert_eq!(score.tally(s, |_, _| true).settled, 0);
        score.observe_public(s, &BTreeSet::from([[12; 32]]));
        assert_eq!(score.tally(s, |_, _| true).settled, 64);
        assert_eq!(score.tally(s, |_, _| false).settled, 0);
        proposal(&mut score, 3, 5)?;
        score.submitted(s, [3; 32], 6, [13; 32]);
        score.observe_public(s, &BTreeSet::from([[13; 32]]));
        let history = score.tally(s, |_, _| true);
        assert_eq!(history.settled_groups, 2);
        assert_eq!(score.signature_limit(&history, 1), 3);
        score.abandoned(s, [2; 32], [2; 32]);
        assert_eq!(score.signature_limit(&history, 1), 1);
        Ok(())
    }

    #[test]
    fn ferry_service_rejects_low_publication_settlement_or_efficiency() {
        let mut service = FerryService {
            requests: 192,
            accepted: 128,
            published: 64,
            settled: 64,
            settled_groups: 1,
            published_groups: 1,
        };
        assert_eq!(service.allowance(1), 2);
        service.requests = 256;
        assert_eq!(service.allowance(10), 1);
        service.requests = 192;
        service.accepted = 192;
        assert_eq!(service.allowance(10), 1);
        service.published = 192;
        assert_eq!(service.allowance(10), 1);
    }
}

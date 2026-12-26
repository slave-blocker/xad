//! Direct links carry the same bounded packet as an offline import.
#[cfg(feature = "paid-checkpoints")]
mod bootstrap;
use super::Network;
use crate::relay::Peer;
use crate::ticket::RandomX;
use crate::zerosync::Checkpoint;
use crate::{Result, require};
use std::collections::{BTreeSet, VecDeque};

// Only locally verified improvements count. A disconnect ends the observation
// period. The remote node cannot supply its own timestamps or scores.
#[derive(Default)]
pub(super) struct Deliveries {
    best: Option<[u8; 40]>,
    count: u64,
    first: u64,
    last: u64,
}

const IDLE_MS: u64 = 3_600_000;

impl Network {
    /// An empty paid node can use the strongest settled receipt to anchor
    /// discarded history. Initialized nodes always use native fork choice.
    pub fn synchronize_zerosync(
        &mut self,
        local: Peer,
        engine: &mut RandomX,
        now: u64,
    ) -> Result<Option<Peer>> {
        self.node(local)?.ensure_running()?;
        #[cfg(feature = "paid-checkpoints")]
        if let Some(peer) = self.bootstrap(local, engine, now)? {
            return Ok(Some(peer));
        }
        let Some(peer) = self.heaviest_zerosync_peer(local)? else {
            return Ok(None);
        };
        self.synchronize_all(local, peer, engine, now)?;
        Ok(Some(peer))
    }

    pub(super) fn record_delivery(&mut self, local: Peer, remote: Peer, work: [u8; 40]) {
        let entry = self.deliveries.entry((local, remote)).or_default();
        if entry.best.is_some_and(|old| old >= work) {
            return;
        }
        if entry.count == 0 || self.clock.saturating_sub(entry.last) >= IDLE_MS {
            entry.count = 0;
            entry.first = self.clock;
        }
        entry.best = Some(work);
        entry.last = self.clock;
        entry.count = entry.count.saturating_add(1);
    }

    /// Verified advances and observed span in milliseconds over this link.
    pub fn checkpoint_service(&self, local: Peer, remote: Peer) -> (u64, u64) {
        self.deliveries
            .get(&(local, remote))
            .filter(|s| self.clock.saturating_sub(s.last) < IDLE_MS)
            .map_or((0, 0), |s| (s.count, s.last.saturating_sub(s.first)))
    }

    /// Pick a sync source by independently verified checkpoint work.
    /// This does not install state or change the native fork rule.
    pub fn heaviest_zerosync_peer(&self, local: Peer) -> Result<Option<Peer>> {
        let receiver = self.node(local)?;
        receiver.ensure_running()?;
        let mut best: Option<(Peer, Checkpoint)> = None;
        for peer in self.peers(local) {
            let Some(offer) = self.node(peer)?.zerosync() else {
                continue;
            };
            let Ok(proof) = Checkpoint::verify(offer.as_bytes()) else {
                continue;
            };
            if receiver.prefers_offer(&proof)
                && best
                    .as_ref()
                    .is_none_or(|(_, p)| proof.preferred_offer_to(p))
            {
                best = Some((peer, proof));
            }
        }
        Ok(best.map(|(peer, _)| peer))
    }

    /// Forward a newly accepted packet once per reachable receiver.
    /// Peers still catching up can fetch it again during ordinary sync.
    pub fn relay_zerosync(&mut self, source: Peer) -> Result<usize> {
        self.node(source)?.ensure_running()?;
        let Some(id) = self.node(source)?.zerosync().map(Checkpoint::id) else {
            return Ok(0);
        };
        let mut queue = VecDeque::from([source]);
        let mut seen = BTreeSet::from([source]);
        let mut accepted = 0;
        while let Some(from) = queue.pop_front() {
            for peer in self.peers(from).collect::<Vec<_>>() {
                if !seen.insert(peer) {
                    continue;
                }
                if self.node(peer)?.zerosync().is_some_and(|p| p.id() == id) {
                    queue.push_back(peer);
                } else if self.fetch_zerosync(peer, from) == Ok(true) {
                    accepted += 1;
                    queue.push_back(peer);
                }
            }
        }
        Ok(accepted)
    }

    /// Ignore lower-ranked announcements before transferring a seal. A receiver
    /// independently verifies every new packet against its own node.
    pub fn fetch_zerosync(&mut self, local: Peer, remote: Peer) -> Result<bool> {
        require(
            self.links.contains_key(&(local, remote)),
            "unconnected peer",
        )?;
        let receiver = self.node(local)?;
        receiver.ensure_running()?;
        let sender = self.node(remote)?;
        sender.ensure_running()?;
        let Some(offer) = sender.zerosync() else {
            return Ok(false);
        };
        if !receiver.prefers_offer(offer) {
            return Ok(false);
        }
        let packet = offer.as_bytes().to_vec();
        self.receive_zerosync(local, remote, &packet)
    }

    /// Receive bytes from an established peer. The network never installs
    /// a peer's state or accepts a peer-supplied claim of verification.
    pub fn receive_zerosync(&mut self, local: Peer, remote: Peer, packet: &[u8]) -> Result<bool> {
        require(
            self.links.contains_key(&(local, remote)),
            "unconnected peer",
        )?;
        self.node(remote)?.ensure_running()?;
        let previous = self.node(local)?.zerosync().map(|p| *p.chainwork());
        let accepted = self.node_mut(local)?.import_zerosync(packet)?;
        if accepted
            && let Some(proof) = self.node(local)?.zerosync()
            && previous.is_none_or(|old| *proof.chainwork() > old)
        {
            self.record_delivery(local, remote, *proof.chainwork());
        }
        Ok(accepted)
    }
}

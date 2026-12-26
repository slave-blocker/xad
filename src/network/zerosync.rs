//! Direct links carry the same bounded packet as an offline import.
use super::Network;
use crate::relay::Peer;
use crate::zerosync::Checkpoint;
use crate::{Result, require};
use std::collections::{BTreeSet, VecDeque};

impl Network {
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
            let prior = best.as_ref().map(|(_, p)| p).or(receiver.zerosync());
            if prior.is_none_or(|p| proof.preferred_to(p)) {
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
        if receiver
            .zerosync()
            .is_some_and(|ours| !offer.preferred_to(ours))
        {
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
        self.node_mut(local)?.import_zerosync(packet)
    }
}

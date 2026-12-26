//! Direct links carry the same bounded packet as an offline import.
use super::Network;
use crate::relay::Peer;
use crate::{Result, require};

impl Network {
    /// Ignore stale announcements before transferring a seal. A receiver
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
            .is_some_and(|ours| !offer.advances(ours))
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

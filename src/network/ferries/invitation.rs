//! A collector delivers one public roster to its direct neighbors. Only
//! their authenticated replies cross back. No passenger notices travel here.
use super::{Network, Peer};
use crate::codec::{Decode, Encode, Reader};
use crate::node::{FerryProposal, FerryReceipt};
use crate::protocol::Strand;
use crate::relay::MAX_PEERS;
use crate::transaction::FerryRoster;
use crate::{Hash, Result, require};
use std::collections::{BTreeMap, BTreeSet};

pub struct FerryInvitation {
    proposal: FerryProposal,
    receipts: BTreeMap<Peer, FerryReceipt>,
}

impl FerryInvitation {
    pub fn proposal(&self) -> &FerryProposal {
        &self.proposal
    }
}

impl Encode for FerryInvitation {
    fn encode(&self, out: &mut Vec<u8>) {
        self.proposal.encode(out);
        (self.receipts.len() as u8).encode(out);
        for (peer, receipt) in &self.receipts {
            peer.encode(out);
            receipt.encode(out);
        }
    }
}

impl Decode for FerryInvitation {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let proposal = FerryProposal::decode(r)?;
        let count = u8::decode(r)? as usize;
        require(count <= MAX_PEERS, "too many ferry receipts")?;
        let mut receipts = BTreeMap::new();
        for _ in 0..count {
            let peer = Peer::decode(r)?;
            require(
                receipts
                    .last_key_value()
                    .is_none_or(|(&last, _)| last < peer),
                "duplicate or unordered ferry receipt",
            )?;
            receipts.insert(peer, FerryReceipt::decode(r)?);
        }
        Ok(Self { proposal, receipts })
    }
}

impl Network {
    /// Retain explicit advertisements for wallet discovery, including
    /// sparse rosters. Repeated work by one collector replaces one record.
    pub fn advertise_ferry(&mut self, collector: Peer, invitation: FerryInvitation) -> Result<()> {
        self.verify_ferry_invitation(collector, collector, &invitation)?;
        let proposal = invitation.proposal();
        let key = (proposal.strand(), proposal.roster().directory());
        let node = &self.nodes[&collector];
        let ads = self.invitations.entry(collector).or_default();
        ads.retain(|(strand, _), old| node.ledger(*strand).tip() == old.proposal.tip());
        require(
            ads.contains_key(&key) || ads.len() < 512,
            "ferry advertisement limit",
        )?;
        ads.insert(key, invitation);
        Ok(())
    }

    /// The links, session keys and tip may have changed since publication.
    pub(crate) fn ferry_advertisement(
        &self,
        local: Peer,
        collector: Peer,
        strand: Strand,
        directory: Hash,
    ) -> Option<usize> {
        let advertisement = self
            .invitations
            .get(&collector)?
            .get(&(strand, directory))?;
        self.verify_ferry_invitation(local, collector, advertisement)
            .ok()
    }

    pub fn invite_ferry(
        &self,
        collector: Peer,
        partition: Hash,
        roster: &FerryRoster,
    ) -> Result<FerryInvitation> {
        let source = self.node(collector)?;
        let proposal = source.propose_ferry(partition, roster)?;
        let wire = proposal.bytes();
        let mut receipts = BTreeMap::new();
        let mut seen = BTreeSet::from([source.template_key().compress()]);
        for peer in self.peers(collector) {
            let receiver = self.node(peer)?;
            if receiver.halt_proof().is_some()
                || receiver.ledger(proposal.strand()).tip() != proposal.tip()
                || !seen.insert(receiver.template_key().compress())
            {
                continue;
            }
            let delivered = FerryProposal::from_bytes(&wire)?;
            if let Ok(receipt) = FerryReceipt::issue(source, receiver, &delivered) {
                receipts.insert(peer, FerryReceipt::from_bytes(&receipt.bytes())?);
            }
        }
        Ok(FerryInvitation { proposal, receipts })
    }

    /// The simulated transport supplies the authenticated keys and topology.
    /// Never trust a count or public key supplied by a coordinator.
    pub fn verify_ferry_invitation(
        &self,
        local: Peer,
        collector: Peer,
        invitation: &FerryInvitation,
    ) -> Result<usize> {
        require(
            local == collector || self.links.contains_key(&(local, collector)),
            "unconnected ferry coordinator",
        )?;
        let observer = self.node(local)?;
        observer.ensure_running()?;
        let source = self.node(collector)?;
        let proposal = invitation.proposal();
        source.verify_ferry_proposal(proposal)?;
        proposal.check_view(observer.ledger(proposal.strand()))?;
        let mut seen = BTreeSet::from([source.template_key().compress()]);
        for (&peer, receipt) in &invitation.receipts {
            require(
                self.links.contains_key(&(collector, peer)),
                "unconnected ferry witness",
            )?;
            let receiver = self.node(peer)?;
            require(
                seen.insert(receiver.template_key().compress()),
                "duplicate ferry witness",
            )?;
            receipt.verify(source, receiver, proposal)?;
        }
        Ok(invitation.receipts.len())
    }
}

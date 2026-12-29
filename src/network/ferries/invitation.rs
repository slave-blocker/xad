//! A collector delivers one public roster to its direct neighbors. Only
//! their authenticated replies cross back. No passenger notices travel here.
use super::{Network, Peer};
use crate::codec::{Decode, Encode, Reader};
use crate::node::{FerryProposal, FerryReceipt};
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
    pub fn invite_ferry(
        &self,
        collector: Peer,
        partition: Hash,
        roster: &FerryRoster,
    ) -> Result<FerryInvitation> {
        let source = self.node(collector)?;
        let proposal = source.propose_ferry(partition, roster)?;
        self.gather_receipts(collector, proposal)
    }

    /// Ask neighbors to acknowledge the very proposal that was sent back
    /// to the first interested wallet. Each receipt set uses current links.
    pub fn confirm_ferry(
        &self,
        collector: Peer,
        partition: Hash,
        roster: &FerryRoster,
    ) -> Result<FerryInvitation> {
        let proposal = roster
            .seats()
            .iter()
            .find_map(|seat| {
                self.ferry_proposal(collector, seat.strand(), partition, seat.output())
            })
            .ok_or(crate::Error("missing worked ferry proposal"))?;
        require(
            proposal.roster().directory() == roster.directory(),
            "wrong worked ferry proposal",
        )?;
        self.gather_receipts(collector, proposal.clone())
    }

    fn gather_receipts(&self, collector: Peer, proposal: FerryProposal) -> Result<FerryInvitation> {
        let source = self.node(collector)?;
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

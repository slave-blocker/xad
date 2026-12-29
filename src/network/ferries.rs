//! Per-recipient readiness inboxes in the isolated transport. These notices
//! never enter transaction relay, mining, peer reputation or consensus.
mod invitation;
use super::{Network, Peer};
use crate::codec::{Decode, Encode};
use crate::node::FerryProposal;
use crate::protocol::{OutputId, Strand};
use crate::wallet::{FerryReadiness, READINESS_TTL_MS};
use crate::{Hash, Result, require};
pub use invitation::FerryInvitation;
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_NOTICES: usize = 32 * crate::transaction::BATCH_SIZE * crate::ledger::FERRY_CHOICES;
type Seat = (Strand, Hash, OutputId);
// Each verified subscription gets the collector's signed PoW reply.
// Share one reply across a roster and release it with its last notice.
type Inbox = BTreeMap<Seat, (Peer, FerryReadiness, Arc<FerryProposal>)>;

#[derive(Default)]
pub(super) struct Inboxes(BTreeMap<Peer, Inbox>);

fn current(signal: &FerryReadiness, tip: Hash, now: u64) -> bool {
    signal.tip() == tip
        && now
            .checked_sub(signal.issued_ms())
            .is_some_and(|age| age < READINESS_TTL_MS)
}

impl Network {
    /// Deliver the same authenticated candidate to each connected collector.
    /// Deliver pinned requests only to the selected collector. Return actual
    /// recipients, excluding lagging, halted or disconnected nodes.
    pub fn signal_ferry(
        &mut self,
        local: Peer,
        pin: Option<Peer>,
        notice: &FerryReadiness,
    ) -> Result<Vec<Peer>> {
        self.signal_ferry_where(local, notice, |peer| pin.is_none_or(|p| p == peer))
    }

    /// Keep a notice only at the collectors the wallet is currently
    /// willing to sign for. This also handles a falling signature limit.
    pub fn signal_ferry_where(
        &mut self,
        local: Peer,
        notice: &FerryReadiness,
        willing: impl Fn(Peer) -> bool,
    ) -> Result<Vec<Peer>> {
        let strand = notice.strand();
        let owner = self.node(local)?;
        owner.ensure_running()?;
        let source = owner.ledger(strand);
        require(
            current(notice, source.tip(), self.clock),
            "stale ferry readiness",
        )?;
        let key = (strand, notice.partition(), notice.output());
        let targets = std::iter::once(local)
            .chain(self.peers(local))
            .collect::<Vec<_>>();
        let mut reached = Vec::new();
        let wire = notice.bytes();
        for peer in targets {
            if !willing(peer) {
                if let Some(inbox) = self.readiness.0.get_mut(&peer)
                    && inbox.get(&key).is_some_and(|(from, old, _)| {
                        *from == local && old.issued_ms() <= notice.issued_ms()
                    })
                {
                    inbox.remove(&key);
                }
                continue;
            }
            let node = self.node(peer)?;
            let view = node.ledger(strand);
            if node.halt_proof().is_some() || view.tip() != notice.tip() {
                continue;
            }
            if let Some(inbox) = self.readiness.0.get(&peer) {
                if let Some((from, previous, _)) = inbox.get(&key) {
                    if *from == local && previous.bytes() == wire {
                        reached.push(peer);
                        continue;
                    }
                    if current(previous, view.tip(), self.clock)
                        && previous.issued_ms() >= notice.issued_ms()
                    {
                        continue;
                    }
                } else if inbox.len() >= MAX_NOTICES {
                    continue;
                }
            }
            let signal = FerryReadiness::from_bytes(&wire)?;
            signal.verify(view, self.clock)?;
            let roster = view
                .ferry_candidate(signal.output(), signal.partition())?
                .ok_or(crate::Error("missing requested ferry"))?;
            let cached = self.readiness.0.get(&peer).and_then(|inbox| {
                roster.seats().iter().find_map(|seat| {
                    let (_, old, proposal) =
                        inbox.get(&(strand, signal.partition(), seat.output()))?;
                    (old.directory() == signal.directory() && current(old, view.tip(), self.clock))
                        .then(|| Arc::clone(proposal))
                })
            });
            let proposal = match cached {
                Some(offer) => offer,
                None => Arc::new(node.propose_ferry(signal.partition(), &roster)?),
            };
            // Deliver the public roster back to the requesting node now.
            // Only neighbor receipts wait for a nearly full collector.
            let delivered = FerryProposal::from_bytes(&proposal.bytes())?;
            node.verify_ferry_proposal(&delivered)?;
            delivered.check_view(self.node(local)?.ledger(strand))?;
            self.readiness
                .0
                .entry(peer)
                .or_default()
                .insert(key, (local, signal, proposal));
            reached.push(peer);
        }
        Ok(reached)
    }

    /// The transport can retract its own in-memory delivery. A copy already
    /// observed elsewhere remains verifiable until its tip or time expires.
    pub fn withdraw_ferry(&mut self, local: Peer, strand: Strand, partition: Hash, id: OutputId) {
        let key = (strand, partition, id);
        for inbox in self.readiness.0.values_mut() {
            if inbox.get(&key).is_some_and(|(from, _, _)| *from == local) {
                inbox.remove(&key);
            }
        }
    }

    /// Only verified records for the recipient's current parent are visible.
    pub fn ferry_signal(
        &self,
        recipient: Peer,
        strand: Strand,
        partition: Hash,
        id: OutputId,
    ) -> Option<&FerryReadiness> {
        let (origin, signal, _) = self
            .readiness
            .0
            .get(&recipient)?
            .get(&(strand, partition, id))?;
        let sender = self.nodes.get(origin)?;
        let receiver = self.nodes.get(&recipient)?;
        let tip = receiver.ledger(strand).tip();
        if (*origin != recipient && !self.links.contains_key(&(*origin, recipient)))
            || sender.halt_proof().is_some()
            || receiver.halt_proof().is_some()
            || sender.ledger(strand).tip() != tip
            || !current(signal, tip, self.clock)
        {
            return None;
        }
        Some(signal)
    }

    /// Only direct subscribers with a current notice keep an offer alive.
    pub fn ferry_proposal(
        &self,
        collector: Peer,
        strand: Strand,
        partition: Hash,
        id: OutputId,
    ) -> Option<&FerryProposal> {
        self.ferry_signal(collector, strand, partition, id)?;
        let (_, _, proof) = self
            .readiness
            .0
            .get(&collector)?
            .get(&(strand, partition, id))?;
        Some(proof)
    }

    pub fn prune_ferry_signals(&mut self) {
        let now = self.clock;
        let nodes = &self.nodes;
        let links = &self.links;
        self.readiness.0.retain(|&to, inbox| {
            let Some(receiver) = nodes.get(&to) else {
                return false;
            };
            if receiver.halt_proof().is_some() {
                return false;
            }
            inbox.retain(|&(strand, _, _), (from, note, _)| {
                let tip = receiver.ledger(strand).tip();
                (*from == to || links.contains_key(&(*from, to)))
                    && current(note, tip, now)
                    && nodes
                        .get(from)
                        .is_some_and(|n| n.halt_proof().is_none() && n.ledger(strand).tip() == tip)
            });
            !inbox.is_empty()
        });
    }
}

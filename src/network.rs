//! An isolated development network. Peers have separate state and exchange
//! canonical wire bytes. There are no public network endpoints or background
//! workers. The caller drives the monotonic relay clock and synchronization.
mod ferries;
pub use ferries::FerryInvitation;
mod templates;
#[cfg(feature = "zerosync")]
mod zerosync;
use crate::block::{Block, SignedMaster, Slave};
use crate::codec::{Decode, Encode};
use crate::ledger::SegmentReport;
use crate::node::templates::INTERVAL_MS;
use crate::node::{FundingMode, Node, choice};
use crate::output::Address;
use crate::protocol::Strand;
use crate::relay::{Direction, Dispatch, Inventory, Packet, Peer, Reputation};
use crate::ticket::{RandomX, Solution, VerifyWork};
use crate::transaction::{FundingProof, Transaction};
use crate::{Error, Result, require};
use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
pub struct Network {
    nodes: BTreeMap<Peer, Node>,
    links: BTreeMap<(Peer, Peer), u64>,
    clock: u64,
    readiness: ferries::Inboxes,
    #[cfg(feature = "zerosync")]
    deliveries: BTreeMap<(Peer, Peer), zerosync::Deliveries>,
}

impl Network {
    /// Simulated monotonic time for local reservation deadlines.
    pub fn elapsed_ms(&self) -> u64 {
        self.clock
    }

    pub fn add(&mut self, peer: Peer, node: Node) -> Result<()> {
        require(!self.nodes.contains_key(&peer), "node already exists")?;
        self.nodes.insert(peer, node);
        Ok(())
    }

    pub fn node(&self, peer: Peer) -> Result<&Node> {
        self.nodes.get(&peer).ok_or(Error("unknown node"))
    }

    pub fn node_mut(&mut self, peer: Peer) -> Result<&mut Node> {
        self.nodes.get_mut(&peer).ok_or(Error("unknown node"))
    }

    pub fn peers(&self, peer: Peer) -> impl Iterator<Item = Peer> + '_ {
        self.links
            .range((peer, 0)..=(peer, Peer::MAX))
            .map(|(&(_, to), _)| to)
    }

    pub fn connect(&mut self, from: Peer, to: Peer) -> Result<()> {
        self.connect_with_rtt(from, to, 0)
    }

    /// Simulated direct-link round trip for template peer diversity.
    pub fn connect_with_rtt(&mut self, from: Peer, to: Peer, rtt_ms: u64) -> Result<()> {
        require(from != to, "cannot connect to self")?;
        self.node(to)?;
        self.node_mut(from)?.connect(to, Direction::Outgoing)?;
        if let Err(error) = self.node_mut(to)?.connect(from, Direction::Incoming) {
            self.node_mut(from)?.disconnect(to);
            return Err(error);
        }
        self.links.insert((from, to), rtt_ms);
        self.links.insert((to, from), rtt_ms);
        for peer in [from, to] {
            if let Some(proof) = self.node(peer)?.halt_proof().copied() {
                self.report(peer, proof)?;
            }
        }
        Ok(())
    }

    pub fn disconnect(&mut self, a: Peer, b: Peer) -> Result<()> {
        require(self.links.remove(&(a, b)).is_some(), "unknown link")?;
        self.links.remove(&(b, a));
        #[cfg(feature = "zerosync")]
        {
            self.deliveries.remove(&(a, b));
            self.deliveries.remove(&(b, a));
        }
        self.node_mut(a)?.disconnect(b);
        self.node_mut(b)?.disconnect(a);
        self.prune_ferry_signals();
        Ok(())
    }

    pub fn sample(&mut self, local: Peer, remote: Peer, strand: Strand) -> Result<Reputation> {
        require(
            self.links.contains_key(&(local, remote)),
            "unconnected peer",
        )?;
        let wire = self.node(remote)?.inventory(strand).bytes();
        let local = self.node_mut(local)?;
        local.observe(remote, &Inventory::from_bytes(&wire)?)?;
        local.reputation(remote).ok_or(Error("missing observation"))
    }

    /// Full replay of accepted monetary state. No peer supplies the inputs.
    pub fn audit_supply(&mut self, local: Peer, strand: Strand) -> Result<crate::ledger::Supply> {
        let chain = self.node(local)?.ledger(strand);
        match chain.audit_supply() {
            Ok(supply) => Ok(supply),
            Err(error) => {
                self.report(local, crate::SafetyProof::accounting(chain))?;
                Err(error)
            }
        }
    }

    /// Flood evidence over simulated links. Each receiver validates it
    /// against its own history, including when a peer selected another fork.
    pub fn report(&mut self, origin: Peer, proof: crate::SafetyProof) -> Result<usize> {
        let wire = proof.bytes();
        let mut pending = VecDeque::from([origin]);
        let mut seen = std::collections::BTreeSet::new();
        let mut stopped = 0;
        while let Some(peer) = pending.pop_front() {
            if !seen.insert(peer) {
                continue;
            }
            let node = self.node_mut(peer)?;
            let running = node.halt_proof().is_none();
            if let Err(error) = node.report(crate::SafetyProof::from_bytes(&wire)?) {
                if peer == origin {
                    return Err(error);
                }
                continue;
            }
            stopped += usize::from(running);
            pending.extend(self.peers(peer));
        }
        Ok(stopped)
    }

    /// Current capability advertised by the other end of a simulated link.
    pub fn funding_mode(&self, local: Peer, remote: Peer) -> Result<FundingMode> {
        require(
            self.links.contains_key(&(local, remote)),
            "unconnected peer",
        )?;
        FundingMode::from_bytes(&self.node(remote)?.funding_mode().bytes())
    }

    pub fn submit_funded(
        &mut self,
        origin: Peer,
        tx: Transaction,
        extra: FundingProof,
    ) -> Result<()> {
        let now = self.clock;
        if let Some(message) = self.node_mut(origin)?.submit_funded(tx, extra, now)? {
            self.deliver(VecDeque::from([(origin, message)]));
        }
        Ok(())
    }

    pub fn fetch_funding(
        &mut self,
        local: Peer,
        remote: Peer,
        strand: Strand,
        height: u64,
        id: crate::Hash,
    ) -> Result<()> {
        require(
            self.funding_mode(local, remote)? != FundingMode::Off,
            "peer funding disabled",
        )?;
        let proof = self
            .node(remote)?
            .confirmed_funding(strand, &id)
            .ok_or(Error("missing funding proof"))?;
        let proof = FundingProof::from_bytes(proof.as_bytes())?;
        self.node_mut(local)?
            .import_funding(strand, height, id, proof)
    }

    // Only accompany a payment already being dispatched along this link.
    // No additional inventory or request reveals private stem transactions.
    fn transfer_attachment(&mut self, origin: Peer, to: Peer, strand: Strand, id: crate::Hash) {
        if !matches!(
            self.funding_mode(origin, to),
            Ok(FundingMode::Relay | FundingMode::Miner)
        ) {
            return;
        }
        let Some(extra) = self.nodes[&origin].attachment(strand, &id) else {
            return;
        };
        if let Ok(proof) = FundingProof::from_bytes(extra.as_bytes()) {
            let _ = self
                .nodes
                .get_mut(&to)
                .unwrap()
                .attach_pending(strand, id, proof);
        }
    }

    pub fn submit(&mut self, origin: Peer, tx: Transaction) -> Result<()> {
        let now = self.clock;
        if let Some(message) = self.node_mut(origin)?.submit(tx, now)? {
            self.deliver(VecDeque::from([(origin, message)]));
        }
        Ok(())
    }

    /// Use the selected node’s local copy of each public transaction.
    pub fn assemble(
        &self,
        local: Peer,
        solution: Solution,
        timestamp: u64,
        miner: impl Into<Address>,
    ) -> Result<Block> {
        self.node(local)?.assemble(solution, timestamp, miner)
    }

    pub fn tick(&mut self, elapsed_ms: u64) -> Result<()> {
        let target = self
            .clock
            .checked_add(elapsed_ms)
            .ok_or(Error("relay clock overflow"))?;
        // Drive ordinary time advances at each window boundary. Bound the
        // work of a single huge clock jump instead of replaying idle years.
        let end = target / INTERVAL_MS;
        let start = (self.clock / INTERVAL_MS + 1).max(end.saturating_sub(255));
        for round in start..=end {
            self.advance_relay(round * INTERVAL_MS);
            self.exchange_templates(round)?;
        }
        if self.clock != target || elapsed_ms == 0 {
            self.advance_relay(target);
        }
        self.prune_ferry_signals();
        let notices: Vec<_> = self
            .nodes
            .iter_mut()
            .filter_map(|(&peer, node)| Some((peer, node.take_halt_notice()?)))
            .collect();
        for (origin, proof) in notices {
            self.report(origin, proof)?;
        }
        Ok(())
    }

    fn advance_relay(&mut self, target: u64) {
        self.clock = target;
        let mut queue = VecDeque::new();
        for (&origin, node) in &mut self.nodes {
            queue.extend(node.tick(self.clock).into_iter().map(|d| (origin, d)));
        }
        self.deliver(queue);
    }

    fn deliver(&mut self, mut queue: VecDeque<(Peer, Dispatch)>) {
        while let Some((origin, message)) = queue.pop_front() {
            let to = message.to;
            if !self.links.contains_key(&(origin, to)) {
                continue;
            }
            let Ok(packet) = Packet::from_bytes(&message.packet.bytes()) else {
                continue;
            };
            let now = self.clock;
            // Nodes can disagree about an input after a fork. A remote
            // rejection never changes the sender's local consensus state.
            let strand = packet.transaction.strand();
            let id = packet.transaction.id();
            if let Ok(out) = self
                .nodes
                .get_mut(&to)
                .unwrap()
                .receive(origin, packet, now)
            {
                self.transfer_attachment(origin, to, strand, id);
                if let Some(out) = out {
                    queue.push_back((to, out));
                }
            }
        }
    }

    pub fn synchronize(
        &mut self,
        local: Peer,
        remote: Peer,
        strand: Strand,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<bool> {
        self.sync_with(local, remote, strand, engine, now_sec)
    }

    /// Compare all eight strands, including compatible independent growth.
    pub fn synchronize_all(
        &mut self,
        local: Peer,
        remote: Peer,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<bool> {
        self.sync_all_with(local, remote, engine, now_sec)
    }

    /// Fetch one authenticated slave without retaining it outside the window.
    pub fn fetch_slave(
        &self,
        local: Peer,
        strand: Strand,
        height: u64,
        index: usize,
    ) -> Result<Slave> {
        let master = self
            .node(local)?
            .ledger(strand)
            .master(height)
            .ok_or(Error("master outside retained history"))?;
        self.request_slave(local, master, index)
    }

    fn request_slave(&self, local: Peer, master: &SignedMaster, index: usize) -> Result<Slave> {
        let expected = master
            .slave_hash(index)
            .ok_or(Error("unknown slave index"))?;
        for peer in std::iter::once(local).chain(self.peers(local)) {
            let chain = self.node(peer)?.ledger(master.strand());
            let Some(signed) = chain.master(master.height()) else {
                continue;
            };
            if signed.slave_hash(index) != Some(expected) {
                continue;
            }
            if let Some(body) = chain.slave(master.height(), index)
                && let Ok(verified) = master.decode_slave(index, &body.bytes())
            {
                return Ok(verified);
            }
        }
        Err(Error("no connected peer has the required slave"))
    }

    fn complete(&self, local: Peer, master: &SignedMaster) -> Result<Block> {
        let signed = SignedMaster::from_bytes(&master.bytes())?;
        let slaves = (0..signed.slave_count())
            .map(|index| self.request_slave(local, &signed, index))
            .collect::<Result<_>>()?;
        Block::join(signed, slaves)
    }

    /// Restore missing bodies inside their respective windows. A payment
    /// refill can leave a pruned proof alone and vice versa.
    pub fn refill(&mut self, local: Peer, strand: Strand, height: u64) -> Result<()> {
        let chain = self.node(local)?.ledger(strand);
        let refill =
            chain.prepare_refill(height, |master, i| self.request_slave(local, master, i))?;
        self.node_mut(local)?.refill(refill)
    }

    pub fn audit(
        &self,
        local: Peer,
        strand: Strand,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<SegmentReport> {
        self.audit_with(local, strand, engine, now_sec)
    }

    pub(crate) fn audit_with(
        &self,
        local: Peer,
        strand: Strand,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<SegmentReport> {
        let node = self.node(local)?;
        for master in node.ledger(strand).masters() {
            #[cfg(feature = "paid-checkpoints")]
            if master.checkpoint_id() != [0; 32] {
                let statement = node
                    .ledger(strand)
                    .checkpoint_at(master.height())
                    .ok_or(Error("missing checkpoint statement"))?;
                node.history.check_paid_master(master, statement, true)?;
            }
            if master.spend_ages() != crate::protocol::SpendAges::default() {
                node.history.check_ticket_confirmations(master)?;
            }
        }
        node.ledger(strand)
            .audit_stream(|m| self.complete(local, m), engine, now)
    }

    pub(crate) fn sync_with(
        &mut self,
        local: Peer,
        remote: Peer,
        strand: Strand,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<bool> {
        self.sync_peer(local, remote, Some(strand), engine, now)
    }

    pub(crate) fn sync_all_with(
        &mut self,
        local: Peer,
        remote: Peer,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<bool> {
        self.sync_peer(local, remote, None, engine, now)
    }

    fn sync_peer(
        &mut self,
        local: Peer,
        remote: Peer,
        strand: Option<Strand>,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<bool> {
        require(
            self.links.contains_key(&(local, remote)),
            "unconnected peer",
        )?;
        #[cfg(feature = "paid-checkpoints")]
        let previous = self.node(local)?.zerosync().map(|p| *p.chainwork());
        let changed = match strand {
            Some(s) if self.node(local)?.ledger(s).tip() == self.node(remote)?.ledger(s).tip() => {
                false
            }
            _ => self.sync_blocks(local, remote, engine, now)?,
        };
        #[cfg(feature = "paid-checkpoints")]
        if changed {
            if let Some(work) = self.node(local)?.zerosync().map(|p| *p.chainwork())
                && previous.is_none_or(|old| work > old)
            {
                self.record_delivery(local, remote, work);
            }
        }
        // A receipt can arrive after the last block. Its absence or
        // rejection never changes native admission or the sync result.
        #[cfg(feature = "zerosync")]
        if self.fetch_zerosync(local, remote) == Ok(true) {
            let _ = self.relay_zerosync(local);
        }
        Ok(changed)
    }

    fn sync_blocks(
        &mut self,
        local: Peer,
        remote: Peer,
        engine: &mut impl VerifyWork,
        now: u64,
    ) -> Result<bool> {
        let ours = self.node(local)?;
        ours.ensure_running()?;
        let theirs = self.node(remote)?;
        let Some(fork) = choice::best(&ours.history, &theirs.history)? else {
            return Ok(false);
        };
        let mut omissions = Vec::new();
        let next = ours.history.replace(
            &fork,
            Some(&theirs.history),
            |strand, height| {
                let master = theirs
                    .ledger(strand)
                    .master(height)
                    .ok_or(Error("missing branch history"))?;
                let block = self.complete(local, master)?;
                omissions.extend(ours.omission(&block));
                Ok(block)
            },
            #[cfg(feature = "paid-checkpoints")]
            |master, index| self.request_slave(local, master, index),
            engine,
            now,
        )?;
        for strand in Strand::all() {
            let i = strand.index();
            if fork.heights[i] != fork.ancestors[i] {
                require(
                    theirs.ledger(strand).block_id(fork.heights[i])
                        == Some(next.ledger(strand).tip()),
                    "sync tip mismatch",
                )?;
            }
        }
        self.node_mut(local)?.review(omissions)?;
        self.node_mut(local)?.install(fork, next)?;
        if let Some(proof) = self.node(remote)?.halt_proof().copied() {
            self.report(remote, proof)?;
        }
        Ok(true)
    }
}

#[test]
fn relay_clock_rejects_overflow_without_advancing() -> Result<()> {
    let mut network = Network {
        clock: u64::MAX - 1,
        ..Network::default()
    };
    assert_eq!(network.tick(2), Err(Error("relay clock overflow")));
    assert_eq!(network.clock, u64::MAX - 1);
    network.tick(1)?;
    assert_eq!(network.clock, u64::MAX);
    Ok(())
}

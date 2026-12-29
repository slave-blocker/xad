//! In the isolated network, the console delivers a miner's proposal to
//! each local wallet. Payment instructions stay with the owner until signing.
mod boarding;
mod discovery;
use super::*;
use rand::seq::SliceRandom;
use rand_core::OsRng;
use std::collections::BTreeSet;
use xad::network::FerryInvitation;
use xad::node::FerryReputation;
use xad::protocol::OutputId;
use xad::transaction::{FerryRoster, FerrySeat};
use xad::wallet::{FerryCandidate, FerryReadiness, RenewalPlan};
use xad::{Hash, RING_SIZE};

type BatchKey = (Peer, Strand, Hash);
type SeatKey = (Strand, OutputId);
// One wallet, its observing node, the coordinator, and this strand only.
type ScoreKey = (String, Peer, Peer, Strand);
type Watchers = (Hash, BTreeSet<(String, Peer)>);
const MAX_BATCHES: usize = 32;

#[derive(Default)]
pub(super) struct Ferries {
    waiting: BTreeMap<SeatKey, Client>,
    active: BTreeSet<BatchKey>,
    signed: BTreeMap<SeatKey, (Peer, Hash)>,
    boarded: BTreeMap<SeatKey, (String, BatchKey)>,
    submitted: BTreeMap<BatchKey, (u64, Hash)>,
    scores: BTreeMap<ScoreKey, FerryReputation>,
    watching: BTreeMap<BatchKey, Watchers>,
}

struct Client {
    name: String,
    local: Peer,
    pinned: Option<Peer>,
    plan: RenewalPlan,
    required: Vec<OutputId>,
    last_tip: Hash,
    notices: BTreeMap<Hash, FerryReadiness>,
    // These are already delivered to the named coordinator. A closed
    // wallet need not reopen to complete that exact candidate.
    sent: BTreeMap<Hash, (Peer, RenewalSubmission)>,
}

fn linked(network: &Network, local: Peer, coordinator: Peer) -> bool {
    local == coordinator || network.peers(local).any(|p| p == coordinator)
}

fn running(network: &Network, peer: Peer, strand: Strand) -> Result<&Ledger> {
    let node = network.node(peer)?;
    if node.halt_proof().is_some() {
        return Err(Error("ferry stopped by verified safety proof"));
    }
    Ok(node.ledger(strand))
}

pub(super) fn source(chain: &Ledger, height: &str, index: &str) -> Result<OutputId> {
    Ok(OutputId {
        height: retained(chain, height)?,
        index: amount(index)?
            .try_into()
            .map_err(|_| Error("invalid output index"))?,
    })
}

fn sources(chain: &Ledger, args: &[&str]) -> Result<Vec<OutputId>> {
    if args.is_empty() || args.len() % 2 != 0 || args.len() > 2 * BATCH_SIZE {
        return Err(Error("expected 1 to 64 height and index pairs"));
    }
    let mut ids = BTreeSet::new();
    for pair in args.chunks_exact(2) {
        if !ids.insert(source(chain, pair[0], pair[1])?) {
            return Err(Error("duplicate ferry seat"));
        }
    }
    Ok(ids.into_iter().collect())
}

fn registration_terms<'a>(
    owner: &'a str,
    args: &'a [&'a str],
) -> Result<(&'a [&'a str], &'a str, u64)> {
    let (args, bid) = match args {
        [rest @ .., "fee", fee] => (rest, Some(payment_fee(&[fee])?)),
        _ => (args, None),
    };
    let (pairs, payer) = match args {
        [rest @ .., "payer", payer] => (rest, *payer),
        _ => (args, owner),
    };
    let minimum = (pairs.len() / 2) as u64 * PAYMENT_FEE;
    let fee = bid.unwrap_or(minimum);
    if fee < minimum {
        return Err(Error("pay at least one atom per ferry seat"));
    }
    Ok((pairs, payer, fee))
}

// Strip the optional registration terms before parsing the normal
// recipient and signed renewal fee. The two fee bids are independent.
fn renewal_options<'a>(
    owner: &'a str,
    args: &'a [&'a str],
) -> Result<(&'a [&'a str], &'a str, u64)> {
    let (args, fee) = match args {
        [rest @ .., "registration-fee", fee] => (rest, payment_fee(&[fee])?),
        _ => (args, PAYMENT_FEE),
    };
    let (terms, payer) = match args {
        [rest @ .., "payer", name] => (rest, *name),
        _ => (args, owner),
    };
    Ok((terms, payer, fee))
}

fn companion_terms<'a>(args: &'a [&'a str]) -> Result<(&'a [&'a str], &'a [&'a str])> {
    let Some(i) = args.iter().position(|&s| s == "with") else {
        return Ok((args, &[]));
    };
    if args.len() == i + 1 {
        return Err(Error("expected companion height and index after with"));
    }
    Ok((&args[..i], &args[i + 1..]))
}

fn companions(chain: &Ledger, own: OutputId, pairs: &[&str]) -> Result<Vec<OutputId>> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let ids = sources(chain, pairs)?;
    if ids.len() >= BATCH_SIZE {
        return Err(Error("a ferry carries at most 63 companions"));
    }
    let group = FerrySeat::for_output(chain, own)?.group();
    for &id in &ids {
        if id == own
            || !chain.ferry_registered(id)
            || FerrySeat::for_output(chain, id)?.group() != group
        {
            return Err(Error("expected other confirmed compatible seats"));
        }
    }
    Ok(ids)
}

fn candidate(chain: &Ledger, id: OutputId, partition: Hash) -> Result<FerryRoster> {
    chain
        .ferry_candidate(id, partition)?
        .ok_or(Error("waiting for a matched ferry"))
}

fn current_round(chain: &Ledger) -> Result<&xad::ledger::FerryRound> {
    chain
        .ferry_round()?
        .ok_or(Error("waiting for a ferry seed"))
}

impl Console {
    pub(super) fn check_unreserved(&self, strand: Strand, id: OutputId) -> Result<()> {
        let seat = (strand, id);
        if self.ferries.waiting.contains_key(&seat) || self.ferries.signed.contains_key(&seat) {
            return Err(Error("output already queued or signed for renewal"));
        }
        Ok(())
    }

    pub(super) fn record_signed(
        &mut self,
        local: Peer,
        strand: Strand,
        id: OutputId,
        anchor: Hash,
    ) {
        self.ferries.signed.insert((strand, id), (local, anchor));
    }

    // Only withdraw local readiness once the node has accepted the public
    // transaction. A rejected bid leaves the user's ferry plan intact.
    pub(super) fn stop_ferry_after_public(&mut self, name: &str, strand: Strand, id: OutputId) {
        let seat = (strand, id);
        if self.ferries.waiting.get(&seat).is_some_and(|client| {
            client.name == name
                && self
                    .network
                    .node(self.selected)
                    .is_ok_and(|node| client.plan.seat().check(node.ledger(strand)).is_ok())
        }) && let Some(client) = self.ferries.waiting.remove(&seat)
        {
            client.withdraw(&mut self.network, strand, id);
            println!("Stopped automatic boarding. Any registration payment can still confirm.");
        }
        if self.ferries.signed.contains_key(&seat) {
            println!("Existing ferry signatures remain valid. Only one spend can confirm.");
        }
    }

    pub(super) fn start_renewal(&mut self, args: &[&str]) -> Result<()> {
        let [name, s, height, index, args @ ..] = args else {
            return Err(Error(
                "expected renew NAME STRAND HEIGHT INDEX [TO] [fee FEE] [payer NAME] [registration-fee FEE] [with H I ...]",
            ));
        };
        let chain = running(&self.network, self.selected, strand(s)?)?;
        let id = source(chain, height, index)?;
        self.queue_renewal(name, chain.strand(), id, args, None)
    }

    fn queue_renewal(
        &mut self,
        name: &str,
        strand: Strand,
        id: OutputId,
        args: &[&str],
        pinned: Option<Peer>,
    ) -> Result<()> {
        let local = self.selected;
        self.check_unreserved(strand, id)?;
        if self.ferries.waiting.len() >= MAX_BATCHES * BATCH_SIZE {
            return Err(Error("ferry queue full"));
        }
        let chain = running(&self.network, local, strand)?;
        let wallet = self.wallet(name)?;
        let (args, pairs) = companion_terms(args)?;
        let required = companions(chain, id, pairs)?;
        let (terms, payer, registration_fee) = if pinned.is_none() {
            renewal_options(name, args)?
        } else {
            (args, name, PAYMENT_FEE)
        };
        if let Some(peer) = pinned {
            if !linked(&self.network, local, peer) {
                return Err(Error("connect to the ferry coordinator first"));
            }
            if !chain.ferry_registered(id)
                || !running(&self.network, peer, strand)?.ferry_registered(id)
            {
                return Err(Error("both nodes need the confirmed seat"));
            }
        }
        let (to, fee) = self.renewal_terms(wallet, terms)?;
        let plan = wallet.renew(chain, id, to, fee, self.wallet(payer)?, registration_fee)?;
        let last_tip = chain.tip();
        if let Some(tx) = plan.registration() {
            self.network.submit(local, tx.clone())?;
            println!(
                "Registration submitted with a {}-atom fee. One atom burns on confirmation.",
                tx.fee()
            );
        } else {
            println!("Using the existing paid registration.");
        }
        self.ferries.waiting.insert(
            (strand, id),
            Client {
                name: name.into(),
                local,
                pinned,
                plan,
                required,
                last_tip,
                notices: BTreeMap::new(),
                sent: BTreeMap::new(),
            },
        );
        println!(
            "Automatic renewal queued. The {fee}-atom renewal fee applies only when the ferry confirms. Keep this wallet open until boarding completes. Overlapping signatures can reveal additional information."
        );
        Ok(())
    }

    pub(super) fn ferry(&mut self, args: &[&str]) -> Result<()> {
        match args {
            ["register", name, s, args @ ..] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let (pairs, payer, fee) = registration_terms(name, args)?;
                let ids = sources(chain, pairs)?;
                let count = ids.len();
                let owner = self.wallet(name)?;
                let payer = self.wallet(payer)?;
                let reservations = ids
                    .into_iter()
                    .map(|id| owner.ferry_reservation(chain, id))
                    .collect::<Result<Vec<_>>>()?;
                let tx = payer.register_ferry(chain, reservations, fee)?;
                self.network.submit(self.selected, tx)?;
                println!(
                    "Submitted a {count}-seat registration with a {fee}-atom fee. Confirmation burns {count} atoms."
                );
                Ok(())
            }
            ["cover", s] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let Some(round) = chain.ferry_round()? else {
                    println!("Waiting for a snapshot and seed on this strand.");
                    return Ok(());
                };
                println!(
                    "Snapshot {}   seed {}   tip {}   covered seats {}   minimum ferries {}   disjoint capacity {}",
                    block_number(round.snapshot_height()),
                    block_number(round.seed_height()),
                    chain.number(),
                    round.covered_seats(),
                    round.minimum_ferries(),
                    round.group_count()
                );
                let available = round
                    .cover()
                    .filter(|ids| ids.iter().all(|&id| chain.ferry_registered(id)))
                    .count();
                println!(
                    "{available} primary cover rosters still unredeemed. Overlapping alternatives cannot settle together."
                );
                Ok(())
            }
            ["cover", s, height] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let height = retained(chain, height)?;
                let proofs = chain.ferry_certificates_at(height)?;
                println!(
                    "{} certified ferries settled in master {}.",
                    proofs.len(),
                    block_number(height)
                );
                for proof in proofs {
                    println!(
                        "Snapshot {}   seed {}   partition {}   covered seats {}   minimum ferries {}",
                        block_number(proof.seed_height - 1),
                        block_number(proof.seed_height),
                        proof.partition + 1,
                        proof.covered,
                        proof.ferries
                    );
                }
                Ok(())
            }
            ["seats", s] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                if let Some(round) = chain.ferry_round()? {
                    println!(
                        "Snapshot {}   seed {}   groups {}   last registration height {}",
                        block_number(round.snapshot_height()),
                        block_number(round.seed_height()),
                        round.group_count(),
                        block_number(chain.last_ferry_snapshot())
                    );
                }
                let mut seats = chain.ferry_registrations().collect::<Vec<_>>();
                seats.sort_unstable_by_key(|&(id, height)| (height, id));
                for (id, registered) in seats {
                    let seat = FerrySeat::for_output(chain, id)?;
                    println!(
                        "{} {}   registered at {}   month {}   group {}",
                        block_number(id.height),
                        id.index,
                        block_number(registered),
                        1 + id.month() as usize % RING_SIZE,
                        mining::hex(&seat.group())
                    );
                }
                Ok(())
            }
            ["ready", name, s, height, index] => {
                let strand = strand(s)?;
                let chain = running(&self.network, self.selected, strand)?;
                let id = source(chain, height, index)?;
                self.show_readiness(name, chain, id)
            }
            ["choices", s, height, index, pairs @ ..] => {
                let strand = strand(s)?;
                let chain = running(&self.network, self.selected, strand)?;
                let id = source(chain, height, index)?;
                let required = companions(chain, id, pairs)?;
                self.show_choices(chain, id, &required)
            }
            ["prefer", name, s, height, index, pairs @ ..] => {
                let strand = strand(s)?;
                let chain = running(&self.network, self.selected, strand)?;
                let id = source(chain, height, index)?;
                self.wallet(name)?.check_ferry(chain, id, RENEWAL_FEE)?;
                let required = companions(chain, id, pairs)?;
                let client = self
                    .ferries
                    .waiting
                    .get_mut(&(strand, id))
                    .filter(|c| c.local == self.selected && c.name == *name)
                    .ok_or(Error("queue this seat first"))?;
                client.required = required;
                println!(
                    "Updated required companions for future signatures. Previous signatures remain valid."
                );
                Ok(())
            }
            ["pool", s] => {
                let strand = strand(s)?;
                let node = self.network.node(self.selected)?;
                for peer in std::iter::once(self.selected).chain(self.network.peers(self.selected))
                {
                    let remote = self.network.node(peer)?;
                    println!(
                        "Node {peer}   public ferries {}   shared with node {}   {}",
                        remote.public_ferries(strand).count(),
                        self.selected,
                        FerryReputation::shared_public(node, remote, strand).len()
                    );
                }
                Ok(())
            }
            ["propose", s, height, index, choice @ ..] => {
                let node = self.network.node(self.selected)?;
                let chain = node.ledger(strand(s)?);
                let id = source(chain, height, index)?;
                let choice = match choice {
                    [] => 1,
                    [n] => amount(n)?,
                    _ => return Err(Error("expected one ferry choice")),
                };
                let (partition, selected) = current_round(chain)?
                    .choices(id)
                    .nth(choice.checked_sub(1).ok_or(Error("choices start at one"))? as usize)
                    .ok_or(Error("no such ferry choice for this seat"))?;
                self.compatible_passengers(chain.strand(), selected)?;
                let roster = candidate(chain, id, partition)?;
                let invitation = self
                    .network
                    .invite_ferry(self.selected, partition, &roster)?;
                println!("{}", mining::hex(&invitation.bytes()));
                Ok(())
            }
            ["review", name, peer, s, height, index, hex] => {
                let peer = amount(peer)?;
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let id = source(chain, height, index)?;
                self.wallet(name)?.check_ferry(chain, id, RENEWAL_FEE)?;
                let invitation = FerryInvitation::from_bytes(&mining::decode(hex, 16_384)?)?;
                let receipts = self.observe_invitation(
                    name,
                    self.selected,
                    peer,
                    chain.strand(),
                    id,
                    &invitation,
                )?;
                println!(
                    "Verified matching proposal for {} with {receipts} neighbor receipts",
                    mining::hex(&invitation.proposal().roster().directory())
                );
                Ok(())
            }
            ["roster", s, pairs @ ..] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let ids = sources(chain, pairs)?;
                let (partition, selected) = current_round(chain)?
                    .choices(ids[0])
                    .find(|(_, group)| group.as_slice() == ids)
                    .ok_or(Error("expected the 64 assigned ferry seats"))?;
                self.compatible_passengers(chain.strand(), selected)?;
                let roster = candidate(chain, ids[0], partition)?;
                println!("{}", mining::hex(&roster.bytes()));
                Ok(())
            }
            ["join", name, peer, s, height, index, terms @ ..] => {
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let id = source(chain, height, index)?;
                self.queue_renewal(name, chain.strand(), id, terms, Some(amount(peer)?))
            }
            ["leave", name, s, height, index] => {
                let s = strand(s)?;
                let id = source(self.network.node(self.selected)?.ledger(s), height, index)?;
                if self
                    .ferries
                    .waiting
                    .get(&(s, id))
                    .is_some_and(|c| c.name == *name && c.local == self.selected)
                {
                    if let Some(client) = self.ferries.waiting.remove(&(s, id)) {
                        client.withdraw(&mut self.network, s, id);
                    }
                    println!(
                        "Stopped future signing. Existing signatures and registration payments cannot be revoked."
                    );
                    Ok(())
                } else {
                    Err(Error("no queued renewal for that output"))
                }
            }
            ["status"] => self.ferry_status(),
            ["score", name] => {
                self.wallet(name)?;
                for ((_, local, peer, strand), score) in
                    self.ferries.scores.iter().filter(|((w, ..), _)| w == name)
                {
                    let service = score.service(self.network.node(*local)?.ledger(*strand));
                    let live = self.shared_ferries(*local, *peer, *strand).len();
                    println!(
                        "Node {peer}   observed at {local}   strand {}   score {}   matched {}   timely {}   closed {}   invalid {}   conflicts {}   abandoned {}",
                        strand.index(),
                        score.value(),
                        score.matched(),
                        score.timely(),
                        score.closed_count(),
                        score.invalid(),
                        score.conflicts(),
                        score.abandoned_count()
                    );
                    println!(
                        "Shared public now {live}   published ferries {}   settled ferries {}   signature limit {}",
                        service.published_groups,
                        service.settled_groups,
                        score.signature_limit(&service, live)
                    );
                    println!(
                        "Publication {}/{} seats   settlement {}/{} seats   efficiency {}/{} requests",
                        service.published,
                        service.accepted,
                        service.settled,
                        service.published,
                        service.settled,
                        service.requests
                    );
                }
                Ok(())
            }
            _ => Err(Error(
                "expected ferry register, seats, cover, pool, ready, choices, prefer, propose, review, roster, join, leave, status or score",
            )),
        }
    }

    // A coordinator sees signals from reachable clients that allow it to
    // collect. Show only the count and the public roster to other clients.
    fn compatible_passengers(&self, strand: Strand, ids: &[OutputId; BATCH_SIZE]) -> Result<usize> {
        let mut compatible = 0;
        for &seat in ids {
            if let Some(c) = self.ferries.waiting.get(&(strand, seat))
                && c.pinned.is_none_or(|peer| peer == self.selected)
                && linked(&self.network, c.local, self.selected)
            {
                if !boarding::includes(ids, &c.required) {
                    return Err(Error("roster conflicts with a passenger's required seats"));
                }
                compatible += 1;
            }
        }
        Ok(compatible)
    }

    fn ferry_status(&self) -> Result<()> {
        for (&(s, id), client) in &self.ferries.waiting {
            let chain = self.network.node(client.local)?.ledger(s);
            let state = if !self.wallets.contains_key(&client.name) {
                "wallet closed"
            } else if !chain.ferry_registered(id) {
                "awaiting registration"
            } else if chain.ferry_round()?.is_some_and(|round| {
                round.choices(id).any(|(_, ids)| {
                    boarding::includes(ids, &client.required)
                        && ids.iter().all(|&seat| chain.ferry_registered(seat))
                })
            }) {
                "assigned, waiting for passengers or coordinator"
            } else if chain.height() > chain.last_ferry_snapshot() {
                "no matching group before expiry, check companion requirements"
            } else if !client.required.is_empty() {
                "waiting for compatible seats, clear with ferry prefer"
            } else {
                "waiting for next match"
            };
            let best = self.best_ready(client, chain, id)?;
            println!(
                "{}   node {}   strand {}   {} {}   {state}   best ready {best}/{BATCH_SIZE}   signatures sent {}   last registration height {}   expiry {}",
                client.name,
                client.local,
                s.index(),
                block_number(id.height),
                id.index,
                client.sent.len(),
                block_number(chain.last_ferry_snapshot()),
                block_number(chain.last_ferry_snapshot() + 3)
            );
        }
        for (peer, s, directory) in &self.ferries.active {
            println!(
                "Node {peer} strand {}   signed   {}",
                s.index(),
                mining::hex(directory)
            );
        }
        Ok(())
    }
}

impl Console {
    fn observe_invitation(
        &mut self,
        name: &str,
        local: Peer,
        peer: Peer,
        strand: Strand,
        id: OutputId,
        invitation: &FerryInvitation,
    ) -> Result<usize> {
        let proposal = invitation.proposal();
        if !linked(&self.network, local, peer) {
            return Err(Error("proposal requires a directly connected coordinator"));
        }
        let chain = running(&self.network, local, strand)?;
        let round = current_round(chain)?;
        let partition = proposal.round();
        let expected = candidate(chain, id, partition)?;
        if proposal.tip() != chain.tip() {
            return Err(Error("stale ferry proposal"));
        }
        // Keep evidence of signed mismatches. Only a matching proposal
        // with a valid receipt list can receive positive credit.
        let proposed = proposal.roster();
        let receipts = if proposed.seats() == expected.seats()
            && proposed.directory() == expected.directory()
        {
            self.network
                .verify_ferry_invitation(local, peer, invitation)?
        } else {
            0
        };
        let timely = chain.height() - round.seed_height() < xad::ledger::FERRY_ROUND_BLOCKS / 2;
        self.ferries
            .scores
            .entry((name.into(), local, peer, strand))
            .or_default()
            .observe(
                self.network.node(peer)?,
                proposal,
                partition,
                &expected,
                id,
                timely,
            )?;
        let watch = self
            .ferries
            .watching
            .entry((peer, strand, expected.directory()))
            .or_insert_with(|| (partition, BTreeSet::new()));
        if watch.0 != partition {
            *watch = (partition, BTreeSet::new());
        }
        watch.1.insert((name.into(), local));
        Ok(receipts)
    }

    /// Only a complete, verified collection that the coordinator explicitly
    /// discards before closing counts as abandonment. No penalty for mining
    /// luck, a missing passenger, local timeout, lost registration or fork.
    pub(super) fn ferry_outcome(&mut self, key: BatchKey, closed: bool) {
        let Some((round, names)) = self.ferries.watching.remove(&key) else {
            return;
        };
        for (name, local) in names {
            if let Some(score) = self.ferries.scores.get_mut(&(name, local, key.0, key.1)) {
                if closed {
                    score.closed(key.1, round, key.2);
                } else {
                    score.abandoned(key.1, round, key.2);
                }
            }
        }
    }

    pub(super) fn ferry_submitted(&mut self, key: BatchKey, height: u64, tx: Hash) {
        if self.ferries.active.contains(&key) {
            self.ferries.submitted.insert(key, (height, tx));
        }
        for ((_, _, peer, strand), score) in &mut self.ferries.scores {
            if (*peer, *strand) == (key.0, key.1) {
                score.submitted(*strand, key.2, height, tx);
            }
        }
    }

    fn shared_ferries(&self, local: Peer, peer: Peer, strand: Strand) -> BTreeSet<Hash> {
        if linked(&self.network, local, peer)
            && let (Ok(observer), Ok(coordinator)) =
                (self.network.node(local), self.network.node(peer))
        {
            return FerryReputation::shared_public(observer, coordinator, strand);
        }
        BTreeSet::new()
    }

    fn sample_ferries(&mut self) {
        let mut samples = BTreeMap::new();
        for (_, local, peer, strand) in self.ferries.scores.keys() {
            samples
                .entry((*local, *peer, *strand))
                .or_insert_with(|| self.shared_ferries(*local, *peer, *strand));
        }
        for ((_, local, peer, strand), score) in &mut self.ferries.scores {
            score.observe_public(*strand, &samples[&(*local, *peer, *strand)]);
        }
    }

    pub(super) fn refresh_ferries(&mut self) -> Result<()> {
        self.sample_ferries();
        let network = &mut self.network;
        self.ferries
            .active
            .retain(|key| self.renewals.contains_key(key));
        self.ferries
            .signed
            .retain(|&(strand, _), &mut (local, anchor)| {
                network
                    .node(local)
                    .is_ok_and(|n| n.ledger(strand).period_anchor() == anchor)
            });
        let previous = self.ferries.boarded.len();
        self.ferries
            .boarded
            .retain(|seat, _| self.ferries.signed.contains_key(seat));
        if previous != self.ferries.boarded.len() {
            let tracked = self
                .ferries
                .boarded
                .values()
                .map(|(_, key)| *key)
                .collect::<BTreeSet<_>>();
            self.ferries
                .submitted
                .retain(|key, _| tracked.contains(key));
        }
        self.ferries.watching.retain(|key, (round, _)| {
            self.renewals.contains_key(key)
                || running(network, key.0, key.1)
                    .and_then(current_round)
                    .is_ok_and(|r| r.contains_partition(*round))
        });
        network.prune_ferry_signals();
        let mut retry = Vec::new();
        self.ferries.waiting.retain(|&(strand, id), c| {
            let Ok(chain) = running(network, c.local, strand) else {
                c.withdraw(network, strand, id);
                return true;
            };
            if c.plan.seat().check(chain).is_err() || chain.ferry_redeemed(id) {
                println!(
                    "Removing stale renewal for {} at {} {}.",
                    c.name,
                    block_number(id.height),
                    id.index
                );
                c.withdraw(network, strand, id);
                return false;
            }
            let open = self.wallets.contains_key(&c.name);
            if !chain.ferry_registered(id) {
                if !open {
                    return true;
                }
                if !chain.can_register_for_matching() {
                    println!("No registration window left for {} before expiry.", c.name);
                    c.withdraw(network, strand, id);
                    return false;
                }
                if c.last_tip != chain.tip()
                    && let Some(tx) = c.plan.registration()
                {
                    retry.push((c.local, tx.clone()));
                }
                c.last_tip = chain.tip();
                return true;
            }
            c.last_tip = chain.tip();
            true
        });
        for (local, tx) in retry {
            if let Err(error) = self.network.submit(local, tx) {
                eprintln!(
                    "Original registration could not be relayed ({error}). No new fee authorized."
                );
            }
        }
        let groups = self.refresh_readiness();
        for group in self.schedule_ferries(groups)? {
            if self.renewals.len() >= MAX_BATCHES {
                break;
            }
            if let Err(error) = self.board(group) {
                eprintln!("Automatic ferry could not complete ({error}).");
            }
        }
        self.sample_ferries();
        Ok(())
    }

    pub(super) fn reclose_ferries(&mut self) {
        let keys = self.ferries.active.iter().copied().collect::<Vec<_>>();
        for key @ (peer, strand, directory) in keys {
            if peer != self.selected {
                continue;
            }
            let Some(batch) = self.renewals.get_mut(&key) else {
                continue;
            };
            if batch.commitment().is_ok() {
                continue;
            }
            let result = running(&self.network, peer, strand)
                .and_then(|chain| batch.close(chain))
                .and_then(|()| {
                    self.ferry_outcome(key, true);
                    self.submit_batch(key)
                });
            if let Err(error) = result {
                eprintln!("Ferry {} skipped ({error})", mining::hex(&directory));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ferry_commands_do_not_create_empty_sessions() -> Result<()> {
        let mut console = Console::new()?;
        console.command(&["ferry", "status"])?;
        console.command(&["ferry", "seats", "0"])?;
        console.command(&["ferry", "cover", "0"])?;
        console.command(&["ferry", "pool", "0"])?;
        console.command(&["node", "new", "7"])?;
        assert!(!linked(&console.network, 0, 7));
        console.command(&["connect", "7"])?;
        assert!(linked(&console.network, 0, 7));
        for cmd in [
            &["ferry", "join", "alice", "7", "0", "1", "2"][..],
            &["ferry", "register", "alice", "0", "1", "2"],
            &["ferry", "cover", "0", "1"],
            &["ferry", "roster", "0", "1", "2"],
            &["ferry", "leave", "alice", "0", "1", "2"],
            &["ferry", "score", "missing"],
            &["ferry", "join"],
            &["renew"],
            &["renew", "alice", "0", "1", "2"],
            &["ferry", "propose", "0", "1", "2"],
            &["ferry", "prefer", "alice", "0", "1", "2"],
            &["ferry", "choices", "0", "1", "2"],
            &["ferry", "ready", "alice", "0", "1", "2"],
            &["ferry", "review", "alice", "7", "0", "1", "2", "00"],
        ] {
            assert!(console.command(cmd).is_err());
        }
        console.command(&["tick", "300000"])?;
        assert_eq!(console.network.elapsed_ms(), 300_000);
        assert!(console.ferries.waiting.is_empty());
        assert!(console.ferries.active.is_empty());
        assert!(console.ferries.scores.is_empty());
        Ok(())
    }

    #[test]
    fn renewal_keeps_registration_and_settlement_fees_separate() -> Result<()> {
        let options = [
            "bob",
            "fee",
            "5",
            "payer",
            "carol",
            "registration-fee",
            "0.0002XAD",
        ];
        let (terms, payer, fee) = renewal_options("alice", &options)?;
        assert_eq!(terms, &["bob", "fee", "5"]);
        assert_eq!((payer, fee), ("carol", 2));
        let (_, payer, fee) = renewal_options("alice", &[])?;
        assert_eq!((payer, fee), ("alice", PAYMENT_FEE));
        assert!(renewal_options("alice", &["registration-fee", "0"]).is_err());
        Ok(())
    }

    #[test]
    fn registration_charges_each_seat_and_allows_a_sponsor() -> Result<()> {
        let (pairs, payer, fee) = registration_terms("alice", &["1", "2", "3", "4"])?;
        assert_eq!(pairs, &["1", "2", "3", "4"]);
        assert_eq!((payer, fee), ("alice", 2));
        let (pairs, payer, fee) =
            registration_terms("alice", &["1", "2", "payer", "bob", "fee", "0.0015XAD"])?;
        assert_eq!(pairs, &["1", "2"]);
        assert_eq!((payer, fee), ("bob", 15));
        assert!(registration_terms("alice", &["1", "2", "3", "4", "fee", "1"]).is_err());
        assert!(registration_terms("alice", &["1", "2", "fee", "0"]).is_err());
        Ok(())
    }
}

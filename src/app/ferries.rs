//! Isolated-network driver. The coordinator sees signed reservations, then
//! shuffled submissions. The console routes messages between local wallets.
use super::*;
use rand::seq::SliceRandom;
use rand_core::{OsRng, RngCore};
use std::collections::BTreeSet;
use xad::protocol::{OutputId, SpendAges};
use xad::transaction::{Ferry, FerryBooking, FerryLid, FerryReservation, FerrySeat};

type BatchKey = (Peer, Strand, xad::Hash);
const RESERVATION_MS: u64 = 300_000;

#[derive(Default)]
pub(super) struct Ferries {
    waiting: BTreeMap<(Peer, xad::Hash), Waiting>,
    active: BTreeMap<BatchKey, Active>,
    scores: BTreeMap<(String, Peer), Score>,
}

struct Waiting {
    public: Ferry,
    // These are wallet-local instructions, never part of the public roster.
    clients: Vec<Client>,
}

struct Client {
    name: String,
    local: Peer,
    booking: FerryBooking,
    until: u64,
    checked: [(xad::Hash, SpendAges); 2],
}

impl Client {
    fn seat(&self) -> FerrySeat {
        self.booking.reservation().seat()
    }

    fn current(&mut self, network: &Network, peer: Peer, wallet: &Wallet) -> Result<()> {
        let seat = self.seat();
        let local = running(network, self.local, seat.strand())?;
        let remote = running(network, peer, seat.strand())?;
        let views = [local, remote].map(|v| (v.tip(), v.next_spend_ages()));
        // Nonce attempts and ordinary commands don't change eligibility.
        if self.checked != views {
            self.booking.check(wallet, local)?;
            seat.check(remote)?;
            self.checked = views;
        }
        Ok(())
    }
}

struct Active {
    local: Peer,
    name: String,
    manifest: Ferry,
    lid: FerryLid,
    pending: PendingLid,
}

#[derive(Default)]
struct Score {
    closed: u64,
    expired: u64,
    invalid: u64,
}

impl Score {
    fn value(&self) -> i128 {
        // A single quiet round is neutral. This measures service, never work.
        i128::from(self.closed) - i128::from(self.expired / 2) - 3 * i128::from(self.invalid)
    }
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

fn source(chain: &Ledger, height: &str, index: &str) -> Result<OutputId> {
    Ok(OutputId {
        height: retained(chain, height)?,
        index: amount(index)?
            .try_into()
            .map_err(|_| Error("invalid output index"))?,
    })
}

impl Console {
    pub(super) fn check_unreserved(&self, strand: Strand, id: OutputId) -> Result<()> {
        let same = |s: FerrySeat| s.strand() == strand && s.output() == id;
        if self
            .ferries
            .waiting
            .values()
            .any(|w| w.clients.iter().any(|c| same(c.seat())))
            || self
                .ferries
                .active
                .values()
                .any(|a| a.manifest.reservations().any(|r| same(r.seat())))
        {
            return Err(Error("output already on a ferry"));
        }
        Ok(())
    }

    pub(super) fn ferry(&mut self, args: &[&str]) -> Result<()> {
        match args {
            [
                role @ ("join" | "lid"),
                name,
                peer,
                s,
                height,
                index,
                terms @ ..,
            ] => {
                let coordinator = amount(peer)?;
                let chain = running(&self.network, self.selected, strand(s)?)?;
                let id = source(chain, height, index)?;
                let seat = FerrySeat::for_output(chain, id)?;
                self.reserve(name, coordinator, seat, *role == "lid", terms)
            }
            ["leave", name, s, height, index] => {
                let s = strand(s)?;
                let chain = self.network.node(self.selected)?.ledger(s);
                let id = source(chain, height, index)?;
                for wait in self.ferries.waiting.values_mut() {
                    if let Some(i) = wait.clients.iter().position(|c| {
                        c.name == *name && c.seat().strand() == s && c.seat().output() == id
                    }) {
                        wait.public.withdraw(id);
                        wait.clients.swap_remove(i);
                        return Ok(());
                    }
                }
                Err(Error("no unsigned reservation for that output"))
            }
            ["status"] => {
                for ((peer, _), wait) in &self.ferries.waiting {
                    let mut counts = [0; 16];
                    for pass in wait.public.reservations() {
                        counts[pass.seat().output().month() as usize % 16] += 1;
                    }
                    println!(
                        "Node {peer} strand {}   {}/64   lid {}   seats by month {counts:?}",
                        wait.clients[0].seat().strand().index(),
                        wait.clients.len(),
                        wait.public.reservations().any(|r| r.is_lid())
                    );
                }
                for (peer, s, directory) in self.ferries.active.keys() {
                    println!(
                        "Node {peer} strand {}   signed   {}",
                        s.index(),
                        mining::hex(directory)
                    );
                }
                Ok(())
            }
            ["score", name] => {
                self.wallet(name)?;
                for ((_, peer), score) in self.ferries.scores.iter().filter(|((w, _), _)| w == name)
                {
                    println!(
                        "Node {peer}   score {}   closed {}   expired {}   invalid {}",
                        score.value(),
                        score.closed,
                        score.expired,
                        score.invalid
                    );
                }
                Ok(())
            }
            _ => Err(Error("expected ferry join, lid, leave, status or score")),
        }
    }

    fn reserve(
        &mut self,
        name: &str,
        peer: Peer,
        seat: FerrySeat,
        lid: bool,
        terms: &[&str],
    ) -> Result<()> {
        let local = self.selected;
        if !linked(&self.network, local, peer) {
            return Err(Error("connect to the ferry coordinator first"));
        }
        let wallet = self.wallet(name)?;
        let (to, fee) = self.renewal_terms(wallet, terms)?;
        let key = (peer, seat.group());
        self.check_unreserved(seat.strand(), seat.output())?;
        let round = if let Some(w) = self.ferries.waiting.get(&key) {
            w.public.round()
        } else {
            if self.ferries.waiting.len() >= 32 {
                return Err(Error("ferry queue full"));
            }
            let mut round = [0; 32];
            OsRng.fill_bytes(&mut round);
            round
        };
        let chain = running(&self.network, local, seat.strand())?;
        let booking = wallet.reserve_ferry(chain, seat.output(), round, to, fee, lid)?;
        let pass = FerryReservation::from_bytes(&booking.reservation().bytes())?;
        let until = self
            .network
            .elapsed_ms()
            .checked_add(RESERVATION_MS)
            .ok_or(Error("reservation clock overflow"))?;
        let coordinator = running(&self.network, peer, seat.strand())?;
        let wait = match self.ferries.waiting.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => {
                let wait = entry.into_mut();
                wait.public.admit(coordinator, pass)?;
                wait
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut public = Ferry::new(round);
                public.admit(coordinator, pass)?;
                entry.insert(Waiting {
                    public,
                    clients: Vec::new(),
                })
            }
        };
        wait.clients.push(Client {
            name: name.into(),
            local,
            booking,
            until,
            checked: [chain, coordinator].map(|v| (v.tip(), v.next_spend_ages())),
        });
        println!("Node {peer}   {} of 64 seats reserved", wait.clients.len());
        Ok(())
    }
}

impl Console {
    fn board(&mut self, peer: Peer, strand: Strand, wait: Waiting) -> Result<()> {
        if self.renewals.len() >= 32 {
            return Err(Error("local renewal queue full"));
        }
        let chain = running(&self.network, peer, strand)?;
        let names = wait
            .clients
            .iter()
            .map(|c| c.name.clone())
            .collect::<BTreeSet<_>>();
        let manifest = Ferry::from_bytes(&wait.public.bytes())?;
        let directory = manifest.roster(chain)?.directory();
        let key = (peer, strand, directory);
        if self.renewals.contains_key(&key) {
            return Err(Error("directory already in progress"));
        }
        // Check the whole proposal independently at each participating node
        // before any wallet signs. Forks or missed updates are not misconduct.
        let sources = wait
            .clients
            .iter()
            .map(|c| c.local)
            .collect::<BTreeSet<_>>();
        for local in sources {
            let view = running(&self.network, local, strand)?;
            if manifest.roster(view).is_err() {
                for name in names {
                    self.ferries.scores.entry((name, peer)).or_default().invalid += 1;
                }
                return Err(Error("wallet rejected the ferry roster"));
            }
        }
        let mut rows = Vec::new();
        let mut lid = None;
        for client in wait.clients {
            if client.booking.reservation().is_lid() {
                lid = Some(client);
            } else {
                let view = running(&self.network, client.local, strand)?;
                let row = client
                    .booking
                    .sign(self.wallet(&client.name)?, view, &manifest)?;
                rows.push(RenewalSubmission::from_bytes(&row.bytes())?);
            }
        }
        // Avoid publishing a mapping from reservation order to payments.
        rows.shuffle(&mut OsRng);
        let mut batch = RenewalBatch::new(directory);
        for row in rows {
            batch.append(chain, row)?;
        }
        let Client {
            name,
            local,
            booking,
            ..
        } = lid.ok_or(Error("missing ferry lid"))?;
        let view = running(&self.network, local, strand)?;
        let lid = booking.into_lid(view, &manifest, batch.prefix()?)?;
        let pending = lid.sign(self.wallet(&name)?, view)?;
        batch.close(chain, pending.lid().clone())?;
        self.renewals.insert(key, batch);
        self.ferries.active.insert(
            key,
            Active {
                local,
                name,
                manifest,
                lid,
                pending,
            },
        );
        for name in names {
            self.ferries.scores.entry((name, peer)).or_default().closed += 1;
        }
        println!(
            "Ferry {} closed on node {peer}. Keep the lid wallet open.",
            mining::hex(&directory)
        );
        Ok(())
    }

    pub(super) fn refresh_ferries(&mut self) -> Result<()> {
        let clock = self.network.elapsed_ms();
        let scores = &mut self.ferries.scores;
        let mut ready = Vec::new();
        self.ferries.waiting.retain(|&key @ (peer, _), wait| {
            let mut expired = BTreeSet::new();
            wait.clients.retain_mut(|c| {
                let seat = c.seat();
                if linked(&self.network, c.local, peer)
                    && let Some(w) = self.wallets.get(&c.name)
                    && c.current(&self.network, peer, &w.wallet).is_ok()
                {
                    if c.until > clock {
                        return true;
                    }
                    expired.insert(c.name.clone());
                }
                wait.public.withdraw(seat.output());
                false
            });
            for name in expired {
                scores.entry((name, peer)).or_default().expired += 1;
            }
            if wait.clients.len() == BATCH_SIZE
                && wait
                    .clients
                    .iter()
                    .all(|c| c.checked[0].0 == c.checked[1].0)
            {
                ready.push(key);
            }
            !wait.clients.is_empty()
        });
        self.ferries.active.retain(|key, active| {
            if !self.renewals.contains_key(key) {
                return false;
            }
            if !self.wallets.contains_key(&active.name) {
                self.renewals.remove(key);
                eprintln!(
                    "Lid wallet closed. Discarding local ferry {}.",
                    mining::hex(&key.2)
                );
                return false;
            }
            true
        });
        for key in ready {
            if self.renewals.len() >= 32 {
                break;
            }
            let wait = self.ferries.waiting.remove(&key).expect("ready ferry");
            self.board(key.0, wait.clients[0].seat().strand(), wait)?;
        }
        Ok(())
    }

    /// The other 63 can be offline. Never silently substitute their partners.
    pub(super) fn reclose_ferries(&mut self) {
        for (key @ &(peer, strand, _), active) in &mut self.ferries.active {
            if peer != self.selected || !linked(&self.network, active.local, peer) {
                continue;
            }
            let Some(batch) = self.renewals.get_mut(key) else {
                continue;
            };
            if batch.commitment().is_ok() {
                continue;
            }
            let mut refresh = || -> Result<PendingLid> {
                let wallet = &self
                    .wallets
                    .get(&active.name)
                    .ok_or(Error("lid wallet closed"))?
                    .wallet;
                let view = running(&self.network, active.local, strand)?;
                let chain = running(&self.network, peer, strand)?;
                if view.tip() != chain.tip() {
                    return Err(Error("sync the lid wallet before preparing work"));
                }
                let pending = active.lid.sign(wallet, view)?;
                batch.close(chain, pending.lid().clone())?;
                Ok(pending)
            };
            match refresh() {
                Ok(lid) => active.pending = lid,
                Err(e) => eprintln!("Ferry {} skipped ({e})", mining::hex(&key.2)),
            }
        }
    }

    pub(super) fn open_ferry(
        &mut self,
        key: BatchKey,
        solution: &xad::ticket::Solution,
    ) -> Result<bool> {
        let Some(active) = self.ferries.active.get(&key) else {
            return Ok(false);
        };
        if !linked(&self.network, active.local, key.0) {
            return Err(Error("lid wallet disconnected"));
        }
        let batch = self.renewals.get_mut(&key).ok_or(Error("missing ferry"))?;
        let request = batch.request(solution)?;
        let node = self.network.node(active.local)?;
        let reply = active
            .pending
            .release(&request, node, engine(&mut self.engine)?)?;
        batch.add_reply(reply)?;
        let tx = batch.settle(running(&self.network, key.0, key.1)?)?;
        self.network.submit(key.0, tx)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ferry_commands_do_not_create_empty_sessions() -> Result<()> {
        let mut console = Console::new()?;
        console.command(&["ferry", "status"])?;
        console.command(&["node", "new", "7"])?;
        assert!(!linked(&console.network, 0, 7));
        console.command(&["connect", "7"])?;
        assert!(linked(&console.network, 0, 7));
        for cmd in [
            &["ferry", "join", "alice", "7", "0", "1", "2"][..],
            &["ferry", "lid", "alice", "7", "0", "1", "2"],
            &["ferry", "leave", "alice", "0", "1", "2"],
            &["ferry", "score", "missing"],
            &["ferry", "join"],
        ] {
            assert!(console.command(cmd).is_err());
        }
        console.command(&["tick", "300000"])?;
        assert_eq!(console.network.elapsed_ms(), RESERVATION_MS);
        assert!(console.ferries.waiting.is_empty());
        assert!(console.ferries.active.is_empty());
        assert!(console.ferries.scores.is_empty());
        Ok(())
    }

    #[test]
    fn score_measures_service_per_wallet_and_peer() {
        let mut ferries = Ferries::default();
        let alice = ferries.scores.entry(("alice".into(), 5)).or_default();
        alice.closed += 1;
        alice.expired += 1;
        assert_eq!(alice.value(), 1);
        alice.expired += 1;
        assert_eq!(alice.value(), 0);
        alice.invalid += 1;
        assert_eq!(alice.value(), -3);
        assert_eq!(
            ferries
                .scores
                .entry(("alice".into(), 6))
                .or_default()
                .value(),
            0
        );
        assert_eq!(
            ferries.scores.entry(("bob".into(), 5)).or_default().value(),
            0
        );
    }
}

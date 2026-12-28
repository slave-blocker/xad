//! Wallets initiate candidate discovery. A readiness proof circulates
//! before any payment terms or masked submissions leave the owner.
use super::*;
use xad::wallet::{FerryFilter, READINESS_TTL_MS};

struct Match {
    partition: Hash,
    directory: Hash,
    ids: [OutputId; BATCH_SIZE],
    primary: bool,
}

impl Client {
    pub(super) fn withdraw(&self, network: &mut Network, strand: Strand, id: OutputId) {
        network.withdraw_ferry(self.local, strand, id);
    }

    fn matches(&self, view: &Ledger, id: OutputId) -> Result<Vec<Match>> {
        let mut matches = vec![];
        if !view.ferry_registered(id) {
            return Ok(matches);
        }
        let Some(round) = view.ferry_round()? else {
            return Ok(matches);
        };
        for (partition, ids) in round.choices(id) {
            if boarding::includes(ids, &self.required)
                && let Some(directory) = view.ferry_directory(id, partition)?
            {
                matches.push(Match {
                    partition,
                    directory,
                    ids: *ids,
                    primary: partition == round.id(),
                });
            }
        }
        Ok(matches)
    }

    fn announce(
        &mut self,
        network: &mut Network,
        owner: Option<&Wallet>,
        key: SeatKey,
        allowed: Option<&BTreeSet<Peer>>,
        groups: &mut boarding::Candidates,
    ) -> Result<()> {
        let (strand, id) = key;
        let now = network.elapsed_ms();
        let matches = self.matches(running(network, self.local, strand)?, id)?;
        // A single proof is shared by all eligible collectors. Only a
        // pinned client can opt in to sending advance payments.
        let parts = matches
            .iter()
            .filter(|m| owner.is_some() && !self.sent.contains_key(&m.directory))
            .map(|m| m.partition)
            .collect::<Vec<_>>();
        let mut reached = BTreeSet::new();
        if let Some(wallet) = owner
            && !parts.is_empty()
        {
            let view = running(network, self.local, strand)?;
            let round = current_round(view)?;
            let refresh = self.notice.as_ref().is_none_or(|old| {
                old.tip() != view.tip()
                    || now.saturating_sub(old.issued_ms()) >= READINESS_TTL_MS / 2
                    || old.choice_count() as usize != parts.len()
                    || parts.iter().any(|&p| !old.includes(round, p))
            });
            if refresh {
                let signal = wallet.ferry_readiness_for(view, id, &parts, now)?;
                self.withdraw(network, strand, id);
                self.notice = Some(signal);
            }
            let signal = self.notice.as_ref().expect("signed readiness");
            reached.extend(network.signal_ferry_where(self.local, signal, |peer| {
                self.pinned.is_none_or(|pin| pin == peer)
                    && allowed.is_none_or(|peers| peers.contains(&peer))
            })?);
        } else {
            self.withdraw(network, strand, id);
            self.notice = None;
        }
        for candidate in matches {
            let part = candidate.partition;
            let mut saved = BTreeSet::new();
            let collectors = if let Some(&(peer, _)) = self.sent.get(&candidate.directory) {
                if running(network, peer, strand).is_ok_and(|view| {
                    view.ferry_directory(id, part).ok().flatten() == Some(candidate.directory)
                }) {
                    saved.insert(peer);
                }
                &saved
            } else {
                &reached
            };
            groups.add(
                strand,
                (part, candidate.directory),
                &candidate.ids,
                candidate.primary,
                !self.required.is_empty(),
                collectors,
            );
        }
        Ok(())
    }
}

impl Console {
    pub(super) fn refresh_readiness(&mut self) -> boarding::Candidates {
        let mut groups = boarding::Candidates::default();
        let restricted = self
            .ferries
            .waiting
            .iter()
            .filter(|(_, c)| !c.sent.is_empty())
            .map(|(&key, c)| (key, self.remaining_collectors(c, key.0)))
            .collect::<BTreeMap<_, _>>();
        for (&key, client) in &mut self.ferries.waiting {
            let owner = self.wallets.get(&client.name).map(|item| &item.wallet);
            if let Err(error) = client.announce(
                &mut self.network,
                owner,
                key,
                restricted.get(&key),
                &mut groups,
            ) {
                client.withdraw(&mut self.network, key.0, key.1);
                client.notice = None;
                eprintln!("No readiness from {} ({error}).", client.name);
            }
        }
        groups
    }

    // Status is a cheap summary from the same verified inboxes. The detailed
    // wallet view independently verifies the actual messages being returned.
    pub(super) fn best_ready(
        &self,
        client: &Client,
        chain: &Ledger,
        id: OutputId,
    ) -> Result<usize> {
        let mut best = 0;
        for candidate in client.matches(chain, id)? {
            for peer in std::iter::once(client.local).chain(self.network.peers(client.local)) {
                if client.pinned.is_some_and(|p| p != peer) {
                    continue;
                }
                let count = candidate
                    .ids
                    .iter()
                    .filter(|&&seat| {
                        self.network
                            .ferry_signal(peer, chain.strand(), candidate.partition, seat)
                            .is_some_and(|s| s.tip() == chain.tip())
                    })
                    .count();
                best = best.max(count);
            }
        }
        Ok(best)
    }

    // Use the observer's canonical view on each query, including after a
    // fork. A closure, or a ticket that mentions it, is insufficient.
    fn show_boarded(&self, name: &str, chain: &Ledger, id: OutputId) -> bool {
        let seat = (chain.strand(), id);
        let Some((owner, key)) = self.ferries.boarded.get(&seat) else {
            return false;
        };
        if name != owner
            || !self
                .ferries
                .signed
                .get(&seat)
                .is_some_and(|entry| entry.local == self.selected)
        {
            return false;
        }
        if let Some(&(height, txid)) = self.ferries.submitted.get(key) {
            if chain.ferry_confirmed_at(height, &txid) {
                println!(
                    "Renewal confirmed at height {} on this branch.",
                    block_number(height)
                );
                return true;
            }
            if self
                .network
                .node(self.selected)
                .is_ok_and(|node| node.public_transaction(key.1, &txid).is_some())
            {
                println!("Complete ferry in the public pool. Waiting for confirmation.");
                return true;
            }
        }
        if chain.ferry_redeemed(id) {
            println!("Seat redeemed on this branch. Check the recipient wallet for the payment.");
        } else if let Some(batch) = self.renewals.get(key) {
            if batch.commitment_at(chain).is_ok() {
                println!(
                    "Signed and closed at node {}. Waiting for public relay or confirmation.",
                    key.0
                );
            } else {
                println!(
                    "Signed at node {}. Waiting for closure on this parent.",
                    key.0
                );
            }
        } else {
            println!("Signed earlier. No active collection or confirmation seen on this branch.");
        }
        true
    }

    pub(super) fn show_readiness(
        &self,
        name: &str,
        chain: &Ledger,
        id: OutputId,
        summary: bool,
        directory: Option<Hash>,
    ) -> Result<()> {
        let wallet = self.wallet(name)?;
        let strand = chain.strand();
        let last = chain.last_ferry_snapshot();
        println!(
            "{} master heights left through {}. Last registration height {}.",
            last + 4 - chain.next_height(),
            block_number(last + 3),
            block_number(last)
        );
        let releases = self.ferries.signed.get(&(strand, id)).filter(|s| {
            s.local == self.selected && s.owner == name && s.anchor == chain.period_anchor()
        });
        if let Some(sent) = releases {
            let count = sent.directories.len();
            let unique = sent.directories.iter().collect::<BTreeSet<_>>().len();
            println!(
                "Session payment coverage {unique} distinct directories / {count} released signatures."
            );
        } else {
            println!("No payment signatures released for this seat in this session.");
        }
        if self.show_boarded(name, chain, id) {
            return Ok(());
        }
        if chain.ferry_redeemed(id) {
            println!("Seat redeemed on this branch. Check the recipient wallet for the payment.");
            return Ok(());
        }
        if !chain.ferry_registered(id) {
            if self.ferries.waiting.contains_key(&(strand, id)) {
                println!("Waiting for registration to confirm.");
            } else {
                println!("No confirmed registration for this output.");
            }
            return Ok(());
        }
        let client = self
            .ferries
            .waiting
            .get(&(strand, id))
            .filter(|c| c.local == self.selected && c.name == name);
        wallet.check_ferry(chain, id, RENEWAL_FEE)?;
        let assigned = chain
            .ferry_round()?
            .map_or(0, |round| round.choices(id).count());
        let pin = client.and_then(|c| c.pinned);
        let required = client.map_or(&[][..], |c| c.required.as_slice());
        let filter = FerryFilter {
            pin,
            companions: required,
            directory,
            passive: summary,
        };
        let candidates =
            FerryCandidate::discover_for(&self.network, self.selected, strand, id, filter)?;
        if directory.is_some() && candidates.is_empty() {
            return Err(Error("directory is not a current eligible choice"));
        }
        let coverage = FerryCoverage::measure(&candidates);
        if directory.is_none() {
            println!(
                "Assigned {assigned}   eligible {}   advertised {}   propagated {}   other 63 ready together {}   signalled by this seat {}   notice held by an advertiser for {} of {} advertised directories",
                coverage.eligible,
                coverage.advertised,
                coverage.propagated,
                coverage.ready,
                coverage.signalled,
                coverage.carried,
                coverage.advertised
            );
        }
        if summary {
            for candidate in candidates.iter().filter(|c| c.advertisers() > 0) {
                println!(
                    "{}   {} advertisers   advertisers with this notice {:?}",
                    mining::hex(&candidate.roster.directory()),
                    candidate.advertisers(),
                    candidate.carriers().collect::<Vec<_>>(),
                );
            }
            return Ok(());
        }
        if candidates.is_empty() {
            println!(
                "No eligible roster yet. A confirmed registration alone cannot renew this output."
            );
        }
        for candidate in candidates {
            let best = client
                .and_then(|c| c.pinned)
                .or_else(|| candidate.best_collector());
            let mut ready = candidate.ready();
            let mut collector = String::from("no collector");
            let mut record = String::from("no observed settlements");
            if let Some(peer) = best {
                ready = candidate.ready_at(peer);
                collector = match candidate.receipts_at(peer) {
                    Some(n) => format!("node {peer} with {n} verified neighbor receipts"),
                    None => format!("node {peer}"),
                };
                if let Some(score) =
                    self.ferries
                        .scores
                        .get(&(name.into(), self.selected, peer, strand))
                {
                    let service = score.service(chain);
                    if service.published_groups > 0 {
                        record = format!(
                            "{}/{} public ferries settled",
                            service.settled_groups, service.published_groups
                        );
                    }
                }
            }
            println!(
                "Choice {}   {}   {} advertisers   ready {ready}/{BATCH_SIZE} at {collector}   {} distinct across {} reporting nodes   {record}",
                candidate.choice,
                mining::hex(&candidate.roster.directory()),
                candidate.advertisers(),
                candidate.unique_ready(),
                candidate.observers()
            );
            if candidate.missing_only_me() && best == candidate.best_collector() {
                println!("The other 63 seats signalled here. This output is the missing seat.");
            }
        }
        println!(
            "Includes the local node. Reports can overlap and expire. Only a confirmed batch moves funds."
        );
        Ok(())
    }

    pub(super) fn show_choices(
        &self,
        chain: &Ledger,
        id: OutputId,
        required: &[OutputId],
    ) -> Result<()> {
        let mut count = 0;
        let round = current_round(chain)?;
        for candidate in FerryCandidate::discover_for(
            &self.network,
            self.selected,
            chain.strand(),
            id,
            FerryFilter {
                companions: required,
                ..Default::default()
            },
        )? {
            let Some((_, ids)) = round.choices(id).find(|(p, _)| *p == candidate.partition) else {
                continue;
            };
            if !boarding::includes(ids, required)
                || self.compatible_passengers(chain.strand(), ids).is_err()
            {
                continue;
            }
            count += 1;
            let pairs = ids
                .iter()
                .map(|id| format!("{} {}", block_number(id.height), id.index))
                .collect::<Vec<_>>()
                .join(" ");
            let receipts = candidate
                .best_receipts()
                .map_or_else(|| "not requested".into(), |n| n.to_string());
            println!(
                "Choice {}   {}   best ready {}/{BATCH_SIZE}   verified neighbor receipts {receipts}   {} reporting nodes   {pairs}",
                candidate.choice,
                mining::hex(&candidate.roster.directory()),
                candidate.ready(),
                candidate.observers()
            );
        }
        println!("{count} compatible choices in this round.");
        Ok(())
    }
}

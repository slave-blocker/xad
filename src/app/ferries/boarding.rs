//! Offline rows are held by their original collector. A conflicting
//! payment is never used to displace an existing mempool entry.
use super::*;
use std::cmp::Reverse;

type RosterIds = [OutputId; BATCH_SIZE];

pub(super) struct Group {
    strand: Strand,
    partition: Hash,
    directory: Hash,
    ids: RosterIds,
    present: usize,
    reports: BTreeMap<Peer, usize>,
    signals: usize,
    primary: bool,
}

#[derive(Default)]
pub(super) struct Candidates(BTreeMap<(Strand, Hash, Hash), Group>);

impl Candidates {
    // Each passenger contributes at most one vote at each collector.
    // Counts from disconnected collectors must never be added together.
    pub(super) fn add(
        &mut self,
        strand: Strand,
        (partition, directory): (Hash, Hash),
        ids: &RosterIds,
        primary: bool,
        constrained: bool,
        recipients: &BTreeSet<Peer>,
    ) {
        if recipients.is_empty() {
            return;
        }
        let group = self
            .0
            .entry((strand, partition, directory))
            .or_insert_with(|| Group {
                strand,
                partition,
                directory,
                ids: *ids,
                present: 0,
                signals: 0,
                primary,
                reports: BTreeMap::new(),
            });
        group.signals += usize::from(constrained);
        for &peer in recipients {
            let count = group.reports.entry(peer).or_default();
            *count += 1;
            group.present = group.present.max(*count);
        }
    }

    pub(super) fn ready_first(self) -> Vec<Group> {
        let mut groups = self
            .0
            .into_values()
            .filter(|group| group.present >= BATCH_SIZE - 1)
            .collect::<Vec<_>>();
        // Finish a ready backup before waiting for a missing passenger.
        // Among equally full rosters prefer the oldest-first partition.
        groups.sort_by_key(|g| (Reverse((g.present, g.primary, g.signals)), g.directory));
        groups
    }
}

pub(super) fn includes(ids: &RosterIds, required: &[OutputId]) -> bool {
    required.iter().all(|id| ids.binary_search(id).is_ok())
}

// Reserve one signature for a complete group. All previous releases count
// across peers and shuffles, even if a newer round has replaced the old one.
fn may_sign(sent: usize, limit: usize, complete: bool, advance: bool) -> bool {
    if advance {
        sent + usize::from(!complete) < limit
    } else {
        complete && sent == 0 && limit > 0
    }
}

// Derived ordering compares these criteria in declaration order.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Rating {
    clean: bool,
    limit: usize,
    live: bool,
    efficiency: usize,
    points: i128,
}

// Keep the readiness and history safeguards ahead of propagation.
// A lucky digest or a faster response never changes this order.
fn priority(ready: usize, receipts: usize, lowest: Rating, total: i128, peer: Peer) -> impl Ord {
    (ready, lowest.clean, receipts, lowest, total, Reverse(peer))
}

struct Offer {
    peer: Peer,
    invitation: FerryInvitation,
    signers: Vec<OutputId>,
    complete: bool,
}

impl Console {
    fn rating(&self, client: &Client, peer: Peer, strand: Strand) -> Rating {
        let Ok(chain) = running(&self.network, client.local, strand) else {
            return Rating::default();
        };
        let live = self.shared_ferries(client.local, peer, strand).len();
        let key = (client.name.clone(), client.local, peer, strand);
        let Some(score) = self.ferries.scores.get(&key) else {
            return Rating {
                clean: true,
                limit: 1,
                live: live != 0,
                ..Rating::default()
            };
        };
        let service = score.service(chain);
        Rating {
            clean: score.invalid() + score.conflicts() + score.abandoned_count() == 0,
            limit: score.signature_limit(&service, live),
            live: live != 0,
            efficiency: service.efficiency_percent(),
            points: score.value(),
        }
    }

    pub(super) fn remaining_collectors(&self, c: &Client, strand: Strand) -> BTreeSet<Peer> {
        std::iter::once(c.local)
            .chain(self.network.peers(c.local))
            .filter(|&peer| {
                c.pinned.is_none_or(|pin| pin == peer)
                    && may_sign(
                        c.sent.len(),
                        self.rating(c, peer, strand).limit,
                        true,
                        c.advance,
                    )
            })
            .collect()
    }

    fn offer(&self, group: &Group, peer: Peer) -> Option<(Offer, usize)> {
        let strand = group.strand;
        let chain = running(&self.network, peer, strand).ok()?;
        let roster = candidate(chain, group.ids[0], group.partition).ok()?;
        let key = (peer, strand, roster.directory());
        if roster.directory() != group.directory || self.renewals.contains_key(&key) {
            return None;
        }
        // Avoid asking miners for work when no wallet can sign.
        let (signers, complete) = self.willing(group, key);
        let local = self.ferries.waiting[&(strand, *signers.first()?)].local;
        let invitation = self
            .network
            .invite_ferry(peer, group.partition, &roster)
            .ok()?;
        let receipts = self
            .network
            .verify_ferry_invitation(local, peer, &invitation)
            .ok()?;
        Some((
            Offer {
                peer,
                invitation,
                signers,
                complete,
            },
            receipts,
        ))
    }

    fn coordinators(&self, group: &Group) -> Vec<Offer> {
        let strand = group.strand;
        let mut observers = BTreeMap::new();
        for &id in &group.ids {
            let Some(client) = self.ferries.waiting.get(&(strand, id)) else {
                // An earlier complete group in this pass has priority.
                if self.ferries.signed.contains_key(&(strand, id)) {
                    return Vec::new();
                }
                continue;
            };
            if !includes(&group.ids, &client.required) {
                return Vec::new();
            }
            observers.insert((&client.name, client.local, client.pinned), client);
        }
        let mut peers = Vec::new();
        for (&peer, &count) in &group.reports {
            if count < BATCH_SIZE - 1 {
                continue;
            }
            if !observers
                .values()
                .all(|c| c.pinned.is_none_or(|p| p == peer) && linked(&self.network, c.local, peer))
            {
                continue;
            }
            let Some((offer, receipts)) = self.offer(group, peer) else {
                continue;
            };
            // Give each wallet one vote, regardless of its seat count.
            // A previously delivered row is tied to its collector in willing().
            let mut ratings = BTreeMap::new();
            for client in observers.values() {
                let rank = self.rating(client, peer, strand);
                ratings
                    .entry(&client.name)
                    .and_modify(|r| *r = std::cmp::min(*r, rank))
                    .or_insert(rank);
            }
            let lowest = ratings.values().min().copied().unwrap_or_default();
            let total = ratings.values().map(|rank| rank.points).sum::<i128>();
            peers.push((priority(count, receipts, lowest, total, peer), offer));
        }
        peers.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        peers.into_iter().map(|(_, offer)| offer).collect()
    }

    // Only the owner can issue new rows. Cached rows cannot change the
    // recipient, fee, roster or collector. A signed row is never sent twice.
    fn willing(&self, group: &Group, key: BatchKey) -> (Vec<OutputId>, bool) {
        let (peer, strand, directory) = key;
        let mut saved = 0;
        let mut ready = Vec::new();
        for &id in &group.ids {
            let Some(c) = self.ferries.waiting.get(&(strand, id)) else {
                continue;
            };
            if let Some((owner, _)) = c.sent.get(&directory) {
                if *owner != peer {
                    return (Vec::new(), false);
                }
                saved += 1;
                continue;
            }
            if self.wallets.contains_key(&c.name)
                && self
                    .network
                    .ferry_signal(peer, strand, group.partition, id)
                    .is_some()
                && let Ok(chain) = running(&self.network, c.local, strand)
                && current_round(chain).is_ok_and(|r| r.contains_partition(group.partition))
                && group.ids.iter().all(|&seat| chain.ferry_registered(seat))
            {
                ready.push(id);
            }
        }
        let complete = ready.len() + saved == BATCH_SIZE;
        if !complete && ready.len() + saved < BATCH_SIZE - 1 {
            return (Vec::new(), false);
        }
        let mut limits = BTreeMap::new();
        let count = ready.len();
        ready.retain(|&id| {
            let c = &self.ferries.waiting[&(strand, id)];
            let limit = *limits
                .entry((&c.name, c.local))
                .or_insert_with(|| self.rating(c, peer, strand).limit);
            may_sign(c.sent.len(), limit, complete, c.advance)
        });
        if complete && ready.len() != count {
            return (Vec::new(), false);
        }
        (ready, complete)
    }

    pub(super) fn board(&mut self, group: Group) -> Result<()> {
        let strand = group.strand;
        for Offer {
            peer,
            invitation,
            signers,
            complete,
        } in self.coordinators(&group)
        {
            let proposal = invitation.proposal();
            let key = (peer, strand, proposal.roster().directory());
            let observers = signers
                .iter()
                .map(|&id| {
                    let c = &self.ferries.waiting[&(strand, id)];
                    ((c.name.clone(), c.local), id)
                })
                .collect::<BTreeMap<_, _>>();
            if !observers.iter().all(|((name, local), &id)| {
                self.observe_invitation(name, *local, peer, strand, id, &invitation)
                    .is_ok()
            }) {
                continue;
            }
            let mut rows = Vec::with_capacity(signers.len());
            for id in signers {
                let c = &self.ferries.waiting[&(strand, id)];
                let chain = running(&self.network, c.local, strand)?;
                let row = c
                    .plan
                    .sign(self.wallet(&c.name)?, chain, proposal.roster())?;
                rows.push((id, RenewalSubmission::from_bytes(&row.bytes())?));
            }
            let anchor = running(&self.network, peer, strand)?.period_anchor();
            for (id, row) in rows {
                let client = self
                    .ferries
                    .waiting
                    .get_mut(&(strand, id))
                    .expect("queued signer");
                client.sent.insert(key.2, (peer, row));
                let local = client.local;
                let owner = client.name.clone();
                self.record_signed(&owner, local, (strand, id), anchor, key.2);
            }
            if !complete {
                // Withdraw the old mask immediately. The next refresh
                // can offer the remaining choices within the reduced budget.
                for &id in &group.ids {
                    if let Some(c) = self.ferries.waiting.get_mut(&(strand, id))
                        && c.sent.contains_key(&key.2)
                    {
                        c.withdraw(&mut self.network, strand, id);
                        c.notice = None;
                    }
                }
                println!("Held signatures for a ferry one passenger short at node {peer}.");
                return Ok(());
            }
            return self.collect(key, &group.ids);
        }
        Ok(())
    }

    fn collect(&mut self, key: BatchKey, ids: &RosterIds) -> Result<()> {
        let (peer, strand, directory) = key;
        let chain = running(&self.network, peer, strand)?;
        let mut rows = ids
            .iter()
            .map(|&id| {
                self.ferries.waiting[&(strand, id)].sent[&directory]
                    .1
                    .clone()
            })
            .collect::<Vec<_>>();
        rows.shuffle(&mut OsRng);
        let mut batch = RenewalBatch::new(directory);
        for row in rows {
            batch.append(chain, row)?;
        }
        // Release one complete transaction to relay. Other local candidate
        // copies for these seats disappear. Outside copies cannot be revoked.
        for &id in ids {
            if let Some(client) = self.ferries.waiting.remove(&(strand, id)) {
                client.withdraw(&mut self.network, strand, id);
                self.ferries
                    .boarded
                    .insert((strand, id), (client.name, key));
            }
        }
        let chain = running(&self.network, peer, strand)?;
        self.ferries.active.insert(key);
        self.renewals.insert(key, batch);
        self.renewals
            .get_mut(&key)
            .expect("just collected")
            .close(chain)?;
        self.ferry_outcome(key, true);
        println!(
            "Ferry {} closed on node {peer}. Signers may disconnect.",
            mining::hex(&directory)
        );
        self.submit_batch(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ferry_cooperation_ranks_eligible_collectors_deterministically() {
        let clean = Rating {
            clean: true,
            ..Rating::default()
        };
        let more = priority(64, 3, clean, 0, 7);
        assert!(more > priority(64, 2, clean, 0, 1));
        assert!(more > priority(64, 3, clean, 0, 8));
        assert!(more > priority(63, 4, clean, 0, 1));
        assert!(more > priority(64, 4, Rating::default(), 0, 1));
    }

    #[test]
    fn ferry_budget_reserves_a_final_signature_across_all_peers() {
        for limit in 1..=3 {
            assert!(!may_sign(0, limit, false, false));
            assert!(may_sign(0, limit, true, false));
            assert!(!may_sign(1, limit, true, false));
        }
        assert!(!may_sign(0, 1, false, true));
        assert!(may_sign(0, 1, true, true));
        assert!(may_sign(0, 2, false, true));
        assert!(!may_sign(1, 1, true, true));
        assert!(!may_sign(1, 2, false, true));
        assert!(may_sign(1, 2, true, true));
        assert!(may_sign(1, 3, false, true));
        assert!(!may_sign(2, 3, false, true));
        assert!(may_sign(2, 3, true, true));
        assert!(!may_sign(3, 3, true, true));
    }

    #[test]
    fn ferry_scheduler_needs_one_collector_with_enough_distinct_seats() -> Result<()> {
        let strand = Strand::new(0)?;
        let ids = std::array::from_fn(|i| OutputId {
            height: 1,
            index: i as u32,
        });
        let mut candidates = Candidates::default();
        for i in 0..BATCH_SIZE {
            // Sixty-four reachable people split across two collectors.
            let peers = BTreeSet::from([(i % 2) as Peer]);
            candidates.add(strand, ([0; 32], [9; 32]), &ids, true, false, &peers);
            if i < 63 {
                candidates.add(
                    strand,
                    ([1; 32], [8; 32]),
                    &ids,
                    false,
                    false,
                    &BTreeSet::from([1, 2]),
                );
            }
            candidates.add(
                strand,
                ([2; 32], [7; 32]),
                &ids,
                false,
                false,
                &BTreeSet::from([1]),
            );
        }
        let eligible = candidates.ready_first();
        assert_eq!(eligible.len(), 2);
        assert_eq!((eligible[0].partition, eligible[0].present), ([2; 32], 64));
        assert_eq!((eligible[1].partition, eligible[1].present), ([1; 32], 63));
        Ok(())
    }

    #[test]
    fn ferry_companions_narrow_choices_and_complete_groups_go_first() -> Result<()> {
        let options = ["bob", "fee", "2", "with", "15", "1", "22", "2"];
        let (terms, pairs) = companion_terms(&options)?;
        assert_eq!(terms, &options[..3]);
        assert_eq!(pairs, &options[4..]);
        assert!(companion_terms(&["with"]).is_err());
        let strand = Strand::new(0)?;
        let mut candidates = Candidates::default();
        for (i, present, signals) in [(0, 63, 8), (1, 64, 0), (2, 64, 1), (3, 62, 12), (4, 64, 1)] {
            let ids = std::array::from_fn(|n| OutputId {
                height: 1,
                index: n as u32 + i as u32,
            });
            let key = [i; 32];
            let directory = [10 - i; 32];
            candidates.0.insert(
                (strand, key, directory),
                Group {
                    ids,
                    strand,
                    partition: key,
                    directory,
                    present,
                    reports: BTreeMap::new(),
                    signals,
                    primary: i == 1,
                },
            );
        }
        let groups = candidates.ready_first();
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].partition, [1; 32]);
        assert_eq!(groups[1].partition, [4; 32]);
        assert_eq!(groups[2].partition, [2; 32]);
        let requested = [groups[0].ids[0], groups[0].ids[63]];
        assert!(includes(&groups[0].ids, &requested));
        assert!(!includes(&groups[1].ids, &requested));
        assert!(includes(&groups[1].ids, &[]));
        Ok(())
    }
}

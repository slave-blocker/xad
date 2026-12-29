//! The master before a seed freezes registration eligibility. Consensus
//! checks the common construction. Availability and signatures stay local.
mod certificate;
use super::Ledger;
use crate::codec::Encode;
use crate::crypto::hash;
use crate::protocol::{OutputId, RETAIN, previous_period};
use crate::transaction::{BATCH_SIZE, FerryRoster, FerrySeat, FerryState};
use crate::{Error, Hash, Result, require};
pub use certificate::FerryCertificate;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const FERRY_ROUND_BLOCKS: u64 = 4;
/// Each partition assigns a seat at most once. Wallets decide
/// how many different assignments they are willing to sign.
pub const FERRY_CHOICES: usize = 3;
// At most twelve candidate rosters can conflict in one component. This
// keeps exact wallet scheduling bounded independently of the queue size.
pub const FERRY_GROUPS_PER_BUCKET: usize = 4;
const _: () = assert!(RETAIN % FERRY_ROUND_BLOCKS == 0);

/// Derived from the current branch, including pruned blocks. Both heights
/// are in one spending period, so neither comparison crosses a label wrap.
#[derive(Clone, Copy)]
pub(super) struct Registration {
    height: u64,
    redeemed: Option<u64>,
}

impl Registration {
    pub(super) fn state(&self) -> FerryState {
        if self.redeemed.is_some() {
            FerryState::Redeemed
        } else {
            FerryState::Registered
        }
    }

    fn active_at(&self, snapshot: u64) -> bool {
        self.height <= snapshot && self.redeemed.is_none_or(|h| h > snapshot)
    }
}

pub(super) fn record_changes(
    seats: &mut BTreeMap<OutputId, Registration>,
    height: u64,
    changes: impl IntoIterator<Item = (OutputId, FerryState)>,
) {
    for (id, state) in changes {
        match state {
            FerryState::Registered => {
                seats.insert(
                    id,
                    Registration {
                        height,
                        redeemed: None,
                    },
                );
            }
            FerryState::Redeemed => {
                seats.get_mut(&id).expect("validated ferry seat").redeemed = Some(height);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    group: Hash,
    output: OutputId,
    registered: u64,
}

/// Rounds are local to a single spending period. Its last master closes
/// the period, including when height labels return to the start of the loop.
fn seed_height(height: u64) -> Option<u64> {
    let offset = height % RETAIN;
    if offset < 2 {
        return None;
    }
    Some(height - (offset - 2) % FERRY_ROUND_BLOCKS)
}

pub(super) fn starts_round(height: u64) -> bool {
    height.is_multiple_of(RETAIN) || seed_height(height) == Some(height)
}

/// Bounded, deterministic partitions of the same confirmed snapshot.
/// A group can still be unavailable if a seat was redeemed after the snapshot.
pub struct FerryRound {
    id: Hash,
    seed: u64,
    covered: usize,
    partitions: [Partition; FERRY_CHOICES],
}

#[derive(Default)]
struct Partition {
    id: Hash,
    groups: Vec<[OutputId; BATCH_SIZE]>,
    // At most one overlapping roster per compatible category. Each is also
    // a regular group in another partition, so it costs no fourth signature.
    overflow: Vec<[OutputId; BATCH_SIZE]>,
    positions: BTreeMap<OutputId, usize>,
    // The sealed old receipts are fixed throughout this partition. Never
    // cache whether any of them has since been redeemed.
    rosters: Vec<OnceLock<FerryRoster>>,
}

impl FerryRound {
    pub fn id(&self) -> Hash {
        self.id
    }

    pub fn snapshot_height(&self) -> u64 {
        self.seed - 1
    }

    pub fn seed_height(&self) -> u64 {
        self.seed
    }

    /// Capacity of one disjoint partition, not the sum of alternatives.
    pub fn group_count(&self) -> usize {
        self.partitions[0].groups.len()
    }

    pub fn covered_seats(&self) -> usize {
        self.covered
    }

    pub fn minimum_ferries(&self) -> usize {
        self.group_count() + self.partitions[0].overflow.len()
    }

    /// Full primary rosters plus one alternative per nonempty remainder.
    /// Overlap here offers a choice of signatures, never a second spend.
    pub fn cover(&self) -> impl Iterator<Item = &[OutputId; BATCH_SIZE]> {
        self.partitions[0].cover()
    }

    pub fn assignment(&self, id: OutputId) -> Option<&[OutputId; BATCH_SIZE]> {
        self.partitions[0].assignment(id)
    }

    /// The signed partition ID prevents legitimate backups from being
    /// mistaken for two conflicting proposals in the same partition.
    pub fn choices(&self, id: OutputId) -> impl Iterator<Item = (Hash, &[OutputId; BATCH_SIZE])> {
        self.partitions
            .iter()
            .enumerate()
            .filter_map(move |(i, part)| {
                let ids = part.assignment(id)?;
                // Exactly 64 compatible seats always give the same list.
                if self.partitions[..i]
                    .iter()
                    .any(|earlier| earlier.assignment(id) == Some(ids))
                {
                    return None;
                }
                Some((part.id, ids))
            })
    }

    pub fn contains_partition(&self, partition: Hash) -> bool {
        self.partitions.iter().any(|p| p.id == partition)
    }

    fn from_ledger(chain: &Ledger, seed: u64) -> Result<Self> {
        let snapshot = chain
            .block_id(seed - 1)
            .ok_or(Error("missing ferry snapshot"))?;
        let seed_block = chain.block_id(seed).ok_or(Error("missing ferry seed"))?;
        let id = hash(
            b"ferry/round/v3",
            &[
                &chain.strand().bytes(),
                &chain.period_anchor(),
                &snapshot,
                &seed_block,
            ],
        );
        // A redemption after the snapshot disables the affected roster
        // without changing anyone else's assignment within the round.
        let mut candidates = Vec::new();
        for (&output, registration) in &chain.seats {
            if !registration.active_at(seed - 1) {
                continue;
            }
            let seat = FerrySeat::for_output(chain, output)?;
            candidates.push(Candidate {
                group: seat.group(),
                output,
                registered: registration.height,
            });
        }
        Ok(Self::partition(id, seed, candidates))
    }

    fn partition(salt: Hash, seed: u64, candidates: Vec<Candidate>) -> Self {
        let mut categories = BTreeMap::<Hash, Vec<_>>::new();
        for Candidate {
            group,
            output,
            registered,
        } in candidates
        {
            let order = hash(b"ferry/shuffle/v2", &[&salt, &group, &output.bytes()]);
            categories
                .entry(group)
                .or_default()
                .push((registered, order, output));
        }
        let mut covered = 0;
        let mut partitions = [
            Partition::default(),
            Partition::default(),
            Partition::default(),
        ];
        for (group, mut seats) in categories {
            if seats.len() < BATCH_SIZE {
                continue;
            }
            covered += seats.len();
            seats.sort_unstable();
            let ids = seats.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>();
            let scope = hash(b"ferry/category/v1", &[&salt, &group]);
            Self::category(&mut partitions, scope, &ids);
        }
        // Commit all alternatives. A nonce can never change a seat, the
        // minimum number of rosters, or which inputs share a ring.
        let mut id = hash(
            b"ferry/cover/v1",
            &[&salt, &seed.to_le_bytes(), &(covered as u64).to_le_bytes()],
        );
        for part in &partitions {
            id = part.commit(id);
        }
        for (index, part) in partitions.iter_mut().enumerate() {
            part.id = if index == 0 {
                id
            } else {
                hash(b"ferry/alternative/v2", &[&id, &[index as u8]])
            };
        }
        Self {
            id,
            seed,
            covered,
            partitions,
        }
    }

    fn category(parts: &mut [Partition; FERRY_CHOICES], scope: Hash, ids: &[OutputId]) {
        let [primary, first, second] = parts;
        let tail = primary.append(ids);
        // Shuffle whole primary groups between buckets without disturbing
        // age priority. Only one bucket receives the category's remainder.
        let mut rows = ids.chunks_exact(BATCH_SIZE).collect::<Vec<_>>();
        rows.sort_by_cached_key(|row| hash(b"ferry/bucket/v1", &[&scope, &row[0].bytes()]));
        let buckets = rows.len().div_ceil(FERRY_GROUPS_PER_BUCKET);
        let mut rows = rows.as_slice();
        for left in (1..=buckets).rev() {
            let (now, rest) = rows.split_at(rows.len().div_ceil(left));
            rows = rest;
            let spare = if left == buckets { tail } else { &[] };
            let mut members = now.concat();
            members.extend_from_slice(spare);
            let spare = spare.iter().copied().collect::<BTreeSet<_>>();
            members.sort_by_cached_key(|id| {
                (
                    !spare.contains(id),
                    hash(b"ferry/backup/1", &[&scope, &id.bytes()]),
                )
            });
            let bridge = first.groups.len();
            let remaining = first
                .append(&members)
                .iter()
                .copied()
                .collect::<BTreeSet<_>>();
            // Put the first backup's remainder first. Put its first group
            // last, so that one group also covers the second backup's tail.
            let join = first.groups[bridge];
            members.sort_by_cached_key(|id| {
                (
                    !remaining.contains(id),
                    !remaining.is_empty() && join.binary_search(id).is_ok(),
                    hash(b"ferry/backup/2", &[&scope, &id.bytes()]),
                )
            });
            let other = second.groups.len();
            second.append(&members);
            if !remaining.is_empty() {
                primary.overflow.push(join);
                first.overflow.push(second.groups[other]);
                second.overflow.push(join);
            }
        }
    }
}

impl Partition {
    fn assignment(&self, id: OutputId) -> Option<&[OutputId; BATCH_SIZE]> {
        self.groups.get(*self.positions.get(&id)?)
    }

    fn append<'a>(&mut self, seats: &'a [OutputId]) -> &'a [OutputId] {
        let mut rows = seats.chunks_exact(BATCH_SIZE);
        for row in &mut rows {
            let mut ids: [OutputId; BATCH_SIZE] = row.try_into().expect("full ferry");
            ids.sort_unstable();
            for seat in ids {
                self.positions.insert(seat, self.groups.len());
            }
            self.groups.push(ids);
            self.rosters.push(OnceLock::new());
        }
        rows.remainder()
    }

    fn cover(&self) -> impl Iterator<Item = &[OutputId; BATCH_SIZE]> {
        self.groups.iter().chain(&self.overflow)
    }

    fn commit(&self, prior: Hash) -> Hash {
        let mut root = hash(
            b"ferry/partition/v1",
            &[
                &prior,
                &(self.groups.len() as u64).to_le_bytes(),
                &(self.overflow.len() as u64).to_le_bytes(),
            ],
        );
        let mut row = Vec::with_capacity(12 * BATCH_SIZE);
        for group in self.cover() {
            row.clear();
            for id in group {
                id.encode(&mut row);
            }
            root = hash(b"ferry/roster/v1", &[&root, &row]);
        }
        root
    }
}

impl Ledger {
    /// Unredeemed seats and their original confirmation heights.
    pub fn ferry_registrations(&self) -> impl Iterator<Item = (OutputId, u64)> + '_ {
        self.seats.iter().filter_map(|(&id, registration)| {
            registration
                .redeemed
                .is_none()
                .then_some((id, registration.height))
        })
    }

    pub fn ferry_round(&self) -> Result<Option<&FerryRound>> {
        let Some(seed) = seed_height(self.height()) else {
            return Ok(None);
        };
        let round = self
            .ferry_round
            .get_or_init(|| FerryRound::from_ledger(self, seed).map(std::sync::Arc::new));
        match round {
            Ok(round) => Ok(Some(round.as_ref())),
            Err(error) => Err(*error),
        }
    }

    /// New registrations need a following seed and at least one later
    /// settlement master. Existing assignments can still settle at the cutoff.
    pub fn last_ferry_snapshot(&self) -> u64 {
        previous_period(self.next_height()) + RETAIN - 3
    }

    pub fn can_register_for_matching(&self) -> bool {
        self.next_height() <= self.last_ferry_snapshot()
    }

    pub fn matched_ferry(&self, id: OutputId) -> Result<Option<FerryRoster>> {
        let Some(round) = self.ferry_round()? else {
            return Ok(None);
        };
        // Match the first proposal choice even when the primary list
        // left this seat for a backup. Never silently switch a spent list.
        let Some((partition, _)) = round.choices(id).next() else {
            return Ok(None);
        };
        self.ferry_candidate(id, partition)
    }

    pub fn ferry_candidate(&self, id: OutputId, partition: Hash) -> Result<Option<FerryRoster>> {
        Ok(self.current_roster(id, partition)?.cloned())
    }

    /// Validate the complete candidate once for all participants and check
    /// live registrations at each lookup. Rewind discards the round cache.
    pub fn ferry_directory(&self, id: OutputId, partition: Hash) -> Result<Option<Hash>> {
        Ok(self
            .current_roster(id, partition)?
            .map(FerryRoster::directory))
    }

    fn current_roster(&self, id: OutputId, partition: Hash) -> Result<Option<&FerryRoster>> {
        let Some(round) = self.ferry_round()? else {
            return Ok(None);
        };
        self.roster_at(round, id, partition)
    }

    fn roster_at<'a>(
        &self,
        round: &'a FerryRound,
        id: OutputId,
        partition: Hash,
    ) -> Result<Option<&'a FerryRoster>> {
        let Some((_, ids)) = round.choices(id).find(|(key, _)| *key == partition) else {
            return Ok(None);
        };
        if !ids.iter().all(|&seat| self.ferry_registered(seat)) {
            return Ok(None);
        }
        let part = round
            .partitions
            .iter()
            .find(|p| p.id == partition)
            .ok_or(Error("unknown ferry partition"))?;
        let slot = &part.rosters[part.positions[&id]];
        if let Some(roster) = slot.get() {
            return Ok(Some(roster));
        }
        let seats = ids
            .iter()
            .map(|&id| FerrySeat::for_output(self, id))
            .collect::<Result<Vec<_>>>()?;
        let roster = FerryRoster::assemble_with(self, seats, round.id())?;
        Ok(Some(slot.get_or_init(|| roster)))
    }

    pub(crate) fn check_assignment(
        &self,
        id: OutputId,
        roster: &FerryRoster,
    ) -> Result<FerryCertificate> {
        let round = self
            .ferry_round()?
            .ok_or(Error("waiting for a matched ferry"))?;
        round
            .choices(id)
            .find(|(_, ids)| {
                ids.iter()
                    .copied()
                    .eq(roster.seats().iter().map(FerrySeat::output))
            })
            .and_then(|(key, _)| round.certificate(key))
            .ok_or(Error("proposal differs from the matched ferry"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{LOOP_START, MAX_HEIGHT};

    fn receipts(count: u32) -> Vec<Candidate> {
        (0..count)
            .map(|index| Candidate {
                group: [9; 32],
                output: OutputId { height: 1, index },
                registered: RETAIN + 1,
            })
            .collect()
    }

    #[test]
    fn ferry_matching_is_disjoint_and_independent_of_arrival_order() {
        let mut candidates = receipts(176);
        candidates.extend(receipts(48).into_iter().map(|mut seat| {
            seat.group = [8; 32];
            seat.output.index += 200;
            seat
        }));
        let a = FerryRound::partition([1; 32], RETAIN + 2, candidates.clone());
        candidates.reverse();
        let b = FerryRound::partition([1; 32], RETAIN + 2, candidates.clone());
        for (first, second) in a.partitions.iter().zip(&b.partitions) {
            assert_eq!(first.groups, second.groups);
            assert_eq!(first.positions.len(), 128);
        }
        assert_eq!(a.group_count(), 2);
        for group in &a.partitions[0].groups {
            for &id in group {
                assert!(id.index < 176);
                assert_eq!(a.assignment(id), Some(group));
            }
        }
        let next = FerryRound::partition([2; 32], RETAIN + 6, candidates);
        assert_ne!(a.partitions[0].groups, next.partitions[0].groups);
        assert!(
            next.partitions[0]
                .positions
                .keys()
                .any(|id| a.assignment(*id).is_none())
        );
        assert_eq!(
            FerryRound::partition([3; 32], 2, receipts(63)).group_count(),
            0
        );
    }

    #[test]
    fn ferry_primary_orders_by_confirmation_and_backups_cover_the_remainder() {
        for count in [64, 65, 98, 127, 128, 129, 191, 10_000] {
            let mut candidates = receipts(count);
            // The lowest output ID registered last.
            for seat in &mut candidates {
                seat.registered = RETAIN + u64::from(count - seat.output.index);
            }
            let round = FerryRound::partition([9; 32], RETAIN + 10_002, candidates.clone());
            assert_eq!(round.group_count(), count as usize / BATCH_SIZE);
            for (rank, seat) in candidates.iter().rev().enumerate() {
                let expected = rank / BATCH_SIZE;
                let primary = round.partitions[0].positions.get(&seat.output).copied();
                assert_eq!(
                    primary,
                    (expected < round.group_count()).then_some(expected)
                );
                assert!(primary.is_some() || round.partitions[1].assignment(seat.output).is_some());
                assert!(round.choices(seat.output).next().is_some());
            }
        }
    }

    #[test]
    fn ferry_covers_are_minimal_for_every_remainder_and_bounded_per_bucket() {
        for count in (64..128).chain([
            128, 129, 191, 192, 255, 256, 257, 319, 320, 511, 512, 777, 10_000,
        ]) {
            let candidates = receipts(count);
            let expected = candidates.iter().map(|c| c.output).collect::<BTreeSet<_>>();
            let n = count as usize;
            let round = FerryRound::partition([2; 32], RETAIN + 2, candidates);
            assert_eq!(round.covered_seats(), n);
            assert_eq!(round.minimum_ferries(), n.div_ceil(BATCH_SIZE));
            for part in &round.partitions {
                let covered = part.cover().flatten().copied().collect::<BTreeSet<_>>();
                assert_eq!(covered, expected);
                assert_eq!(part.cover().count(), n.div_ceil(BATCH_SIZE));
                assert_eq!(part.positions.len(), n / BATCH_SIZE * BATCH_SIZE);
                for roster in part.cover() {
                    assert!(roster.windows(2).all(|p| p[0] < p[1]));
                    assert!(round.choices(roster[0]).any(|(_, ids)| roster == ids));
                }
                let cert = round.certificate(part.id).unwrap();
                assert_eq!(
                    (cert.covered, cert.ferries),
                    (n as u64, n.div_ceil(BATCH_SIZE) as u64)
                );
            }
            // Follow every overlap, including overflow assignments. The
            // scheduling bound must still hold for a very large category.
            let mut unseen = expected;
            while let Some(start) = unseen.pop_first() {
                let mut todo = vec![start];
                let mut seen = BTreeSet::new();
                while let Some(seat) = todo.pop() {
                    for (partition, ids) in round.choices(seat) {
                        if seen.insert((partition, ids[0])) {
                            todo.extend(ids.iter().copied().filter(|id| unseen.remove(id)));
                        }
                    }
                }
                assert!(seen.len() <= FERRY_CHOICES * FERRY_GROUPS_PER_BUCKET);
            }
        }
    }

    #[test]
    fn ferry_minima_are_per_category_and_ignore_incomplete_categories() {
        let mut input = Vec::new();
        for (group, count) in [(1, 65), (2, 65), (3, 63)] {
            input.extend(receipts(count).into_iter().map(|mut c| {
                c.group = [group; 32];
                c.output.height = u64::from(group);
                c
            }));
        }
        let round = FerryRound::partition([0; 32], RETAIN + 2, input.clone());
        assert_eq!(
            (
                round.covered_seats(),
                round.minimum_ferries(),
                round.group_count()
            ),
            (130, 4, 2)
        );
        assert!(round.cover().all(|ids| {
            ids.iter()
                .all(|id| id.height == ids[0].height && id.height != 3)
        }));
        input.reverse();
        assert_eq!(
            FerryRound::partition([0; 32], RETAIN + 2, input.clone()).id(),
            round.id()
        );
        assert_ne!(
            FerryRound::partition([1; 32], RETAIN + 2, input.clone()).id(),
            round.id()
        );
        assert_ne!(
            FerryRound::partition([0; 32], RETAIN + 6, input).id(),
            round.id()
        );
        let short = FerryRound::partition([0; 32], RETAIN + 2, receipts(63));
        assert_eq!((short.covered_seats(), short.minimum_ferries()), (0, 0));
        assert_eq!(short.certificate(short.id()), None);
    }

    #[test]
    fn ferry_alternatives_can_fill_a_group_when_both_primary_groups_are_short() {
        let seats = receipts(128);
        let round = FerryRound::partition([2; 32], RETAIN + 2, seats.clone());
        let primary = &round.partitions[0].groups;
        assert_eq!(round.group_count(), 2);
        let id = seats[0].output;
        let choices = round.choices(id).collect::<Vec<_>>();
        assert_eq!(choices.len(), FERRY_CHOICES);
        assert_eq!(choices[0].0, round.id());
        let backup = choices[1].1;
        // Two offline passengers, one from each primary group, neither
        // assigned to this particular backup.
        for group in primary {
            let absent = group.iter().find(|seat| !backup.contains(seat)).unwrap();
            assert!(!backup.contains(absent));
        }
        for &seat in backup {
            assert!(round.choices(seat).any(|c| c == choices[1]));
        }
        let only = FerryRound::partition([2; 32], RETAIN + 2, receipts(64));
        assert_eq!(only.choices(id).count(), 1);
    }

    #[test]
    fn ferry_registration_leaves_a_seed_and_time_to_settle() -> Result<()> {
        let mut chain = Ledger::new(crate::protocol::Strand::new(0)?);
        for base in [0, RETAIN, LOOP_START, MAX_HEIGHT - RETAIN] {
            chain.height = base + RETAIN - 4;
            assert_eq!(chain.last_ferry_snapshot(), chain.next_height());
            assert!(chain.can_register_for_matching());
            chain.height += 1;
            assert!(!chain.can_register_for_matching());
            assert_eq!(seed_height(chain.height + 1), Some(chain.height + 1));
        }
        Ok(())
    }

    #[test]
    fn ferry_rounds_keep_a_future_seed_and_reset_at_each_cut() {
        for h in [0, RETAIN, LOOP_START, MAX_HEIGHT - RETAIN] {
            assert_eq!(seed_height(h), None);
            assert_eq!(seed_height(h + 1), None);
            for k in 2..6 {
                assert_eq!(seed_height(h + k), Some(h + 2));
            }
            assert_eq!(seed_height(h + 6), Some(h + 6));
            assert_eq!(seed_height(h + RETAIN - 1), Some(h + RETAIN - 2));
            assert_eq!(seed_height(h + RETAIN), None);
        }
        let a = OutputId {
            height: 1,
            index: 0,
        };
        let b = OutputId {
            height: 1,
            index: 1,
        };
        let c = OutputId {
            height: 1,
            index: 2,
        };
        let mut at_tip = BTreeMap::new();
        record_changes(&mut at_tip, RETAIN + 1, [(a, FerryState::Registered)]);
        record_changes(
            &mut at_tip,
            RETAIN + 2,
            [(b, FerryState::Registered), (c, FerryState::Registered)],
        );
        record_changes(
            &mut at_tip,
            RETAIN + 3,
            [(a, FerryState::Redeemed), (b, FerryState::Redeemed)],
        );
        let seats_at = |height| {
            at_tip
                .iter()
                .filter_map(|(&id, seat)| seat.active_at(height).then_some(id))
                .collect::<Vec<_>>()
        };
        assert_eq!(seats_at(RETAIN + 1), [a]);
        assert_eq!(seats_at(RETAIN + 2), [a, b, c]);
        assert_eq!(seats_at(RETAIN + 3), [c]);
    }
}

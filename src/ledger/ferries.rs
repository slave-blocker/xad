//! Wallet policy only. The last confirmed master before a seed freezes
//! eligibility. Later registrations and local queue order cannot affect it.
use super::Ledger;
use crate::codec::Encode;
use crate::crypto::hash;
use crate::protocol::{OutputId, RETAIN, previous_period};
use crate::transaction::{BATCH_SIZE, FerryRoster, FerrySeat, FerryState};
use crate::{Error, Hash, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const FERRY_ROUND_BLOCKS: u64 = 4;
/// Each partition assigns a seat at most once. Wallets decide
/// how many different assignments they are willing to sign.
pub const FERRY_CHOICES: usize = 3;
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
    partitions: [Partition; FERRY_CHOICES],
}

#[derive(Default)]
struct Partition {
    id: Hash,
    groups: Vec<[OutputId; BATCH_SIZE]>,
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
            b"ferry/round/v2",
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

    fn partition(id: Hash, seed: u64, candidates: Vec<Candidate>) -> Self {
        let mut waiting = BTreeSet::new();
        let partitions = std::array::from_fn(|index| {
            let key = if index == 0 {
                id
            } else {
                hash(b"ferry/alternative/v1", &[&id, &[index as u8]])
            };
            Partition::new(key, index == 0, &candidates, &mut waiting)
        });
        Self {
            id,
            seed,
            partitions,
        }
    }
}

impl Partition {
    fn assignment(&self, id: OutputId) -> Option<&[OutputId; BATCH_SIZE]> {
        self.groups.get(*self.positions.get(&id)?)
    }

    fn new(
        id: Hash,
        primary: bool,
        candidates: &[Candidate],
        waiting: &mut BTreeSet<OutputId>,
    ) -> Self {
        let mut categories = BTreeMap::<Hash, Vec<_>>::new();
        for &Candidate {
            group,
            output,
            registered,
        } in candidates
        {
            // Oldest confirmations first. Backups give the previous
            // remainder a place, then fill up from a fresh shuffle.
            let priority = if primary {
                registered
            } else {
                u64::from(!waiting.contains(&output))
            };
            let order = hash(b"ferry/shuffle/v1", &[&id, &group, &output.bytes()]);
            categories
                .entry(group)
                .or_default()
                .push((priority, order, output));
        }
        waiting.clear();
        let mut groups = Vec::new();
        let mut positions = BTreeMap::new();
        for mut seats in categories.into_values() {
            seats.sort_unstable();
            let mut rows = seats.chunks_exact(BATCH_SIZE);
            for row in &mut rows {
                let mut ids = std::array::from_fn(|i| row[i].2);
                ids.sort_unstable();
                for seat in ids {
                    positions.insert(seat, groups.len());
                }
                groups.push(ids);
            }
            waiting.extend(rows.remainder().iter().map(|seat| seat.2));
        }
        Self {
            id,
            rosters: (0..groups.len()).map(|_| OnceLock::new()).collect(),
            groups,
            positions,
        }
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
        let roster = FerryRoster::assemble(self, seats)?;
        Ok(Some(slot.get_or_init(|| roster)))
    }

    pub(crate) fn check_assignment(&self, id: OutputId, roster: &FerryRoster) -> Result<Hash> {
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
            .map(|(key, _)| key)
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

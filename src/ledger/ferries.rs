//! Wallet policy only. The last confirmed master before a seed freezes
//! eligibility. Later registrations and local queue order cannot affect it.
use super::Ledger;
use crate::codec::Encode;
use crate::crypto::hash;
use crate::protocol::{OutputId, RETAIN, previous_period};
use crate::transaction::{BATCH_SIZE, FerryRoster, FerrySeat, FerryState};
use crate::{Error, Hash, RING_SIZE, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const FERRY_ROUND_BLOCKS: u64 = 4;
/// Each independent shuffle assigns a seat at most once. Wallets decide
/// how many different assignments they are willing to sign.
pub const FERRY_CHOICES: usize = 3;
const PER_MONTH: usize = BATCH_SIZE / RING_SIZE;
const _: () = assert!(RETAIN % FERRY_ROUND_BLOCKS == 0 && PER_MONTH == 4);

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
                // With exactly four seats in each month all shuffles agree.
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
            b"ferry/round/v1",
            &[
                &chain.strand().bytes(),
                &chain.period_anchor(),
                &snapshot,
                &seed_block,
            ],
        );
        let mut seats = chain.ferry_seats().collect::<BTreeSet<_>>();
        // Undo at most four masters, newest first. Even a redemption after
        // the seed must leave every other snapshot assignment in place.
        for entry in chain
            .entries
            .iter()
            .rev()
            .take((chain.height() - seed + 1) as usize)
        {
            undo(&mut seats, entry.block.ferry_changes());
        }
        let mut candidates = Vec::with_capacity(seats.len());
        for output in seats {
            let seat = FerrySeat::for_output(chain, output)?;
            candidates.push((seat.group(), output));
        }
        Ok(Self::partition(id, seed, candidates))
    }

    fn partition(id: Hash, seed: u64, candidates: Vec<(Hash, OutputId)>) -> Self {
        let partitions = std::array::from_fn(|index| {
            let key = if index == 0 {
                id
            } else {
                hash(b"ferry/alternative/v1", &[&id, &[index as u8]])
            };
            Partition::new(key, &candidates)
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

    fn new(id: Hash, candidates: &[(Hash, OutputId)]) -> Self {
        type Months = [Vec<(Hash, OutputId)>; RING_SIZE];
        let mut categories = BTreeMap::<Hash, Months>::new();
        for &(group, output) in candidates {
            let month = output.month() as usize % RING_SIZE;
            let order = hash(b"ferry/shuffle/v1", &[&id, &group, &output.bytes()]);
            categories.entry(group).or_default()[month].push((order, output));
        }
        let mut groups = Vec::new();
        let mut positions = BTreeMap::new();
        for mut months in categories.into_values() {
            let count = months
                .iter()
                .map(|m| m.len() / PER_MONTH)
                .min()
                .unwrap_or(0);
            if count == 0 {
                continue;
            }
            for month in &mut months {
                // A public output ID breaks even an equal hash deterministically.
                month.sort_unstable();
            }
            for index in 0..count {
                let mut ids = std::array::from_fn(|i| {
                    months[i / PER_MONTH][index * PER_MONTH + i % PER_MONTH].1
                });
                ids.sort_unstable();
                for seat in ids {
                    positions.insert(seat, groups.len());
                }
                groups.push(ids);
            }
        }
        Self {
            id,
            rosters: (0..groups.len()).map(|_| OnceLock::new()).collect(),
            groups,
            positions,
        }
    }
}

fn undo(seats: &mut BTreeSet<OutputId>, changes: impl IntoIterator<Item = (OutputId, FerryState)>) {
    for (id, state) in changes {
        match state {
            FerryState::Registered => {
                seats.remove(&id);
            }
            FerryState::Redeemed => {
                seats.insert(id);
            }
        }
    }
}

impl Ledger {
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
        self.ferry_candidate(id, round.id())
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
    use crate::protocol::{BLOCKS_PER_MONTH, LOOP_START, MAX_HEIGHT};

    fn receipts(count: u32) -> Vec<(Hash, OutputId)> {
        (0..RING_SIZE as u64)
            .flat_map(|m| {
                (0..count).map(move |index| {
                    (
                        [9; 32],
                        OutputId {
                            height: 1 + m * BLOCKS_PER_MONTH,
                            index,
                        },
                    )
                })
            })
            .collect()
    }

    #[test]
    fn ferry_matching_is_disjoint_and_independent_of_arrival_order() {
        let mut candidates = receipts(11);
        candidates.extend(receipts(3).into_iter().map(|(_, mut id)| {
            id.index += 100;
            ([8; 32], id)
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
            for (i, &id) in group.iter().enumerate() {
                assert_eq!(id.month() as usize, i / PER_MONTH);
                assert!(id.index < 11);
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
        let mut missing = receipts(4);
        missing.pop();
        assert_eq!(FerryRound::partition([3; 32], 2, missing).group_count(), 0);
    }

    #[test]
    fn ferry_alternatives_can_fill_a_group_when_both_primary_groups_are_short() {
        let seats = receipts(8);
        let round = FerryRound::partition([2; 32], RETAIN + 2, seats.clone());
        let primary = &round.partitions[0].groups;
        assert_eq!(round.group_count(), 2);
        let id = seats[0].1;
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
        let only = FerryRound::partition([2; 32], RETAIN + 2, receipts(4));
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
        let mut at_tip = BTreeSet::from([c]);
        undo(
            &mut at_tip,
            [(a, FerryState::Redeemed), (b, FerryState::Redeemed)],
        );
        undo(
            &mut at_tip,
            [(b, FerryState::Registered), (c, FerryState::Registered)],
        );
        assert_eq!(at_tip, BTreeSet::from([a]));
    }
}

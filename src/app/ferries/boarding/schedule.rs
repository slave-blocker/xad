//! Pick a maximum set of immediately signable, disjoint ferries. The
//! hash-derived buckets bound the exact search even for a long queue.
use super::*;
use xad::ledger::{FERRY_CHOICES, FERRY_GROUPS_PER_BUCKET};

const LIMIT: usize = FERRY_CHOICES * FERRY_GROUPS_PER_BUCKET;
const _: () = assert!(LIMIT < u16::BITS as usize);

impl Console {
    pub(in crate::app::ferries) fn schedule_ferries(
        &self,
        candidates: Candidates,
    ) -> Result<Vec<Group>> {
        let slots = MAX_BATCHES.saturating_sub(self.renewals.len());
        if slots == 0 {
            return Ok(Vec::new());
        }
        let groups = candidates.ready_first();
        let mut complete = Vec::new();
        for (index, group) in groups.iter().enumerate() {
            let signatures = group
                .reports
                .iter()
                .filter(|&(_, &ready)| ready == BATCH_SIZE)
                .find_map(|(&peer, _)| {
                    let (_, signers, full) = self.eligible(group, peer)?;
                    // Already delivered rows fix the collector, otherwise
                    // every eligible collector needs the same signatures.
                    full.then_some(signers.len())
                });
            if let Some(cost) = signatures {
                complete.push((index, cost));
            }
        }
        let selected = select(&groups, &complete, slots)?;
        // Keep the remaining offers as fallbacks in case a selected
        // invitation fails verification. Boarding rechecks each offer.
        let (mut first, rest): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .enumerate()
            .partition(|(index, _)| selected.contains(index));
        first.extend(rest);
        Ok(first.into_iter().map(|(_, group)| group).collect())
    }
}

#[derive(Clone, Default)]
struct Schedule {
    groups: Vec<usize>,
    signatures: usize,
    primary: usize,
    signals: usize,
}

impl Schedule {
    fn score(&self) -> impl Ord {
        (
            self.groups.len(),
            Reverse(self.signatures),
            self.primary,
            self.signals,
        )
    }

    fn consider(&mut self, candidate: Self) {
        if candidate.score() > self.score() {
            *self = candidate;
        }
    }

    fn with(&self, other: &Self) -> Self {
        Self {
            groups: self.groups.iter().chain(&other.groups).copied().collect(),
            signatures: self.signatures + other.signatures,
            primary: self.primary + other.primary,
            signals: self.signals + other.signals,
        }
    }
}

fn select(groups: &[Group], complete: &[(usize, usize)], slots: usize) -> Result<BTreeSet<usize>> {
    let mut by_seat = BTreeMap::<SeatKey, Vec<usize>>::new();
    for &(i, _) in complete {
        let group = &groups[i];
        for &id in &group.ids {
            by_seat.entry((group.strand, id)).or_default().push(i);
        }
    }
    let mut remaining = complete.iter().copied().collect::<BTreeMap<_, _>>();
    let slots = slots.min(complete.len());
    // best[k] is the best schedule so far using at most k free batch slots.
    let mut best = vec![Schedule::default(); slots + 1];
    while let Some(first) = remaining.pop_first() {
        let mut component = vec![first];
        let mut next = 0;
        while next < component.len() {
            let group = &groups[component[next].0];
            for &id in &group.ids {
                for &other in &by_seat[&(group.strand, id)] {
                    if let Some(cost) = remaining.remove(&other) {
                        if component.len() == LIMIT {
                            return Err(Error("ferry schedule exceeds construction bound"));
                        }
                        component.push((other, cost));
                    }
                }
            }
            next += 1;
        }
        component.sort_unstable();
        let mut conflicts = [0u16; LIMIT];
        let mut owners = BTreeMap::<OutputId, u16>::new();
        for (pos, &(i, _)) in component.iter().enumerate() {
            for &id in &groups[i].ids {
                let mask = owners.entry(id).or_default();
                conflicts[pos] |= *mask;
                *mask |= 1 << pos;
            }
        }
        // At most 2^12 subsets. Every extra full group serves 64 more
        // seats. Then minimize new signatures, prefer primary assignments,
        // and finally honor more explicit companion requests.
        let mut options = vec![Schedule::default(); slots.min(component.len()) + 1];
        'subset: for mask in 1u16..(1 << component.len()) {
            let count = mask.count_ones() as usize;
            if count > slots {
                continue;
            }
            let mut candidate = Schedule::default();
            for (pos, &(index, cost)) in component.iter().enumerate() {
                if mask & (1 << pos) == 0 {
                    continue;
                }
                if conflicts[pos] & mask != 0 {
                    continue 'subset;
                }
                candidate.groups.push(index);
                candidate.signatures += cost;
                candidate.primary += usize::from(groups[index].primary);
                candidate.signals += groups[index].signals;
            }
            options[count].consider(candidate);
        }
        // Update in reverse so each independent component is used once.
        // Simply truncating a full schedule could waste signed rows.
        for room in (1..=slots).rev() {
            for option in options.iter().skip(1).take(room) {
                if !option.groups.is_empty() {
                    let combined = best[room - option.groups.len()].with(option);
                    best[room].consider(combined);
                }
            }
        }
    }
    Ok(best.swap_remove(slots).groups.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(base: u32, primary: bool) -> Group {
        Group {
            strand: Strand::new(0).unwrap(),
            partition: [base as u8; 32],
            ids: std::array::from_fn(|i| OutputId {
                height: 1,
                index: base + i as u32,
            }),
            primary,
            signals: 0,
            present: BATCH_SIZE,
            reports: BTreeMap::from([(0, BATCH_SIZE)]),
        }
    }

    #[test]
    fn two_disjoint_backups_beat_one_overlapping_primary() -> Result<()> {
        let groups = [group(32, true), group(0, false), group(64, false)];
        assert_eq!(
            select(&groups, &[(0, 1), (1, 64), (2, 64)], 2)?,
            BTreeSet::from([1, 2])
        );
        assert_eq!(
            select(&groups, &[(0, 64), (1, 12)], 2)?,
            BTreeSet::from([1])
        );
        assert_eq!(
            select(&groups, &[(0, 64), (1, 64)], 2)?,
            BTreeSet::from([0])
        );
        Ok(())
    }

    #[test]
    fn ferry_slots_limit_the_optimum_across_components() -> Result<()> {
        let groups = [
            group(32, true),
            group(0, false),
            group(64, false),
            group(128, true),
        ];
        let costs = [(0, 2), (1, 61), (2, 64), (3, 5)];
        assert!(select(&groups, &costs, 0)?.is_empty());
        assert_eq!(select(&groups, &costs, 1)?, BTreeSet::from([0]));
        assert_eq!(select(&groups, &costs, 2)?, BTreeSet::from([0, 3]));
        assert_eq!(select(&groups, &costs, 3)?, BTreeSet::from([1, 2, 3]));
        Ok(())
    }

    #[test]
    fn independent_components_and_strands_do_not_share_a_search_budget() -> Result<()> {
        let mut groups = (0..32).map(|i| group(i * 64, true)).collect::<Vec<_>>();
        let mut separate = group(0, false);
        separate.strand = Strand::new(1)?;
        groups.push(separate);
        let costs = (0..groups.len()).map(|i| (i, 64)).collect::<Vec<_>>();
        assert_eq!(select(&groups, &costs, groups.len())?.len(), groups.len());
        let crowded = (0..=LIMIT)
            .map(|i| group(i as u32, false))
            .collect::<Vec<_>>();
        assert!(select(&crowded, &costs[..crowded.len()], MAX_BATCHES).is_err());
        Ok(())
    }
}

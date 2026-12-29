//! Wallet-only ring selection. A local node supplies the strand's ordered
//! output index. Never disclose the real input to a remote sampler.
use crate::protocol::{
    OutputId, REWARD_AGE, References, SpendAges, TARGET_SECONDS, linear_height, monthly_rings,
    previous_period,
};
use crate::{Error, RING_SIZE, Result, require};
use rand::{Rng, seq::SliceRandom};
use rand_core::CryptoRngCore;
use rand_distr::{Distribution, Gamma};
use std::collections::{BTreeMap, BTreeSet};

/// The ordinary index includes spent outputs and excludes conditional
/// locks. Count only candidates in the requested period.
#[cfg(test)]
pub fn has_ring(index: impl Iterator<Item = OutputId>, start: u64, at: u64) -> bool {
    has_ring_with(index, start, at, SpendAges::default())
}

pub(crate) fn has_ring_with(
    index: impl Iterator<Item = OutputId>,
    start: u64,
    at: u64,
    locks: SpendAges,
) -> bool {
    let monthly = monthly_rings(start, at);
    let mut months = BTreeSet::new();
    index
        .filter(|id| previous_period(id.height) == start && id.eligible_with(at, locks))
        .filter(|id| !monthly || months.insert(id.month()))
        .nth(RING_SIZE - 1)
        .is_some()
}

/// Solo renewals draw from all mature ordinary outputs in the same old
/// period, including spent decoys. Prefer other rewards for a reward and
/// other payments for a payment. Neither category needs enough passengers.
pub(crate) fn renewal_ring<I: Iterator<Item = OutputId>>(
    index: impl Fn() -> I,
    real: OutputId,
    at: u64,
    ages: SpendAges,
    rng: &mut impl CryptoRngCore,
) -> Result<References> {
    require(
        real.eligible_with(at, ages),
        "expired or immature renewal receipt",
    )?;
    let start = previous_period(real.height);
    let reward = |id: OutputId| id.index < crate::protocol::FIRST_PAYMENT_INDEX;
    let mut ring = vec![real];
    for similar in [true, false] {
        let candidates = || {
            index()
                .take_while(|id| previous_period(id.height) == start)
                .filter(|&id| {
                    id != real
                        && (reward(id) == reward(real)) == similar
                        && id.eligible_with(at, ages)
                })
        };
        // Sample ranks first. This avoids copying a period of receipts
        // into the wallet or drawing random bytes for every historical slot.
        let count = candidates().count();
        let mut ranks =
            rand::seq::index::sample(rng, count, count.min(RING_SIZE - ring.len())).into_vec();
        ranks.sort_unstable();
        let mut ids = candidates();
        let mut next = 0;
        for rank in ranks {
            ring.push(ids.nth(rank - next).ok_or(Error("missing renewal decoy"))?);
            next = rank + 1;
        }
        if ring.len() == RING_SIZE {
            break;
        }
    }
    ring.sort_unstable();
    ring.try_into()
        .map_err(|_| Error("not enough eligible renewal decoys"))
}

/// Monero v0.18.5.5 gamma_picker, with the distribution built from local
/// output counts. Every entry is the cumulative number through that height.
struct GammaPicker {
    cumulative: Vec<usize>,
    mean_seconds: f64,
    ages: Gamma<f64>,
    locks: SpendAges,
}

impl GammaPicker {
    fn new(index: &[OutputId], boundary: u64, at: u64, locks: SpendAges) -> Result<Self> {
        // Use relative heights so a new period needs the same space as
        // the first one, even after many cuts. Index starts at this period.
        let age = at.saturating_sub(boundary);
        require(
            age > locks.youngest() && !monthly_rings(boundary, at),
            "outside startup",
        )?;
        let tip = at - 1;
        let blocks = (age - 1).min(365 * 86_400 / TARGET_SECONDS);
        let start = index.partition_point(|id| id.height <= tip - blocks);
        let recent = index.len() - start;
        require(recent != 0, "empty recent distribution")?;
        let mut cumulative = vec![0; (age - locks.youngest()) as usize];
        for id in index
            .iter()
            .take_while(|id| id.height <= at - locks.youngest())
        {
            cumulative[(id.height - boundary - 1) as usize] += 1;
        }
        let mut total = 0;
        for value in &mut cumulative {
            total += *value;
            *value = total;
        }
        require(total >= RING_SIZE, "not enough outputs")?;
        Ok(Self {
            cumulative,
            locks,
            mean_seconds: (TARGET_SECONDS * blocks) as f64 / recent as f64,
            ages: Gamma::new(19.28, 1.0 / 1.61).expect("positive gamma parameters"),
        })
    }

    fn count(&self) -> usize {
        *self.cumulative.last().expect("nonempty distribution")
    }

    fn pick(&self, rng: &mut impl CryptoRngCore) -> Option<usize> {
        let age = self.ages.sample(rng).exp();
        let lock = (self.locks.youngest() * TARGET_SECONDS) as f64;
        let seconds = if age > lock {
            age - lock
        } else {
            rng.gen_range(0..15 * TARGET_SECONDS) as f64
        };
        let offset = (seconds / self.mean_seconds) as usize;
        let rank = (self.count() - 1).checked_sub(offset)?;
        // Match wallet2's lower_bound on the cumulative output distribution.
        let block = self.cumulative.partition_point(|&n| n < rank);
        let first = if block == 0 {
            0
        } else {
            self.cumulative[block - 1]
        };
        let end = self.cumulative[block];
        (first < end).then(|| rng.gen_range(first..end))
    }
}

fn bootstrap(
    index: &[OutputId],
    picker: &GammaPicker,
    real: OutputId,
    at: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Vec<OutputId>> {
    // wallet2 enumerates a small population. For larger sets, preserve its
    // private pick order. A local index lets us stop at the 15th usable pick.
    let locks = picker.locks;
    let wanted = RING_SIZE * 3 / 2 + 1 + (REWARD_AGE - locks.youngest()) as usize;
    // Count mature entries, not the many recent, locked miner outputs.
    let mut early: Vec<_> = index[..picker.count()]
        .iter()
        .copied()
        .filter(|&id| id != real && id.eligible_with(at, locks))
        .take(wanted)
        .collect();
    if early.len() < wanted {
        early.shuffle(rng);
        early.truncate(RING_SIZE - 1);
        return Ok(early);
    }
    let mut seen = BTreeSet::from([real]);
    let mut available = Vec::with_capacity(RING_SIZE - 1);
    for _ in 0..32_768 {
        let Some(position) = picker.pick(rng) else {
            continue;
        };
        let id = index[position];
        if seen.insert(id) && id.eligible_with(at, locks) {
            available.push(id);
        }
        if available.len() == RING_SIZE - 1 {
            return Ok(available);
        }
    }
    Err(Error("retry decoy sampling"))
}

fn monthly(
    months: &BTreeMap<u64, Vec<OutputId>>,
    real: OutputId,
    rng: &mut impl CryptoRngCore,
) -> Result<Vec<OutputId>> {
    let mut groups: Vec<_> = months
        .iter()
        .filter_map(|(&month, ids)| (month != real.month()).then_some(ids))
        .collect();
    require(groups.len() >= RING_SIZE - 1, "too few populated months")?;
    groups.shuffle(rng);
    Ok(groups
        .iter()
        .take(RING_SIZE - 1)
        .map(|group| *group.choose(rng).expect("nonempty month"))
        .collect())
}

// Wallet-only transaction sanity checks from Monero v0.18.5.5. Index
// overlap and median age are evaluated across all inputs before signing.
fn sane(index: &[OutputId], rings: &[References]) -> bool {
    if index.len() < 10_000 {
        return true;
    }
    let positions: BTreeSet<_> = rings
        .iter()
        .flatten()
        .filter_map(|id| index.binary_search(id).ok())
        .collect();
    if positions.len() < rings.len() * RING_SIZE * 8 / 10 || positions.is_empty() {
        return false;
    }
    let ordered: Vec<_> = positions.into_iter().collect();
    let mid = ordered.len() / 2;
    let median = ordered[mid].midpoint(ordered[(ordered.len() - 1) / 2]);
    median >= index.len() * 6 / 10
}

// Ledger outputs arrive in chronological order. Within a single physical
// period their ordinary OutputId order is still the correct wire order.
fn position(id: OutputId, at: u64) -> (u64, u32) {
    (linear_height(id.height, at), id.index)
}

pub(crate) fn index_position(index: &[OutputId], id: OutputId, at: u64) -> usize {
    let target = position(id, at);
    index.partition_point(|&item| position(item, at) < target)
}

pub fn rings(
    index: &[OutputId],
    inputs: &[OutputId],
    at: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Vec<References>> {
    rings_with(index, inputs, at, SpendAges::default(), rng)
}

pub(crate) fn rings_with(
    index: &[OutputId],
    inputs: &[OutputId],
    at: u64,
    locks: SpendAges,
    rng: &mut impl CryptoRngCore,
) -> Result<Vec<References>> {
    require(locks.valid(), "invalid spend ages")?;
    let first = *inputs.first().ok_or(Error("missing input"))?;
    let oldest = index.first().ok_or(Error("empty output index"))?;
    let old_period = previous_period(oldest.height);
    let current = previous_period(at);
    require(
        oldest.height > 0
            && index
                .last()
                .is_some_and(|id| linear_height(id.height, at) < at),
        "invalid index height",
    )?;
    // At a repeated label the ledger can contain one of two preceding
    // periods. Never merge them, even if their linear coordinates agree.
    require(
        index.windows(2).all(|w| {
            let period = previous_period(w[1].height);
            (period == old_period || period == current) && position(w[0], at) < position(w[1], at)
        }),
        "invalid output order",
    )?;
    let boundary = previous_period(first.height);
    let start = index_position(
        index,
        OutputId {
            height: boundary + 1,
            index: 0,
        },
        at,
    );
    let end = start + index[start..].partition_point(|id| previous_period(id.height) == boundary);
    let index = &index[start..end];
    require(
        inputs
            .iter()
            .all(|id| index.binary_search(id).is_ok() && id.eligible_with(at, locks)),
        "input unavailable in the selected expiry period",
    )?;
    let gamma = (!monthly_rings(boundary, at))
        .then(|| GammaPicker::new(index, boundary, at, locks))
        .transpose()?;
    let mut months = BTreeMap::<u64, Vec<OutputId>>::new();
    if gamma.is_none() {
        for &id in index {
            if id.eligible_with(at, locks) {
                months.entry(id.month()).or_default().push(id);
            }
        }
    }
    for _ in 0..3 {
        let mut result = Vec::with_capacity(inputs.len());
        for &real in inputs {
            let mut ids = match &gamma {
                Some(picker) => bootstrap(index, picker, real, at, rng)?,
                None => monthly(&months, real, rng)?,
            };
            ids.push(real);
            ids.sort_unstable();
            let ring = ids
                .try_into()
                .map_err(|_| Error("not enough eligible decoys"))?;
            crate::protocol::validate_references_with(&ring, at, locks)?;
            result.push(ring);
        }
        if gamma.is_none() || sane(index, &result) {
            return Ok(result);
        }
    }
    Err(Error("startup ring distribution failed sanity check"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SPEND_AGE;
    use crate::protocol::{
        BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, HISTORY_LIMIT, LOOP_START, MAX_HEIGHT, RETAIN,
        advance, next_height, validate_references, validate_transaction_rings,
    };
    use rand_core::OsRng;

    fn months(start: u64) -> References {
        std::array::from_fn(|m| OutputId {
            height: start + 1 + m as u64 * BLOCKS_PER_MONTH,
            index: 0,
        })
    }

    fn startup(start: u64) -> References {
        std::array::from_fn(|i| OutputId {
            height: start + 1,
            index: FIRST_PAYMENT_INDEX + i as u32,
        })
    }

    #[test]
    fn public_renewal_uses_mature_old_decoys_even_on_a_quiet_strand() -> Result<()> {
        for start in [0, RETAIN, MAX_HEIGHT - RETAIN] {
            let at = next_height(start + RETAIN);
            let ages = SpendAges::default();
            let real = OutputId {
                height: start + 1,
                index: FIRST_PAYMENT_INDEX,
            };
            let mut candidates = months(start).to_vec();
            candidates.push(real);
            candidates.push(OutputId {
                height: start + RETAIN,
                ..real
            });
            candidates.sort_unstable();
            candidates.extend(startup(previous_period(at)));
            let ring = renewal_ring(|| candidates.iter().copied(), real, at, ages, &mut OsRng)?;
            assert!(ring.contains(&real));
            crate::protocol::validate_rings_with(
                [&ring],
                at,
                ages,
                crate::protocol::RingPolicy::Renewal,
            )?;
            let all = startup(start);
            assert_eq!(
                renewal_ring(|| all.into_iter(), real, at, ages, &mut OsRng)?,
                all
            );
            assert!(
                renewal_ring(
                    || all.into_iter().take(RING_SIZE - 1),
                    real,
                    at,
                    ages,
                    &mut OsRng
                )
                .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn monthly_rule_uses_the_source_period_and_first_mature_reward() {
        for start in [0, RETAIN, HISTORY_LIMIT, MAX_HEIGHT - RETAIN] {
            let ring = months(start);
            let at = ring.last().unwrap().height + REWARD_AGE;
            let same_month = startup(start);
            validate_references(&same_month, at - 1).unwrap();
            assert!(validate_references(&same_month, at).is_err());
            assert!(!has_ring(same_month.into_iter(), start, at));
            assert!(has_ring(ring.into_iter(), start, at));
            assert_eq!(rings(&ring, &[ring[2]], at, &mut OsRng).unwrap(), [ring]);
            assert!(validate_references(&ring, at - 1).is_err());
            let last = advance(start, HISTORY_LIMIT).unwrap();
            validate_references(&ring, last).unwrap();
            assert!(validate_references(&ring, next_height(last)).is_err());
        }
    }

    #[test]
    fn wrapped_index_keeps_exact_ids_and_restarts_gamma() {
        let old = months(MAX_HEIGHT - RETAIN);
        let earlier = months(LOOP_START - RETAIN);
        let current = startup(LOOP_START);
        let at = LOOP_START + 1 + SPEND_AGE;
        let index = [old, current].concat();
        assert_eq!(index_position(&index, current[0], at), RING_SIZE);
        assert_eq!(
            rings(&index, &[current[0]], at, &mut OsRng).unwrap(),
            [current]
        );
        assert_eq!(rings(&index, &[old[3]], at, &mut OsRng).unwrap(), [old]);
        assert!(rings(&index, &[earlier[3]], at, &mut OsRng).is_err());
        let mut mixed = index;
        mixed[3] = earlier[3];
        assert!(rings(&mixed, &[current[0]], at, &mut OsRng).is_err());
    }

    #[test]
    fn one_period_per_payment_including_its_decoys() {
        let old = months(RETAIN);
        let current = startup(HISTORY_LIMIT);
        let at = HISTORY_LIMIT + 1 + SPEND_AGE;
        let index = [old, current].concat();
        let choices = rings(&index, &[current[0], current[1]], at, &mut OsRng).unwrap();
        assert_eq!(choices, [current, current]);
        validate_transaction_rings(&choices, at).unwrap();
        assert_eq!(rings(&index, &[old[3]], at, &mut OsRng).unwrap(), [old]);
        assert!(rings(&index, &[old[3], current[0]], at, &mut OsRng).is_err());
        assert!(validate_transaction_rings([&old, &current], at).is_err());
        assert!(validate_transaction_rings([&current, &old], at).is_err());
        let mut mixed = old;
        mixed[RING_SIZE - 1] = current[0];
        assert!(validate_references(&mixed, at).is_err());
        assert!(!has_ring(
            index[..index.len() - 1].iter().copied(),
            HISTORY_LIMIT,
            at
        ));
    }

    #[test]
    fn gamma_distribution_restarts_at_the_new_period() {
        let index: Vec<_> = (1..=99)
            .map(|height| OutputId {
                height: HISTORY_LIMIT + height,
                index: FIRST_PAYMENT_INDEX,
            })
            .collect();
        let at = HISTORY_LIMIT + 100;
        let picker = GammaPicker::new(&index, HISTORY_LIMIT, at, SpendAges::default()).unwrap();
        assert_eq!(picker.count(), 90);
        assert_eq!(picker.cumulative.len(), 90);
        assert_eq!(picker.mean_seconds, TARGET_SECONDS as f64);
        let choice = rings(&index, &[index[0]], at, &mut OsRng).unwrap();
        assert!(choice[0].contains(&index[0]));
        validate_transaction_rings(&choice, at).unwrap();
    }
}

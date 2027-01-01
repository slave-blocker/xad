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
/// other payments for a payment. Fill any gaps from the other category.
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

#[cfg(all(test, xad_local_tests))]
include!("../tests/unit/select.rs");

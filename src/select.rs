//! Wallet-only ring selection. A local node supplies the strand's ordered
//! output index. Never disclose the real input to a remote sampler.
use crate::protocol::{
    OutputId, RETAIN, REWARD_AGE, References, SPEND_AGE, TARGET_SECONDS, validate_references,
};
use crate::{Error, RING_SIZE, Result, require};
use rand::{Rng, seq::SliceRandom};
use rand_core::CryptoRngCore;
use rand_distr::{Distribution, Gamma};
use std::collections::{BTreeMap, BTreeSet};

/// A mature output is still unusable if no legal ring can be assembled.
pub fn has_ring(index: impl Iterator<Item = OutputId>, at: u64) -> bool {
    let mut months = BTreeSet::new();
    index
        .filter(|id| id.eligible(at))
        .filter(|id| at <= RETAIN || months.insert(id.month()))
        .nth(RING_SIZE - 1)
        .is_some()
}

/// Monero v0.18.5.5 gamma_picker, with the distribution built from local
/// output counts. Every entry is the cumulative number through that height.
struct GammaPicker {
    cumulative: Vec<usize>,
    mean_seconds: f64,
    ages: Gamma<f64>,
}

impl GammaPicker {
    fn new(index: &[OutputId], at: u64) -> Result<Self> {
        let tip = at.checked_sub(1).ok_or(Error("bad selection height"))?;
        require(at > SPEND_AGE && at <= RETAIN, "outside bootstrap")?;
        let blocks = tip.min(365 * 86_400 / TARGET_SECONDS);
        let start = index.partition_point(|id| id.height <= tip - blocks);
        let recent = index.len() - start;
        require(recent != 0, "empty recent distribution")?;
        let mut cumulative = vec![0; (at - SPEND_AGE) as usize];
        for id in index.iter().take_while(|id| id.height <= at - SPEND_AGE) {
            cumulative[id.height as usize - 1] += 1;
        }
        let mut total = 0;
        for value in &mut cumulative {
            total += *value;
            *value = total;
        }
        require(total >= RING_SIZE, "not enough outputs")?;
        Ok(Self {
            cumulative,
            mean_seconds: (TARGET_SECONDS * blocks) as f64 / recent as f64,
            ages: Gamma::new(19.28, 1.0 / 1.61).expect("positive gamma parameters"),
        })
    }

    fn count(&self) -> usize {
        *self.cumulative.last().expect("nonempty distribution")
    }

    fn pick(&self, rng: &mut impl CryptoRngCore) -> Option<usize> {
        let age = self.ages.sample(rng).exp();
        let lock = (SPEND_AGE * TARGET_SECONDS) as f64;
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
    let wanted = RING_SIZE * 3 / 2 + 1 + (REWARD_AGE - SPEND_AGE) as usize;
    // Count mature entries, not the many recent, locked miner outputs.
    let mut early: Vec<_> = index[..picker.count()]
        .iter()
        .copied()
        .filter(|&id| id != real && id.eligible(at))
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
        if seen.insert(id) && id.eligible(at) {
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

pub fn rings(
    index: &[OutputId],
    inputs: &[OutputId],
    at: u64,
    rng: &mut impl CryptoRngCore,
) -> Result<Vec<References>> {
    require(
        index.windows(2).all(|w| w[0] < w[1]),
        "invalid output order",
    )?;
    require(
        index.first().is_some_and(|id| id.height > 0)
            && index.last().is_some_and(|id| id.height < at),
        "invalid index height",
    )?;
    require(
        !inputs.is_empty()
            && inputs
                .iter()
                .all(|id| index.binary_search(id).is_ok() && id.eligible(at)),
        "input unavailable",
    )?;
    let gamma = (at <= RETAIN)
        .then(|| GammaPicker::new(index, at))
        .transpose()?;
    let mut months = BTreeMap::<u64, Vec<OutputId>>::new();
    if gamma.is_none() {
        for &id in index {
            if id.eligible(at) {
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
            validate_references(&ring, at)?;
            result.push(ring);
        }
        if gamma.is_none() || sane(index, &result) {
            return Ok(result);
        }
    }
    Err(Error("bootstrap ring distribution failed sanity check"))
}

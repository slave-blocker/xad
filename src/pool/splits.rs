//! Two outputs from one payment share one limit. A renewal names a
//! ring of candidates. A slot in several rings can fund only one renewal.
use crate::amount::{CAPACITY, DecimalScale};
use crate::protocol::OutputId;
use crate::{Error, RING_SIZE, Result, require};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Source {
    pub first: OutputId,
    pub pair: bool,
    pub total: u64,
}

impl Source {
    pub fn single(id: OutputId, total: u64) -> Self {
        Self {
            first: id,
            pair: false,
            total,
        }
    }

    pub fn slot_limit(self) -> u64 {
        // Both credits must be positive before conversion.
        self.total.saturating_sub(u64::from(self.pair))
    }

    pub fn joint_limit(self, other: Self) -> u64 {
        if self.first == other.first {
            self.total
        } else {
            self.total + other.total
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Ceilings {
    slots: BTreeMap<OutputId, OutputId>,
    groups: BTreeMap<OutputId, (Source, usize)>,
    count: usize,
    minimum: u64,
    sum: u64,
}

impl Ceilings {
    // All candidate positions come from the parent, including those
    // authenticated by its retained boundary. No sender supplies a group.
    pub fn include(
        &mut self,
        ring: &[OutputId],
        fee: u64,
        proof_limit: Option<u64>,
        scale: DecimalScale,
        mut source: impl FnMut(OutputId) -> Option<Source>,
    ) -> Result<u64> {
        require(ring.len() == RING_SIZE, "missing renewal references")?;
        let mut largest = 0;
        for &id in ring {
            let item = source(id).ok_or(Error("missing renewal source"))?;
            require(
                item.total <= CAPACITY
                    && item.first.height == id.height
                    && (item.first == id
                        || (item.pair && item.first.index.checked_add(1) == Some(id.index))),
                "invalid renewal source",
            )?;
            largest = largest.max(item.slot_limit());
            let (prior, n) = self.groups.entry(item.first).or_insert((item, 0));
            require(*prior == item, "inconsistent payment split")?;
            match self.slots.insert(id, item.first) {
                Some(first) => require(first == item.first, "inconsistent payment origin")?,
                None => *n += 1,
            }
        }
        let limit = scale
            .ratio()
            .divide(largest)
            .0
            .min(proof_limit.unwrap_or(CAPACITY));
        require(limit > fee, "renewal cannot fund a positive output")?;
        self.minimum = self
            .minimum
            .checked_add(fee + 1)
            .ok_or(Error("renewal sum overflow"))?;
        self.sum = CAPACITY.min(self.sum + limit);
        self.count += 1;
        Ok(limit)
    }

    pub fn minimum(&self) -> u64 {
        self.minimum
    }

    /// The largest n increments bound any n distinct chosen positions.
    /// Taking one of a pair leaves at least one nominal atom for the other.
    /// Taking both cannot exceed the converted total, even after rounding.
    pub fn upper(&self, scale: DecimalScale) -> Result<u64> {
        require(
            self.count <= self.slots.len(),
            "too few distinct renewal sources",
        )?;
        let ratio = scale.ratio();
        let mut values = Vec::with_capacity(self.slots.len());
        for (src, eligible) in self.groups.values() {
            let one = ratio.divide(src.slot_limit()).0;
            values.push(one);
            if *eligible == 2 {
                let both = ratio.upper(src.total, 2).min(2 * one);
                values.push(both - one);
            }
        }
        let joint = shared_limit(&mut values, self.count);
        let high = self.sum.min(joint);
        require(self.minimum <= high, "impossible joint renewal limits")?;
        Ok(high)
    }
}

// Charge a common price for each input, plus every increment above it.
// Any price is safe. The first unused increment gives the tightest bound.
fn shared_limit(values: &mut [u64], count: usize) -> u64 {
    let price = if count < values.len() {
        *values.select_nth_unstable_by(count, |x, y| y.cmp(x)).1
    } else {
        0
    };
    let mut total = (count as u64).saturating_mul(price).min(CAPACITY);
    for &value in values.iter() {
        total = (total + value.saturating_sub(price)).min(CAPACITY);
    }
    total
}

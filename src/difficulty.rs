//! Monero-style timestamp window, trimming and lag, independently per strand.
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::TARGET_SECONDS;
use crate::{Error, Result, require};
use std::collections::VecDeque;

const WINDOW: usize = 720;
const CUT: usize = 60;
const LAG: usize = 15;
const WEIGHT_WINDOW: usize = 100;
const MEDIAN_FLOOR: usize = 300_000;
pub const MAX_BLOCK_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_FUTURE: u64 = 2 * 60 * 60;
// Signed time is cyclic. Relative to a common origin, all timestamps
// in a valid difficulty window must fit in less than half the cycle.
pub(crate) const CLOCK: u64 = 1 << 48;

fn relative(time: u64, origin: u64) -> u64 {
    (time % CLOCK + CLOCK + CLOCK / 2 - origin % CLOCK) % CLOCK
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sample {
    pub timestamp: u64,
    pub difficulty: u64,
    pub bytes: usize,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct History(VecDeque<Sample>);

impl Encode for History {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.0.len() as u16).encode(out);
        for sample in &self.0 {
            sample.timestamp.encode(out);
            sample.difficulty.encode(out);
            (sample.bytes as u32).encode(out);
        }
    }
}

impl Decode for History {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let count = u16::decode(input)? as usize;
        require(count <= WINDOW + LAG, "oversized difficulty window")?;
        let mut history = Self::default();
        for _ in 0..count {
            let timestamp = u64::decode(input)?;
            let difficulty = u64::decode(input)?;
            let bytes = u32::decode(input)? as usize;
            require(
                timestamp < CLOCK && difficulty > 0 && (1..=MAX_BLOCK_BYTES).contains(&bytes),
                "invalid difficulty sample",
            )?;
            history.record(Sample {
                timestamp,
                difficulty,
                bytes,
            });
        }
        Ok(history)
    }
}

fn median(values: &mut [u64]) -> u64 {
    values.sort_unstable();
    let i = values.len() / 2;
    if values.len() % 2 == 1 {
        values[i]
    } else {
        values[i - 1].midpoint(values[i])
    }
}

impl History {
    #[cfg(feature = "zerosync")]
    pub(crate) fn last_timestamp(&self) -> Option<u64> {
        self.0.back().map(|sample| sample.timestamp)
    }

    pub fn record(&mut self, sample: Sample) {
        if self.0.len() == WINDOW + LAG {
            self.0.pop_front();
        }
        self.0.push_back(sample);
    }

    pub fn difficulty(&self) -> Result<u64> {
        let n = self.0.len().min(WINDOW);
        if n < 2 {
            return Ok(1);
        }
        let count = n.min(WINDOW - 2 * CUT);
        let begin = (n - count).div_ceil(2);
        let end = begin + count;
        let origin = self.0[0].timestamp;
        let mut times: Vec<_> = self
            .0
            .iter()
            .take(n)
            .map(|s| relative(s.timestamp, origin))
            .collect();
        times.sort_unstable();
        require(
            times[n - 1] - times[0] < CLOCK / 2,
            "ambiguous difficulty clock",
        )?;
        let elapsed = (times[end - 1] - times[begin]).max(1);
        // Keep work in chain order even when timestamps are out of order.
        let work: u128 = self
            .0
            .range(begin + 1..end)
            .map(|s| u128::from(s.difficulty))
            .sum();
        let next = (work * u128::from(TARGET_SECONDS)).div_ceil(u128::from(elapsed));
        next.try_into()
            .map_err(|_| Error("difficulty out of range"))
    }

    pub fn weight_baseline(&self) -> usize {
        let mut sizes: Vec<_> = self
            .0
            .iter()
            .rev()
            .take(WEIGHT_WINDOW)
            .map(|s| s.bytes as u64)
            .collect();
        let typical = if sizes.is_empty() {
            0
        } else {
            median(&mut sizes) as usize
        };
        typical.max(MEDIAN_FLOOR)
    }

    pub fn weight_limit(&self) -> usize {
        (2 * self.weight_baseline()).min(MAX_BLOCK_BYTES)
    }

    pub fn check_time(&self, timestamp: u64, now: u64) -> Result<()> {
        require(
            timestamp < CLOCK && (1..=CLOCK / 2 + MAX_FUTURE).contains(&relative(timestamp, now)),
            "block too far in future",
        )?;
        let origin = self.0.back().map_or(timestamp, |s| s.timestamp);
        let time = relative(timestamp, origin);
        let mut low = time;
        let mut high = time;
        let mut recent = Vec::with_capacity(60);
        for sample in self.0.iter().rev() {
            let t = relative(sample.timestamp, origin);
            low = low.min(t);
            high = high.max(t);
            if recent.len() < 60 {
                recent.push(t);
            }
        }
        require(high - low < CLOCK / 2, "ambiguous timestamp window")?;
        if recent.len() == 60 {
            require(time >= median(&mut recent), "block predates median")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sender_work_baseline_tracks_the_window_before_applying_the_cap() {
        let mut history = History::default();
        assert_eq!(history.weight_baseline(), MEDIAN_FLOOR);
        let sample = |bytes| Sample {
            timestamp: 0,
            difficulty: 1,
            bytes,
        };
        for _ in 0..WEIGHT_WINDOW {
            history.record(sample(400_001));
        }
        for _ in 0..WEIGHT_WINDOW / 2 {
            history.record(sample(20_000_000));
        }
        assert_eq!(history.weight_baseline(), 10_200_000);
        history.record(sample(20_000_000));
        assert_eq!(history.weight_baseline(), 20_000_000);
        assert_eq!(history.weight_limit(), MAX_BLOCK_BYTES);
    }

    #[test]
    fn clock_wrap_preserves_median_and_difficulty() -> Result<()> {
        let mut history = History::default();
        for i in 0..(WINDOW + LAG) as u64 {
            let timestamp = (CLOCK - 360 * TARGET_SECONDS + i * TARGET_SECONDS) % CLOCK;
            history.check_time(timestamp, timestamp)?;
            history.record(Sample {
                timestamp,
                difficulty: 700,
                bytes: 42,
            });
        }
        assert_eq!(history.difficulty()?, 700);
        let now = history.0.back().unwrap().timestamp;
        assert!(history.check_time(CLOCK - 1, now).is_err());
        assert!(history.check_time(CLOCK, now).is_err());
        assert!(history.check_time(now + CLOCK / 2, now).is_err());
        let empty = History::default();
        empty.check_time(MAX_FUTURE - 1, CLOCK - 1)?;
        assert!(empty.check_time(MAX_FUTURE, CLOCK - 1).is_err());
        Ok(())
    }
}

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
                difficulty > 0 && (1..=MAX_BLOCK_BYTES).contains(&bytes),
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
        let mut times: Vec<_> = self.0.iter().take(n).map(|s| s.timestamp).collect();
        times.sort_unstable();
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

    pub fn weight_limit(&self) -> usize {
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
        (2 * typical.max(MEDIAN_FLOOR)).min(MAX_BLOCK_BYTES)
    }

    pub fn check_time(&self, timestamp: u64, now: u64) -> Result<()> {
        require(
            timestamp <= now.saturating_add(MAX_FUTURE),
            "block too far in future",
        )?;
        let mut recent: Vec<_> = self.0.iter().rev().take(60).map(|s| s.timestamp).collect();
        if recent.len() == 60 {
            require(timestamp >= median(&mut recent), "block predates median")?;
        }
        Ok(())
    }
}

//! Shared by the CPU miner and the pinned recursive guest.
use anyhow::{Result, ensure};
use risc0_zkvm::sha::{Impl, Sha256};

pub type Hash = [u8; 32];
pub type Header = [u8; 84];
pub type Work = [u8; 40]; // Big endian so byte order is numeric order.
pub const STRANDS: usize = 8;
pub const PERIOD: u64 = 345_600;
pub const MAX_HEIGHT: u64 = 7 * PERIOD;
// Each strand contributes a logical height, tip and boundary seal.
const SLOT: usize = 8 + 32 + 32;
pub const RECORD_LEN: usize = 84 + SLOT * STRANDS;
pub const JOURNAL_LEN: usize = 128 + RECORD_LEN;
const VERSION: [u8; 4] = *b"XAD2";
const JOURNAL: [u8; 8] = *b"XADsha02";
const EPOCH: u64 = 16;
const SPAN: u64 = (EPOCH - 1) * 300;
const INITIAL_BITS: u32 = 20;

pub fn sha256d(bytes: &[u8]) -> Hash {
    let first = Impl::hash_bytes(bytes);
    Impl::hash_bytes(first.as_bytes())
        .as_bytes()
        .try_into()
        .unwrap()
}

// A d-bit target is exactly 2^(256-d) - 1. Its work is exactly 2^d.
// As in v1 the SHA-256d digest is interpreted as a little-endian integer.
pub fn meets_target(hash: &Hash, bits: u32) -> bool {
    if !(1..=255).contains(&bits) {
        return false;
    }
    let top = 31 - (bits / 8) as usize;
    hash[top + 1..].iter().all(|&b| b == 0) && hash[top].leading_zeros() >= bits % 8
}

fn add_work(mut work: Work, bits: u32) -> Result<Work> {
    ensure!((1..=255).contains(&bits), "invalid difficulty");
    let last = work.len() - 1 - (bits / 8) as usize;
    let mut add = 1u8 << (bits % 8);
    for byte in work[..=last].iter_mut().rev() {
        let (sum, carry) = byte.overflowing_add(add);
        *byte = sum;
        if !carry {
            return Ok(work);
        }
        add = 1;
    }
    anyhow::bail!("chainwork overflow")
}

// A wrapped strand keeps its logical checkpoint position. Only lookups
// into the native ledger use the rotating label.
pub fn label(height: u64) -> u64 {
    if height <= MAX_HEIGHT {
        height
    } else {
        3 * PERIOD + 1 + (height - MAX_HEIGHT - 1) % (4 * PERIOD)
    }
}

pub fn advance(old: u64, next: u64) -> Option<u64> {
    let prior = label(old);
    let distance = if next >= prior {
        next - prior
    } else if next > 3 * PERIOD {
        next + 4 * PERIOD - prior
    } else {
        return None;
    };
    old.checked_add(distance)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct View {
    pub heights: [u64; STRANDS],
    pub tips: [Hash; STRANDS],
    pub anchors: [Hash; STRANDS],
}

impl View {
    fn write(&self, out: &mut [u8]) {
        for (i, slot) in out.chunks_exact_mut(SLOT).enumerate() {
            slot[..8].copy_from_slice(&self.heights[i].to_le_bytes());
            slot[8..40].copy_from_slice(&self.tips[i]);
            slot[40..].copy_from_slice(&self.anchors[i]);
        }
    }

    fn read(bytes: &[u8]) -> Result<Self> {
        let mut view = Self {
            heights: [0; STRANDS],
            tips: [[0; 32]; STRANDS],
            anchors: [[0; 32]; STRANDS],
        };
        for (i, slot) in bytes.chunks_exact(SLOT).enumerate() {
            view.heights[i] = u64::from_le_bytes(slot[..8].try_into()?);
            view.tips[i] = slot[8..40].try_into()?;
            view.anchors[i] = slot[40..].try_into()?;
        }
        Ok(view)
    }

    pub fn fingerprint(&self, network: &Hash) -> Hash {
        let mut preimage = [0; 40 + SLOT * STRANDS];
        preimage[..8].copy_from_slice(b"XADview2");
        preimage[8..40].copy_from_slice(network);
        self.write(&mut preimage[40..]);
        sha256d(&preimage)
    }

    fn advances(&self, before: &Self) -> Result<()> {
        ensure!(self.heights != before.heights, "no new XAD master");
        for i in 0..STRANDS {
            let old = before.heights[i];
            let new = self.heights[i];
            ensure!(
                advance(old, label(new)) == Some(new),
                "invalid height advance"
            );
            ensure!(
                (new == old) == (self.tips[i] == before.tips[i]),
                "height and tip disagree"
            );
            ensure!(
                (new / PERIOD == old / PERIOD) == (self.anchors[i] == before.anchors[i]),
                "wrong period anchor"
            );
            if new.is_multiple_of(PERIOD) {
                ensure!(self.tips[i] == self.anchors[i], "unsealed boundary");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    pub header: Header,
    pub view: View,
}

impl Record {
    pub fn timestamp(&self) -> u64 {
        u64::from_le_bytes(self.header[68..76].try_into().unwrap())
    }

    pub fn bits(&self) -> u32 {
        u32::from_le_bytes(self.header[76..80].try_into().unwrap())
    }

    pub fn bytes(&self) -> [u8; RECORD_LEN] {
        let mut bytes = [0; RECORD_LEN];
        bytes[..84].copy_from_slice(&self.header);
        self.view.write(&mut bytes[84..]);
        bytes
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == RECORD_LEN, "bad SHA-256d record length");
        Ok(Self {
            header: bytes[..84].try_into()?,
            view: View::read(&bytes[84..])?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    pub network: Hash,
    pub count: u64,
    pub work: Work,
    pub epoch_start: u64,
    pub last: Record,
}

impl State {
    pub fn genesis(tips: [Hash; STRANDS]) -> Self {
        let mut bytes = [0; 8 + 32 * STRANDS];
        bytes[..8].copy_from_slice(b"XADroot2");
        bytes[8..].copy_from_slice(tips.as_flattened());
        Self {
            network: sha256d(&bytes),
            count: 0,
            work: [0; 40],
            epoch_start: 0,
            last: Record {
                header: [0; 84],
                view: View {
                    heights: [0; STRANDS],
                    tips,
                    anchors: tips,
                },
            },
        }
    }

    pub fn id(&self) -> Hash {
        if self.count == 0 {
            self.network
        } else {
            sha256d(&self.last.header)
        }
    }

    // Only the completed epoch can affect the next target. Sixteen
    // checkpoint timestamps span fifteen intervals.
    pub fn next_bits(&self) -> u32 {
        if self.count == 0 {
            return INITIAL_BITS;
        }
        let bits = self.last.bits();
        if !self.count.is_multiple_of(EPOCH) {
            return bits;
        }
        let elapsed = self.last.timestamp() - self.epoch_start;
        if elapsed < SPAN / 2 {
            (bits + 1).min(255)
        } else if elapsed > SPAN * 2 {
            (bits - 1).max(1)
        } else {
            bits
        }
    }

    pub fn template(&self, view: &View, time: u64) -> Result<Header> {
        view.advances(&self.last.view)?;
        ensure!(time >= self.last.timestamp(), "checkpoint time decreased");
        let mut header = [0; 84];
        header[..4].copy_from_slice(&VERSION);
        header[4..36].copy_from_slice(&self.id());
        header[36..68].copy_from_slice(&view.fingerprint(&self.network));
        header[68..76].copy_from_slice(&time.to_le_bytes());
        header[76..80].copy_from_slice(&self.next_bits().to_le_bytes());
        Ok(header)
    }
    #[cfg(test)]
    pub fn append(&mut self, record: Record) -> Result<()> {
        let expected = self.template(&record.view, record.timestamp())?;
        ensure!(
            record.header[..80] == expected[..80],
            "wrong version, link, view or target"
        );
        ensure!(
            meets_target(&sha256d(&record.header), record.bits()),
            "insufficient SHA-256d work"
        );
        let count = self
            .count
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("count overflow"))?;
        self.work = add_work(self.work, record.bits())?;
        if self.count.is_multiple_of(EPOCH) {
            self.epoch_start = record.timestamp();
        }
        self.count = count;
        self.last = record;
        Ok(())
    }

    pub fn journal(&self, image: Hash) -> [u8; JOURNAL_LEN] {
        let mut out = [0; JOURNAL_LEN];
        out[..8].copy_from_slice(&JOURNAL);
        out[8..40].copy_from_slice(&image);
        out[40..72].copy_from_slice(&self.network);
        out[72..80].copy_from_slice(&self.count.to_le_bytes());
        out[80..120].copy_from_slice(&self.work);
        out[120..128].copy_from_slice(&self.epoch_start.to_le_bytes());
        out[128..].copy_from_slice(&self.last.bytes());
        out
    }

    pub fn read(bytes: &[u8]) -> Result<(Hash, Self)> {
        ensure!(
            bytes.len() == JOURNAL_LEN && bytes[..8] == JOURNAL,
            "wrong SHA-256d journal"
        );
        let image = bytes[8..40].try_into()?;
        let state = Self {
            network: bytes[40..72].try_into()?,
            count: u64::from_le_bytes(bytes[72..80].try_into()?),
            work: bytes[80..120].try_into()?,
            epoch_start: u64::from_le_bytes(bytes[120..128].try_into()?),
            last: Record::read(&bytes[128..])?,
        };
        if state.count == 0 {
            ensure!(
                state == Self::genesis(state.last.view.tips),
                "invalid genesis state"
            );
        } else {
            ensure!(
                (1..=255).contains(&state.last.bits())
                    && state.epoch_start <= state.last.timestamp(),
                "invalid epoch"
            );
        }
        Ok((image, state))
    }
}

#[path = "protocol/paid.rs"]
pub mod paid;

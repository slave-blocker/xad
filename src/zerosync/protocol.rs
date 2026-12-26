//! Exact statement shared by the SHA-256d checkpoint host and the zkVM.
//! A view opens a fingerprint. Full XAD validation stays in the native node.
use anyhow::{Result, ensure};
use risc0_zkvm::sha::{Impl, Sha256};

pub type Hash = [u8; 32];
pub type Header = [u8; 80];
pub const STRANDS: usize = 8;
pub const MAX_HEIGHT: u64 = 7 * 345_600;
pub const MAX_BATCH: usize = 64;
pub const RECORD_LEN: usize = 80 + 40 * STRANDS;
pub const JOURNAL_LEN: usize = 8 + 32 + 32 + 8 + RECORD_LEN;
const VERSION: [u8; 4] = *b"XAD1";
pub const BITS: u32 = 0x1e0f_ffff;
const JOURNAL: [u8; 8] = *b"XADsha01";

pub fn sha256d(bytes: &[u8]) -> Hash {
    let first = Impl::hash_bytes(bytes);
    Impl::hash_bytes(first.as_bytes())
        .as_bytes()
        .try_into()
        .unwrap()
}

// Fixed local target. Bitcoin's nBits 0x1e0fffff encodes 0x0fffff << 216.
// Compare the raw double digest as a little-endian integer, including equality.
pub fn meets_target(hash: &Hash) -> bool {
    let mut target = [0; 32];
    target[27..30].copy_from_slice(&[0xff, 0xff, 0x0f]);
    hash.iter().rev().le(target.iter().rev())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct View {
    pub heights: [u64; STRANDS],
    pub tips: [Hash; STRANDS],
}

impl View {
    fn write(&self, out: &mut [u8]) {
        for (i, slot) in out.chunks_exact_mut(40).enumerate() {
            slot[..8].copy_from_slice(&self.heights[i].to_le_bytes());
            slot[8..].copy_from_slice(&self.tips[i]);
        }
    }

    fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == STRANDS * 40, "invalid view size");
        let mut heights = [0; STRANDS];
        let mut tips = [[0; 32]; STRANDS];
        for (i, slot) in bytes.chunks_exact(40).enumerate() {
            heights[i] = u64::from_le_bytes(slot[..8].try_into()?);
            ensure!(heights[i] <= MAX_HEIGHT, "unsupported position");
            tips[i].copy_from_slice(&slot[8..]);
        }
        Ok(Self { heights, tips })
    }

    pub fn fingerprint(&self, network: &Hash) -> Hash {
        let mut preimage = [0; 40 + 40 * STRANDS];
        preimage[..8].copy_from_slice(b"XADview1");
        preimage[8..40].copy_from_slice(network);
        self.write(&mut preimage[40..]);
        sha256d(&preimage)
    }

    // Only the native ledger can check that each changing tip is a
    // descendant. This projection rejects rollbacks and duplicate views.
    fn advances(&self, before: &Self) -> Result<()> {
        let mut changed = false;
        for i in 0..STRANDS {
            let new = self.heights[i];
            let old = before.heights[i];
            ensure!(
                old <= new && new <= MAX_HEIGHT,
                "backwards or wrapped height"
            );
            ensure!(
                (new == old) == (self.tips[i] == before.tips[i]),
                "height and tip disagree"
            );
            changed |= new > old;
        }
        ensure!(changed, "no new XAD master");
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    pub header: Header,
    pub view: View,
}

impl Record {
    pub fn timestamp(&self) -> u32 {
        u32::from_le_bytes(self.header[68..72].try_into().unwrap())
    }

    pub fn bytes(&self) -> [u8; RECORD_LEN] {
        let mut bytes = [0; RECORD_LEN];
        bytes[..80].copy_from_slice(&self.header);
        self.view.write(&mut bytes[80..]);
        bytes
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == RECORD_LEN, "bad SHA-256d record length");
        Ok(Self {
            header: bytes[..80].try_into()?,
            view: View::read(&bytes[80..])?,
        })
    }
}

/// A decoded state must be authenticated by a receipt or direct replay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct State {
    pub network: Hash,
    pub count: u64,
    pub last: Record,
}

impl State {
    pub fn genesis(tips: [Hash; STRANDS]) -> Self {
        let mut bytes = [0; 8 + 32 * STRANDS];
        bytes[..8].copy_from_slice(b"XADroot1");
        bytes[8..].copy_from_slice(tips.as_flattened());
        Self {
            network: sha256d(&bytes),
            count: 0,
            last: Record {
                header: [0; 80],
                view: View {
                    heights: [0; STRANDS],
                    tips,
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

    pub fn template(&self, view: &View, time: u32) -> Result<Header> {
        view.advances(&self.last.view)?;
        ensure!(time >= self.last.timestamp(), "checkpoint time decreased");
        let mut header = [0; 80];
        header[..4].copy_from_slice(&VERSION);
        header[4..36].copy_from_slice(&self.id());
        header[36..68].copy_from_slice(&view.fingerprint(&self.network));
        header[68..72].copy_from_slice(&time.to_le_bytes());
        header[72..76].copy_from_slice(&BITS.to_le_bytes());
        Ok(header)
    }

    pub fn append(&mut self, record: Record) -> Result<()> {
        let expected = self.template(&record.view, record.timestamp())?;
        ensure!(
            record.header[..76] == expected[..76],
            "wrong version, link, view or target"
        );
        ensure!(
            meets_target(&sha256d(&record.header)),
            "insufficient SHA-256d work"
        );
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("count overflow"))?;
        self.last = record;
        Ok(())
    }

    pub fn journal(&self, image: Hash) -> [u8; JOURNAL_LEN] {
        let mut out = [0; JOURNAL_LEN];
        out[..8].copy_from_slice(&JOURNAL);
        out[8..40].copy_from_slice(&image);
        out[40..72].copy_from_slice(&self.network);
        out[72..80].copy_from_slice(&self.count.to_le_bytes());
        out[80..].copy_from_slice(&self.last.bytes());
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
            last: Record::read(&bytes[80..])?,
        };
        if state.count == 0 {
            ensure!(
                state == Self::genesis(state.last.view.tips),
                "invalid genesis state"
            );
        }
        ensure!(
            state.count <= state.last.view.heights.iter().sum::<u64>(),
            "impossible count"
        );
        Ok((image, state))
    }
}

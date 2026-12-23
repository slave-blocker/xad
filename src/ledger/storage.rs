//! Stream blocks one at a time. Pins are a separate local trust input,
//! never fields accepted from a remote snapshot.
use super::{Boundary, Ledger, Stored, compact::Compact};
use crate::block::{Block, SLAVE_TARGET_BYTES};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::node::{History, Node};
use crate::protocol::{HISTORY_LIMIT, STRANDS, Strand};
use crate::ticket::{RandomX, Tips, VerifyWork};
use crate::{Error, Hash, Result, require};
use std::io::{Read, Write};
use std::sync::Arc;

const MAGIC: &[u8; 8] = b"XADDEV08";
const LOCAL_MAGIC: &[u8; 8] = b"XADLOC08";
const COMPACT: u64 = 1 << 63;
const MAX_MANIFEST: u64 = (4 + 32 * HISTORY_LIMIT + 8) * STRANDS as u64 + 32 + 256;
// An ordinary local manifest starts with a window no greater than HISTORY_LIMIT.
const HALT: &[u8; 4] = b"HALT";

#[derive(Clone, PartialEq, Eq)]
pub struct Pins {
    parents: Tips,
    tips: Tips,
    // A master authenticates the original slave bytes, not a projection
    // derived from them. Only locally produced pins authorize this shortcut.
    manifest: Option<Hash>,
}

impl Encode for Pins {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.parents.as_flattened());
        out.extend_from_slice(self.tips.as_flattened());
        if let Some(digest) = self.manifest {
            digest.encode(out);
        }
    }
}

impl Decode for Pins {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let mut parents = [[0; 32]; STRANDS];
        let mut tips = parents;
        for value in parents.iter_mut().chain(&mut tips) {
            *value = input.array()?;
        }
        let manifest = if input.remaining() == 0 {
            None
        } else {
            Some(input.array()?)
        };
        Ok(Self {
            parents,
            tips,
            manifest,
        })
    }
}

fn write(out: &mut impl Write, bytes: &[u8]) -> Result<()> {
    out.write_all(bytes)
        .map_err(|_| Error("snapshot write failed"))
}

fn read<const N: usize>(input: &mut impl Read) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    input
        .read_exact(&mut bytes)
        .map_err(|_| Error("truncated snapshot"))?;
    Ok(bytes)
}

fn record<T: Encode>(item: &T, out: &mut impl Write) -> Result<()> {
    let bytes = item.bytes();
    write(out, &(bytes.len() as u64).to_le_bytes())?;
    write(out, &bytes)
}

fn read_bytes(input: &mut impl Read, len: u64) -> Result<Vec<u8>> {
    // Don't reserve an untrusted advertised length before receiving data.
    let mut bytes = Vec::new();
    input
        .take(len)
        .read_to_end(&mut bytes)
        .map_err(|_| Error("snapshot read failed"))?;
    require(bytes.len() as u64 == len, "truncated snapshot record")?;
    Ok(bytes)
}

fn read_manifest(input: &mut impl Read, pins: &Pins) -> Result<Vec<u8>> {
    let magic = read::<8>(input)?;
    let Some(expected) = pins.manifest else {
        require(&magic == MAGIC, "wrong snapshot format")?;
        return Ok(Vec::new());
    };
    require(&magic == LOCAL_MAGIC, "expected local snapshot")?;
    let len = u64::from_le_bytes(read(input)?);
    require(len <= MAX_MANIFEST, "oversized local manifest")?;
    let bytes = read_bytes(input, len)?;
    require(
        hash(b"snapshot/manifest", &[&bytes]) == expected,
        "unrecognized local manifest",
    )?;
    Ok(bytes)
}

// A compact record no longer contains the bodies needed to recheck their
// individual sizes. Bind the rule used at validation to the local pin.
fn compact_digest(bytes: &[u8]) -> Hash {
    hash(
        b"snapshot/compact",
        &[&SLAVE_TARGET_BYTES.to_le_bytes(), bytes],
    )
}

fn read_block(input: &mut impl Read, manifest: &mut Reader<'_>) -> Result<Stored> {
    let tag = u64::from_le_bytes(read(input)?);
    let length = tag & !COMPACT;
    require(length <= MAX_BLOCK_BYTES as u64, "oversized stored block")?;
    let bytes = read_bytes(input, length)?;
    if tag & COMPACT == 0 {
        return Ok(Stored::Full(Arc::new(Block::from_bytes(&bytes)?)));
    }
    let expected = manifest.array::<32>()?;
    let legacy = compact_digest(&bytes) != expected;
    if legacy {
        require(
            hash(b"snapshot/compact", &[&bytes]) == expected,
            "unrecognized compact record",
        )?;
    }
    let compact = Compact::from_bytes(&bytes)?;
    if legacy {
        compact.check_legacy_size()?;
    }
    Ok(Stored::Compact(Arc::new(compact)))
}

impl Node {
    fn local_manifest(&self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut local = false;
        if let Some(proof) = self.halt_proof() {
            bytes.extend_from_slice(HALT);
            proof.encode(&mut bytes);
            local = true;
        }
        for strand in Strand::all() {
            let chain = self.ledger(strand);
            (chain.window as u32).encode(&mut bytes);
            local |= chain.window != HISTORY_LIMIT;
        }
        for strand in Strand::all() {
            for entry in &self.ledger(strand).entries {
                if let Stored::Compact(record) = &entry.block {
                    compact_digest(&record.bytes()).encode(&mut bytes);
                    local = true;
                }
            }
        }
        if let Some((floors, digest)) = self.history.side_pins() {
            for floor in floors {
                floor.encode(&mut bytes);
            }
            digest.encode(&mut bytes);
            local = true;
        }
        local.then_some(bytes)
    }

    pub fn snapshot(&self, out: &mut impl Write) -> Result<Pins> {
        let manifest = if let Some(bytes) = self.local_manifest() {
            write(out, LOCAL_MAGIC)?;
            write(out, &(bytes.len() as u64).to_le_bytes())?;
            write(out, &bytes)?;
            Some(hash(b"snapshot/manifest", &[&bytes]))
        } else {
            write(out, MAGIC)?;
            None
        };
        let mut parents = [[0; 32]; STRANDS];
        for strand in Strand::all() {
            let chain = self.ledger(strand);
            parents[strand.index()] = chain.replay_anchor();
            if let Some(boundary) = &chain.retained {
                record(boundary.as_ref(), out)?;
            } else {
                write(out, &0u64.to_le_bytes())?;
            }
            write(out, &(chain.entries.len() as u32).to_le_bytes())?;
            for entry in &chain.entries {
                match &entry.block {
                    Stored::Full(block) => record(block.as_ref(), out)?,
                    Stored::Compact(compact) => {
                        let bytes = compact.bytes();
                        write(out, &(COMPACT | bytes.len() as u64).to_le_bytes())?;
                        write(out, &bytes)?;
                    }
                }
            }
        }
        Ok(Pins {
            parents,
            tips: self.tips(),
            manifest,
        })
    }

    pub fn restore(
        input: &mut impl Read,
        pins: &Pins,
        engine: &mut RandomX,
        now_sec: u64,
    ) -> Result<Self> {
        Self::restore_with(input, pins, engine, now_sec)
    }

    pub(crate) fn restore_with(
        input: &mut impl Read,
        pins: &Pins,
        engine: &mut impl VerifyWork,
        now_sec: u64,
    ) -> Result<Self> {
        let bytes = read_manifest(input, pins)?;
        let mut manifest = Reader::new(&bytes);
        let halt = if bytes.starts_with(HALT) {
            manifest.take(HALT.len())?;
            Some(crate::SafetyProof::decode(&mut manifest)?)
        } else {
            None
        };
        let mut windows = [HISTORY_LIMIT; STRANDS];
        if pins.manifest.is_some() {
            for window in &mut windows {
                *window = u64::from(u32::decode(&mut manifest)?);
            }
        }
        let mut ledgers = Strand::all().map(Ledger::new);
        for strand in Strand::all() {
            let i = strand.index();
            let size = u64::from_le_bytes(read(input)?);
            let boundary = if size == 0 {
                None
            } else {
                require(
                    pins.parents[i] != Ledger::genesis(strand),
                    "unexpected boundary",
                )?;
                Some(Arc::new(Boundary::from_bytes(&read_bytes(input, size)?)?))
            };
            let count = u32::from_le_bytes(read(input)?) as usize;
            let mut chain = Ledger::start_replay(strand, boundary, pins.parents[i], count)?;
            chain.set_slave_window(windows[i])?;
            for _ in 0..count {
                chain.append_stored(read_block(input, &mut manifest)?, engine, now_sec)?;
            }
            require(
                !chain.replaying && chain.tip() == pins.tips[i],
                "snapshot tip mismatch",
            )?;
            chain.check_supply()?;
            ledgers[i] = chain;
        }
        let sides = if manifest.remaining() == STRANDS * 8 + 32 {
            let mut floors = [0; STRANDS];
            for floor in &mut floors {
                *floor = u64::decode(&mut manifest)?;
            }
            Some((floors, manifest.array()?))
        } else {
            None
        };
        require(manifest.remaining() == 0, "unused compact record pins")?;
        let mut extra = [0; 1];
        require(
            matches!(input.read(&mut extra), Ok(0)),
            "trailing snapshot data",
        )?;
        let mut node = Self::with_history(History::from_ledgers(ledgers, sides)?);
        if let Some(proof) = halt {
            node.report(proof)?;
        }
        Ok(node)
    }
}

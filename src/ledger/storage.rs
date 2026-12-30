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

// Each validator has its own full and pruned snapshot formats.
const FORMATS: (&[u8; 8], &[u8; 8]) = match (
    cfg!(feature = "experimental-v15"),
    cfg!(feature = "paid-checkpoints"),
) {
    (false, false) => (b"XADDEV19", b"XADLOC19"),
    (false, true) => (b"XADDEV20", b"XADLOC20"),
    (true, false) => (b"XADDEV21", b"XADLOC21"),
    (true, true) => (b"XADDEV22", b"XADLOC22"),
};
const MAGIC: &[u8; 8] = FORMATS.0;
const LOCAL_MAGIC: &[u8; 8] = FORMATS.1;
const COMPACT: u64 = 1 << 63;
const PRUNED_PROOF: u64 = 1 << 62;
const MAX_MANIFEST: u64 = (8 + 32 * HISTORY_LIMIT + 8) * STRANDS as u64 + 32 + 256;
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

// A local pin authorizes replay without the original payment proofs.
// Bind it to the validation format even if the manifest itself is unchanged.
fn manifest_digest(bytes: &[u8]) -> Hash {
    hash(b"snapshot/manifest", &[LOCAL_MAGIC, bytes])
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
        manifest_digest(&bytes) == expected,
        "unrecognized local manifest",
    )?;
    Ok(bytes)
}

// Pruning removes the sender work and settlement proofs. The local pin
// must attest to the same validation rules used for full blocks.
fn compact_digest(bytes: &[u8]) -> Hash {
    let domain = if cfg!(feature = "experimental-v15") {
        b"snapshot/compact/sender-work/swap-balance/certified-ferries/fixed-ranges/packed/v21"
    } else {
        b"snapshot/compact/sender-work/swap-balance/certified-ferries/fixed-ranges/packed/v19"
    };
    hash(domain, &[&SLAVE_TARGET_BYTES.to_le_bytes(), bytes])
}

impl Stored {
    // Both representations omit evidence. The digest covers the exact
    // local projection, including the journal and original packet length.
    fn local_record(&self) -> Option<(u64, Vec<u8>)> {
        match self {
            Self::Compact(record) => Some((COMPACT, record.bytes())),
            Self::Full(block) if self.missing_proof_bytes() != 0 => {
                Some((PRUNED_PROOF, block.bytes()))
            }
            _ => None,
        }
    }
}

fn projection_digest(kind: u64, bytes: &[u8]) -> Hash {
    if kind == COMPACT {
        compact_digest(bytes)
    } else {
        hash(
            b"snapshot/pruned-zerosync/v1",
            &[&SLAVE_TARGET_BYTES.to_le_bytes(), bytes],
        )
    }
}

fn read_block(input: &mut impl Read, manifest: &mut Reader<'_>) -> Result<Stored> {
    let tag = u64::from_le_bytes(read(input)?);
    let kind = tag & (COMPACT | PRUNED_PROOF);
    let length = tag ^ kind;
    require(length <= MAX_BLOCK_BYTES as u64, "oversized stored block")?;
    let bytes = read_bytes(input, length)?;
    if kind == 0 {
        return Ok(Stored::Full(Arc::new(Block::from_bytes(&bytes)?)));
    }
    let expected = manifest.array::<32>()?;
    require(
        projection_digest(kind, &bytes) == expected,
        "unrecognized compact record",
    )?;
    match kind {
        COMPACT => Ok(Stored::Compact(Arc::new(Compact::from_bytes(&bytes)?))),
        #[cfg(feature = "paid-checkpoints")]
        PRUNED_PROOF => {
            let mut reader = Reader::new(&bytes);
            let block = Block::read_pruned(&mut reader)?;
            require(reader.remaining() == 0, "trailing local checkpoint bytes")?;
            Ok(Stored::Full(Arc::new(block)))
        }
        _ => Err(Error("invalid local block tag")),
    }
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
            #[cfg(feature = "paid-checkpoints")]
            {
                (chain.zerosync_window as u32).encode(&mut bytes);
                local |= chain.zerosync_window != super::DEFAULT_ZEROSYNC_WINDOW;
            }
        }
        for strand in Strand::all() {
            for entry in &self.ledger(strand).entries {
                if let Some((kind, projected)) = entry.block.local_record() {
                    projection_digest(kind, &projected).encode(&mut bytes);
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
            Some(manifest_digest(&bytes))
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
                if let Some((kind, bytes)) = entry.block.local_record() {
                    write(out, &(kind | bytes.len() as u64).to_le_bytes())?;
                    write(out, &bytes)?;
                } else {
                    record(entry.block.full().expect("complete block").as_ref(), out)?;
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
        #[cfg(feature = "paid-checkpoints")]
        let mut zerosync_windows = [super::DEFAULT_ZEROSYNC_WINDOW; STRANDS];
        if pins.manifest.is_some() {
            for i in 0..STRANDS {
                windows[i] = u64::from(u32::decode(&mut manifest)?);
                #[cfg(feature = "paid-checkpoints")]
                {
                    zerosync_windows[i] = u64::from(u32::decode(&mut manifest)?);
                }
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
            #[cfg(feature = "paid-checkpoints")]
            chain.set_zerosync_window(zerosync_windows[i])?;
            for _ in 0..count {
                chain.append_stored(read_block(input, &mut manifest)?, engine, now_sec)?;
            }
            require(
                !chain.replaying && chain.tip() == pins.tips[i],
                "snapshot tip mismatch",
            )?;
            #[cfg(feature = "paid-checkpoints")]
            chain.check_live_receipts()?;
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

#[test]
fn rejects_other_snapshot_formats_and_local_pins() -> Result<()> {
    let mut node = Node::new();
    let pins = node.snapshot(&mut Vec::new())?;
    node.set_slave_window(Strand::new(0)?, 0)?;
    let mut bytes = Vec::new();
    let mut local = node.snapshot(&mut bytes)?;
    let manifest = read_manifest(&mut bytes.as_slice(), &local)?;
    for version in 17..=22 {
        let other = format!("XADDEV{version}");
        let other_local = format!("XADLOC{version}");
        if other.as_bytes() == MAGIC {
            assert_eq!(other_local.as_bytes(), LOCAL_MAGIC);
            continue;
        }
        assert_eq!(
            read_manifest(&mut other.as_bytes(), &pins),
            Err(Error("wrong snapshot format"))
        );
        assert_eq!(
            read_manifest(&mut other_local.as_bytes(), &local),
            Err(Error("expected local snapshot"))
        );
        // Relabeling another validator's manifest must not bypass validation.
        local.manifest = Some(hash(
            b"snapshot/manifest",
            &[other_local.as_bytes(), &manifest],
        ));
        assert_eq!(
            read_manifest(&mut bytes.as_slice(), &local),
            Err(Error("unrecognized local manifest"))
        );
    }
    Ok(())
}

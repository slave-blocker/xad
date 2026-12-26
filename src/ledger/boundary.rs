//! The last parent that will be discarded commits to the public statement
//! at the boundary. A retained replay needs a small projection of each old
//! ring member it actually references, never the old blocks or deliveries.
use super::{Ledger, PoolLedger};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{curve::Compressed, hash};
use crate::difficulty::History;
use crate::output::RingRecord;
use crate::protocol::{OutputId, RETAIN, Strand, first_retained};
use crate::{Error, Hash, Result, require};
use std::collections::BTreeMap;

fn member_digest(id: OutputId, member: RingRecord) -> Hash {
    hash(b"boundary/member", &[&id.bytes(), &member.bytes()])
}

fn spend_digest(image: &Compressed) -> Hash {
    hash(b"boundary/image", &[image])
}

fn used_digest(key: &Compressed) -> Hash {
    hash(b"boundary/destination", &[key])
}

fn settled_digest(id: OutputId) -> Hash {
    hash(b"boundary/lock", &[&id.bytes()])
}

fn master_digest(id: &Hash) -> Hash {
    hash(b"boundary/master", &[id])
}

fn side_marker() -> Hash {
    hash(b"boundary/side-links", &[])
}

#[derive(Clone)]
pub(super) struct Boundary {
    #[cfg(feature = "paid-checkpoints")]
    pub(super) settled: Option<crate::zerosync::ReceiptRef>,
    #[cfg(feature = "paid-checkpoints")]
    pub(super) checkpoint: Option<crate::zerosync::ReceiptRef>,
    pub strand: Strand,
    pub height: u64,
    pub history: History,
    pub pools: PoolLedger,
    raw_tip: Hash,
    // A sorted authenticated set allows both inclusion and absence checks.
    hashes: Vec<Hash>,
    pub witnesses: BTreeMap<OutputId, RingRecord>,
}

impl Boundary {
    pub fn capture(ledger: &Ledger, raw_tip: Hash) -> Self {
        let mut hashes = Vec::new();
        for (id, output) in ledger.outputs() {
            hashes.push(member_digest(id, ledger.ring_record(id, output)));
        }
        hashes.extend(ledger.keys.keys().map(used_digest));
        hashes.extend(ledger.images.keys().map(spend_digest));
        hashes.extend(ledger.locks.keys().copied().map(settled_digest));
        // The seal itself is the last ID. The parents cover the preceding
        // interval, including its starting anchor, without a circular hash.
        hashes.extend(ledger.masters().map(|m| master_digest(&m.parent())));
        if ledger.needs_side_pins()
            || ledger
                .masters()
                .any(|m| m.side_links().any(|(s, id)| id != Ledger::genesis(s)))
        {
            hashes.push(side_marker());
        }
        hashes.sort_unstable();
        Self {
            #[cfg(feature = "paid-checkpoints")]
            settled: ledger.settled().cloned(),
            #[cfg(feature = "paid-checkpoints")]
            checkpoint: ledger.current_receipt().cloned(),
            strand: ledger.strand(),
            height: ledger.height(),
            history: ledger.history.clone(),
            pools: ledger.pools.clone(),
            raw_tip,
            hashes,
            witnesses: BTreeMap::new(),
        }
    }

    fn header(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        // The low 32 bits already cover every bounded height. Legacy
        // boundaries have no early reward releases and retain identical bytes.
        (self.height | (u64::from(self.pools.closing_advance) << 32)).encode(out);
        self.history.encode(out);
        self.pools.encode(out);
        self.raw_tip.encode(out);
        #[cfg(feature = "paid-checkpoints")]
        {
            crate::zerosync::write_attachment(self.checkpoint.as_ref(), out);
            crate::zerosync::write_attachment(self.settled.as_ref(), out);
        }
        (self.hashes.len() as u64).encode(out);
    }

    pub fn seal(&self) -> Hash {
        let mut header = Vec::new();
        self.header(&mut header);
        hash(b"boundary/v8", &[&header, self.hashes.as_flattened()])
    }

    pub fn spent(&self, image: &Compressed) -> bool {
        self.hashes.binary_search(&spend_digest(image)).is_ok()
    }

    pub fn used(&self, key: &Compressed) -> bool {
        self.hashes.binary_search(&used_digest(key)).is_ok()
    }

    pub fn consumed(&self, id: OutputId) -> bool {
        self.hashes.binary_search(&settled_digest(id)).is_ok()
    }

    pub fn contains_master(&self, id: &Hash) -> bool {
        self.hashes.binary_search(&master_digest(id)).is_ok()
    }

    pub fn has_side_links(&self) -> bool {
        self.hashes.binary_search(&side_marker()).is_ok()
    }

    pub fn check_witness(&self, id: OutputId, record: RingRecord) -> Result<()> {
        require(
            (first_retained(self.height)..=self.height).contains(&id.height),
            "witness outside boundary",
        )?;
        require(
            self.hashes
                .binary_search(&member_digest(id, record))
                .is_ok(),
            "unauthenticated historical member",
        )
    }
}

impl Encode for Boundary {
    fn encode(&self, out: &mut Vec<u8>) {
        self.header(out);
        out.extend_from_slice(self.hashes.as_flattened());
        (self.witnesses.len() as u64).encode(out);
        for (id, record) in &self.witnesses {
            id.encode(out);
            record.encode(out);
        }
    }
}

impl Decode for Boundary {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let strand = Strand::decode(input)?;
        let position = u64::decode(input)?;
        let advance = position >> 32;
        require(
            advance < crate::protocol::REWARD_AGE,
            "invalid boundary reward lock",
        )?;
        let height = position & u64::from(u32::MAX);
        require(
            height > 0 && height.is_multiple_of(RETAIN) && height <= crate::protocol::MAX_HEIGHT,
            "invalid boundary height",
        )?;
        let history = History::decode(input)?;
        let mut pools = PoolLedger::read(height, input)?;
        pools.closing_advance = advance as u8;
        let raw_tip = input.array()?;
        #[cfg(feature = "paid-checkpoints")]
        let checkpoint = crate::zerosync::read_attachment(input)?;
        #[cfg(feature = "paid-checkpoints")]
        let settled = crate::zerosync::read_attachment(input)?;
        #[cfg(feature = "paid-checkpoints")]
        if let Some(proof) = &settled {
            require(
                proof.paying_strand() == strand && checkpoint.is_some(),
                "invalid settlement boundary",
            )?;
        }
        let count = u64::decode(input)? as usize;
        require(count <= input.remaining() / 32, "invalid boundary size")?;
        let mut hashes = Vec::with_capacity(count);
        for _ in 0..count {
            let item = input.array()?;
            require(
                hashes.last().is_none_or(|last| last < &item),
                "unordered boundary set",
            )?;
            hashes.push(item);
        }
        let mut result = Self {
            #[cfg(feature = "paid-checkpoints")]
            checkpoint,
            #[cfg(feature = "paid-checkpoints")]
            settled,
            strand,
            height,
            history,
            pools,
            raw_tip,
            hashes,
            witnesses: BTreeMap::new(),
        };
        let witnesses = u64::decode(input)?;
        require(witnesses <= count as u64, "too many witnesses")?;
        for _ in 0..witnesses {
            let id = OutputId::decode(input)?;
            if result
                .witnesses
                .last_key_value()
                .is_some_and(|(last, _)| last >= &id)
            {
                return Err(Error("unordered boundary witnesses"));
            }
            let record = RingRecord::decode(input)?;
            result.check_witness(id, record)?;
            result.witnesses.insert(id, record);
        }
        Ok(result)
    }
}

#[cfg(test)]
impl Ledger {
    // A sparse, synthetic seal for rollover tests. The next
    // master must pass normal replay checks using only these witnesses.
    pub(crate) fn test_parent_at_cut(
        strand: Strand,
        height: u64,
        imported: u64,
        witnesses: BTreeMap<OutputId, RingRecord>,
    ) -> Result<Self> {
        use crate::protocol::subsidy;
        let mut bytes = (RETAIN * subsidy(height - RETAIN)).bytes();
        0u64.encode(&mut bytes);
        #[cfg(feature = "paid-checkpoints")]
        0u64.encode(&mut bytes);
        bytes.resize(bytes.len() + (RETAIN as usize - 1) * 8, 0);
        (RETAIN * subsidy(height) + imported).encode(&mut bytes);
        let mut hashes = witnesses
            .iter()
            .map(|(&id, &record)| member_digest(id, record))
            .collect::<Vec<_>>();
        hashes.sort_unstable();
        let boundary = Boundary {
            #[cfg(feature = "paid-checkpoints")]
            settled: None,
            #[cfg(feature = "paid-checkpoints")]
            checkpoint: None,
            strand,
            height,
            history: History::default(),
            pools: PoolLedger::read(height, &mut Reader::new(&bytes))?,
            raw_tip: [3; 32],
            hashes,
            witnesses,
        };
        let seal = boundary.seal();
        let parsed = Boundary::from_bytes(&boundary.bytes())?;
        Ledger::start_replay(strand, Some(parsed.into()), seal, RETAIN as usize)
    }
}

#[test]
fn boundary_authenticates_the_closing_reward_lock() -> Result<()> {
    use crate::protocol::{MAX_HEIGHT, REWARD_AGE};
    let chain = Ledger::test_parent_at_cut(Strand::new(0)?, MAX_HEIGHT, 0, BTreeMap::new())?;
    let mut boundary = chain.pending.as_deref().unwrap().clone();
    let original = boundary.seal();
    boundary.pools.closing_advance = (REWARD_AGE - 2) as u8;
    let bytes = boundary.bytes();
    let restored = Boundary::from_bytes(&bytes)?;
    assert_ne!(original, restored.seal());
    assert_eq!(restored.seal(), boundary.seal());
    assert_eq!(restored.height, MAX_HEIGHT);
    assert_eq!(restored.pools.opening_reward_age(), 2);
    boundary.pools.closing_advance = REWARD_AGE as u8;
    assert!(Boundary::from_bytes(&boundary.bytes()).is_err());
    Ok(())
}

#[cfg(all(test, feature = "paid-checkpoints"))]
impl Ledger {
    // A real settled genesis receipt on a sparse strand with a known seal time.
    pub(crate) fn test_paid_parent(height: u64, timestamp: u64) -> Result<Self> {
        let first =
            crate::block::Block::from_bytes(include_bytes!("../../tests/paid/first.block"))?;
        let strand = first.strand();
        let parent = Self::test_parent_at_cut(strand, height, 0, BTreeMap::new())?;
        let mut boundary = parent.pending.as_deref().unwrap().clone();
        boundary.history.record(crate::difficulty::Sample {
            timestamp,
            difficulty: 1,
            bytes: first.bytes().len(),
        });
        boundary.checkpoint = first.master().attachment.clone();
        boundary.settled = boundary.checkpoint.clone();
        let seal = boundary.seal();
        Self::start_replay(strand, Some(boundary.into()), seal, RETAIN as usize)
    }
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_boundary_commits_to_the_verified_watermark() -> Result<()> {
    // Synthetic native height, real recursive receipt. This exercises the
    // retained parent codec without mining a whole retention period.
    let chain = Ledger::test_parent_at_cut(
        Strand::new(0)?,
        crate::protocol::MAX_HEIGHT,
        0,
        BTreeMap::new(),
    )?;
    let mut boundary = chain.pending.as_deref().unwrap().clone();
    assert!(chain.active_checkpoint().is_none());
    let first = crate::block::Block::from_bytes(include_bytes!("../../tests/paid/first.block"))?;
    boundary.checkpoint = first.master().attachment.clone();
    boundary.settled = boundary.checkpoint.clone();
    let seal = boundary.seal();
    let parsed = Boundary::from_bytes(&boundary.bytes())?;
    let restored =
        Ledger::start_replay(first.strand(), Some(parsed.into()), seal, RETAIN as usize)?;
    assert_eq!(
        restored.settled().unwrap().id(),
        first.master().checkpoint_id()
    );
    assert_eq!(restored.claim_amount(restored.settled().unwrap(), 10), 0);
    boundary.settled = None;
    assert_ne!(boundary.seal(), seal);
    Ok(())
}

//! The last parent that will be discarded commits to the public statement
//! at the boundary. A retained replay needs a small projection of each old
//! ring member it actually references, never the old blocks or deliveries.
use super::{Ledger, PoolLedger};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{curve::Compressed, hash};
use crate::difficulty::History;
use crate::output::RingRecord;
use crate::protocol::{OutputId, RETAIN, REWARD_AGE, SPEND_AGE, SpendAges, Strand, first_retained};
use crate::{Error, Hash, Result, require};
use std::collections::BTreeMap;

// Only boundary witnesses carry this metadata. Ordinary outputs, ring
// statements and signatures keep their existing encodings.
#[derive(Clone, Copy)]
pub(super) struct Witness {
    pub member: RingRecord,
    pub limit: u64,
}

impl Encode for Witness {
    fn encode(&self, out: &mut Vec<u8>) {
        self.member.encode(out);
        self.limit.encode(out);
    }
}

impl Decode for Witness {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let member = RingRecord::decode(input)?;
        let limit = u64::decode(input)?;
        require(limit <= crate::amount::CAPACITY, "invalid nominal limit")?;
        Ok(Self { member, limit })
    }
}

impl Ledger {
    pub(super) fn witness(&self, id: OutputId, output: &crate::output::Output) -> Witness {
        let member = self.ring_record(id, output);
        let limit = self
            .trail
            .source_limit(self, id)
            .unwrap_or(crate::amount::CAPACITY);
        Witness { member, limit }
    }
}

fn member_digest(id: OutputId, member: Witness) -> Hash {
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
    pub witnesses: BTreeMap<OutputId, Witness>,
}

impl Boundary {
    pub fn capture(ledger: &Ledger, raw_tip: Hash) -> Self {
        let mut hashes = Vec::new();
        for (id, output) in ledger.outputs() {
            hashes.push(member_digest(id, ledger.witness(id, output)));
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
        // The high bytes pin both releases for replay after the parent expires.
        let ages = self.pools.immature.ages;
        (self.height | ((REWARD_AGE - ages.reward) << 32) | ((SPEND_AGE - ages.payment) << 40))
            .encode(out);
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
        hash(
            b"boundary/private-renewals/v15/2",
            &[&header, self.hashes.as_flattened()],
        )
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

    pub fn check_witness(&self, id: OutputId, record: Witness) -> Result<()> {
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
        let reward = (position >> 32) & 0xff;
        let payment = position >> 40;
        require(
            reward < REWARD_AGE && payment < SPEND_AGE,
            "invalid boundary spend ages",
        )?;
        let height = position & u64::from(u32::MAX);
        require(
            height > 0 && height.is_multiple_of(RETAIN) && height <= crate::protocol::MAX_HEIGHT,
            "invalid boundary height",
        )?;
        let history = History::decode(input)?;
        let mut pools = PoolLedger::read(height, input)?;
        pools.immature.ages = SpendAges {
            reward: REWARD_AGE - reward,
            payment: SPEND_AGE - payment,
        };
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
            let record = Witness::decode(input)?;
            result.check_witness(id, record)?;
            result.witnesses.insert(id, record);
        }
        Ok(result)
    }
}

#[cfg(test)]
impl Ledger {
    // Keep only the final master for tests of ticket ancestry across the seal.
    // The synthetic parent stands in for the preceding period's prefix.
    pub(crate) fn test_retained_close(block: crate::block::Block) -> Result<Self> {
        let mut chain =
            Self::test_parent_at_cut(block.strand(), block.height(), 0, BTreeMap::new())?;
        std::sync::Arc::make_mut(chain.pending.as_mut().unwrap()).height -= 1;
        let sample = crate::difficulty::Sample {
            timestamp: block.timestamp(),
            difficulty: 1,
            bytes: block.bytes().len(),
        };
        chain.commit(
            super::Stored::Full(block.into()),
            sample,
            1,
            Default::default(),
        );
        Ok(chain)
    }

    // A sparse, synthetic seal for rollover tests. The next
    // master must pass normal replay checks using only these witnesses.
    pub(crate) fn test_parent_at_cut(
        strand: Strand,
        height: u64,
        imported: u64,
        witnesses: BTreeMap<OutputId, (RingRecord, u64)>,
    ) -> Result<Self> {
        use crate::protocol::subsidy;
        let remaining = RETAIN * subsidy(height) + imported;
        let expired = RETAIN * subsidy(height - RETAIN);
        let witnesses: BTreeMap<_, _> = witnesses
            .into_iter()
            .map(|(id, (member, limit))| (id, Witness { member, limit }))
            .collect();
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
            pools: PoolLedger::test_snapshot(height, remaining, expired, 0, 0)?,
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
fn boundary_authenticates_both_closing_ages() -> Result<()> {
    use crate::protocol::MAX_HEIGHT;
    let chain = Ledger::test_parent_at_cut(Strand::new(0)?, MAX_HEIGHT, 0, BTreeMap::new())?;
    let mut boundary = chain.pending.as_deref().unwrap().clone();
    let original = boundary.seal();
    let ages = SpendAges {
        reward: 2,
        payment: 1,
    };
    boundary.pools.immature.ages = ages;
    let bytes = boundary.bytes();
    let restored = Boundary::from_bytes(&bytes)?;
    assert_ne!(original, restored.seal());
    assert_eq!(restored.seal(), boundary.seal());
    assert_eq!(restored.height, MAX_HEIGHT);
    assert_eq!(restored.pools.immature.ages, ages);
    let replay = Ledger::start_replay(
        chain.strand(),
        Some(restored.into()),
        boundary.seal(),
        RETAIN as usize,
    )?;
    assert_eq!(replay.next_spend_ages(), ages.later(1));
    for (byte, invalid) in [(5, REWARD_AGE), (6, SPEND_AGE)] {
        let mut bad = bytes.clone();
        bad[byte] = invalid as u8;
        assert!(Boundary::from_bytes(&bad).is_err());
    }
    Ok(())
}

#[cfg(all(test, feature = "paid-checkpoints"))]
impl Ledger {
    // A real settled genesis receipt on a sparse strand with a known seal time.
    pub(crate) fn test_paid_parent(height: u64, timestamp: u64) -> Result<Self> {
        let first = crate::zerosync::fixture::first()?;
        let strand = first.strand();
        let parent = Self::test_parent_at_cut(strand, height, 0, BTreeMap::new())?;
        let mut boundary = parent.pending.as_deref().unwrap().clone();
        boundary.history.record(crate::difficulty::Sample {
            timestamp,
            difficulty: 1,
            bytes: first.bytes().len(),
        });
        boundary.checkpoint = first.receipt().cloned();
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
    let first = crate::zerosync::fixture::first()?;
    boundary.checkpoint = first.receipt().cloned();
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

#[cfg(test)]
#[test]
fn private_renewal_limit_is_bound_to_the_sealed_slot_only() -> Result<()> {
    use crate::amount::{CAPACITY, DecimalScale};
    use crate::output::{Account, Output};
    use crate::protocol::MAX_HEIGHT;
    use rand_core::OsRng;
    let strand = Strand::new(0)?;
    let owner = Account::generate(&mut OsRng);
    let id = OutputId {
        height: MAX_HEIGHT,
        index: 0,
    };
    let output = Output::reward(
        owner.address(),
        strand,
        375,
        DecimalScale::at_height(id.height),
        &mut OsRng,
    )?;
    let member = output.record();
    let chain =
        Ledger::test_parent_at_cut(strand, MAX_HEIGHT, 0, BTreeMap::from([(id, (member, 375))]))?;
    let boundary = chain.pending.as_deref().unwrap();
    let mut header = Vec::new();
    boundary.header(&mut header);
    assert_ne!(
        boundary.seal(),
        hash(b"boundary/v9", &[&header, boundary.hashes.as_flattened()])
    );
    let mut witness = boundary.witnesses[&id];
    assert_eq!(witness.bytes().len(), member.bytes().len() + 8);
    assert_eq!(witness.limit, 375);
    boundary.check_witness(id, witness)?;
    witness.limit = 374;
    assert_eq!(
        boundary.check_witness(id, witness),
        Err(Error("unauthenticated historical member"))
    );
    witness.limit = CAPACITY + 1;
    assert_eq!(
        Witness::from_bytes(&witness.bytes()).err(),
        Some(Error("invalid nominal limit"))
    );
    let mut replaced = boundary.clone();
    replaced.witnesses.get_mut(&id).unwrap().limit = 376;
    assert_eq!(
        Boundary::from_bytes(&replaced.bytes()).err(),
        Some(Error("unauthenticated historical member"))
    );
    Ok(())
}

#[cfg(test)]
impl Ledger {
    // Advance only the integer ledger from a sparse sealed test parent.
    // The following, final master will still validate its actual payments,
    // execute truncation, seal the new records and retire all older outputs.
    pub(crate) fn test_before_renewal_cut(&mut self) -> Result<()> {
        assert!(self.replaying && self.entries.is_empty());
        let first = self.next_height();
        let boundary = crate::protocol::previous_period(first);
        let mut carry = 0;
        for height in first..boundary + RETAIN {
            let from = (carry > 0).then_some((height - 1, carry));
            carry += crate::protocol::subsidy(height);
            self.pools.apply_amounts(height, carry, 0, from)?;
            self.height = height;
        }
        Ok(())
    }
}

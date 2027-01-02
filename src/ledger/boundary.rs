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
    // 0 for an only output, 1 or 2 for its position in a pair.
    pub position: u8,
}

impl Witness {
    pub fn source(self, id: OutputId) -> Option<crate::pool::Source> {
        if self.position > 2 || (self.position == 1 && id.index == u32::MAX) {
            return None;
        }
        let index = id.index.checked_sub(u32::from(self.position == 2))?;
        if self.position != 0 && index < crate::protocol::FIRST_PAYMENT_INDEX {
            return None;
        }
        Some(crate::pool::Source {
            first: OutputId {
                height: id.height,
                index,
            },
            pair: self.position != 0,
            total: self.limit,
        })
    }
}

impl Encode for Witness {
    fn encode(&self, out: &mut Vec<u8>) {
        self.member.encode(out);
        self.limit.encode(out);
        self.position.encode(out);
    }
}

impl Decode for Witness {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let member = RingRecord::decode(input)?;
        let limit = u64::decode(input)?;
        let position = u8::decode(input)?;
        require(
            position <= 2 && limit <= crate::amount::CAPACITY,
            "invalid nominal limit",
        )?;
        Ok(Self {
            member,
            limit,
            position,
        })
    }
}

impl Ledger {
    pub(super) fn witness(&self, id: OutputId, output: &crate::output::Output) -> Witness {
        let member = self.ring_record(id, output);
        let src = self
            .trail
            .source(self, id)
            .expect("indexed output of a validated master");
        let position = if src.pair {
            1 + (id.index - src.first.index) as u8
        } else {
            0
        };
        Witness {
            member,
            limit: src.total,
            position,
        }
    }
}

fn member_digest(id: OutputId, member: Witness) -> Hash {
    hash(
        if cfg!(feature = "renewal-v19") {
            b"boundary/member/v19"
        } else {
            b"boundary/member/v18"
        },
        &[&id.bytes(), &member.bytes()],
    )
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
    pub(super) settled: Option<crate::zerosync::ReceiptRef>,
    pub(super) checkpoint: Option<crate::zerosync::ReceiptRef>,
    pub strand: Strand,
    pub height: u64,
    pub history: History,
    pub pools: PoolLedger,
    raw_tip: Hash,
    pub(super) money: Hash,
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
            settled: ledger.settled().cloned(),
            checkpoint: ledger.current_receipt().cloned(),
            strand: ledger.strand(),
            height: ledger.height(),
            history: ledger.history.clone(),
            pools: ledger.pools.clone(),
            money: ledger.latest_link(),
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
        self.money.encode(out);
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
            if cfg!(feature = "renewal-v19") {
                b"boundary/master-pools/v19"
            } else {
                b"boundary/master-pools/v18"
            },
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
        use crate::protocol::{CONSERVATION_INDEX, FIRST_PAYMENT_INDEX};
        require(
            (first_retained(self.height)..=self.height).contains(&id.height)
                && record.source(id).is_some(),
            "witness outside boundary",
        )?;
        require(
            self.hashes
                .binary_search(&member_digest(id, record))
                .is_ok(),
            "unauthenticated historical member",
        )?;
        if id.index < FIRST_PAYMENT_INDEX {
            return require(
                id.index <= CONSERVATION_INDEX
                    && record.limit > 0
                    && record
                        .member
                        .credit
                        .is_some_and(|c| c.matches_reward(record.limit)),
                "historical reward differs from its public limit",
            );
        }
        // Witnesses arrive in slot order. Either sibling may be absent.
        // When both survive, their positions and shared limit must agree.
        let previous = OutputId {
            index: id.index - 1,
            ..id
        };
        if let Some(left) = self.witnesses.get(&previous)
            && (left.position == 1 || record.position == 2)
        {
            require(
                left.position == 1 && record.position == 2 && left.limit == record.limit,
                "inconsistent historical payment split",
            )?;
        }
        Ok(())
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
        let money = input.array()?;
        let checkpoint = crate::zerosync::read_attachment(input)?;
        let settled = crate::zerosync::read_attachment(input)?;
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
            checkpoint,
            settled,
            strand,
            height,
            history,
            pools,
            money,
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

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/ledger/boundary.rs");

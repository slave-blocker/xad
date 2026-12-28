//! Experimental consensus rule. The certificate is mined with the ticket.
//! No wallet clock, readiness message, local neighbor list or fee quote is read.
use super::Ledger;
use crate::codec::Encode;
use crate::crypto::hash;
use crate::output::Role;
use crate::protocol::{OutputId, RETAIN};
use crate::transaction::{FerryRoster, FerrySeat, FerryState, View};
use crate::{Error, Hash, Result, require};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(crate) const SEATS: usize = 128;
pub(crate) const WORK_BITS: u32 = 12;

// The earliest possible schedule is registration at offset 1, draw at 2,
// opening at 3. The last height must remain available for settlement.
pub(crate) fn premium_height(height: u64) -> bool {
    height > RETAIN && height % RETAIN >= 3
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Claim {
    pub slot: u32,
    pub nonce: u32,
}

pub(crate) struct Group {
    pub slot: u32,
    pub plan: Hash,
    pub seats: [FerrySeat; SEATS],
}

impl Group {
    // All nonempty XORs of the seven coordinate directions give 1..127.
    // The miner has no choice over labels, directions or ring shuffling.
    pub fn roster(&self, ledger: &Ledger, normal: u8, side: u8) -> Result<FerryRoster> {
        require(
            (1..=127).contains(&normal) && side < 2,
            "invalid ferry side",
        )?;
        let mut seats = Vec::with_capacity(64);
        for (i, seat) in self.seats.iter().enumerate() {
            if ((i as u8 & normal).count_ones() & 1) as u8 == side {
                require(
                    ledger.ferry_registered(seat.output()),
                    "seat no longer registered",
                )?;
                seats.push(*seat);
            }
        }
        FerryRoster::assemble_with(ledger, seats, self.plan)
    }

    pub fn job(&self, ledger: &Ledger, owner: &[u8]) -> Hash {
        hash(
            b"ferry/issue-job/v1",
            &[
                &ledger.strand().bytes(),
                &ledger.tip(),
                owner,
                &self.slot.to_le_bytes(),
                &self.plan,
            ],
        )
    }
}

pub(crate) fn qualifies(job: Hash, nonce: u32) -> bool {
    let digest = hash(b"ferry/issue-work/v1", &[&job, &nonce.to_le_bytes()]);
    u32::from_be_bytes(digest[..4].try_into().unwrap()).leading_zeros() >= WORK_BITS
}

type Row = (u64, OutputId);
type Bucket = (Row, Hash, [Row; SEATS]);

// Ordinary appends visit new bookings in (height, output ID) order. When
// the 128th member arrives the class completes the next global slot.
// Paid and damaged slots stay in place until the spending period ends.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Index {
    partial: BTreeMap<Hash, Vec<Row>>,
    full: Vec<Arc<Bucket>>,
    paid: BTreeSet<u32>,
    head: usize,
}

impl Index {
    fn add(&mut self, class: Hash, row: Row) {
        let rows = self.partial.entry(class).or_default();
        rows.push(row);
        if rows.len() == SEATS {
            let members = rows.as_slice().try_into().expect("full group");
            self.full.push(Arc::new((row, class, members)));
            rows.clear();
        }
    }

    fn advance(&mut self, intact: impl Fn(OutputId) -> bool) {
        while let Some(group) = self.full.get(self.head) {
            if group.2.iter().all(|&(_, id)| intact(id)) {
                break;
            }
            self.head += 1;
        }
    }

    fn mark_paid(&mut self, slot: u32) {
        self.paid.insert(slot);
        self.head = slot as usize + 1;
    }
}

// Do not remove redeemed records when assigning permanent slot numbers.
// The last member's confirmation position uniquely orders filled buckets.
// Every later registration sorts after all previously completed buckets.
#[cfg(test)]
fn buckets(mut classes: BTreeMap<Hash, Vec<Row>>) -> Vec<Bucket> {
    let mut full = Vec::new();
    for (&class, rows) in &mut classes {
        rows.sort_unstable();
        for group in rows.chunks_exact(SEATS) {
            full.push((group[SEATS - 1], class, group.try_into().unwrap()));
        }
    }
    full.sort_unstable_by_key(|row| row.0);
    full
}

impl Ledger {
    // Called with the block's verified spend ages before any mutation.
    pub(super) fn opening_bookings(
        &self,
        changes: &BTreeMap<OutputId, FerryState>,
    ) -> Result<Vec<(Hash, OutputId)>> {
        let mut rows = Vec::new();
        for (&id, &state) in changes {
            if state == FerryState::Registered {
                rows.push((FerrySeat::for_output(self, id)?.group(), id));
            }
        }
        Ok(rows)
    }

    pub(super) fn record_openings(&mut self, rows: Vec<(Hash, OutputId)>, claim: Option<Claim>) {
        for (class, id) in rows {
            self.openings.add(class, (self.height, id));
        }
        if let Some(claim) = claim {
            self.openings.mark_paid(claim.slot);
        }
        let seats = &self.seats;
        self.openings
            .advance(|id| seats[&id].state() == FerryState::Registered);
    }

    // Rewind is deliberately the slow path. All index entries are derived
    // from the registration records and signed masters of the surviving fork.
    pub(super) fn rebuild_openings(&self) -> Result<Index> {
        let mut result = Index::default();
        let mut order = self
            .seats
            .iter()
            .map(|(&id, s)| (s.height, id))
            .collect::<Vec<_>>();
        order.sort_unstable();
        for row in order {
            result.add(FerrySeat::for_output(self, row.1)?.group(), row);
        }
        result.paid = self
            .masters()
            .rev()
            .take_while(|m| !m.height().is_multiple_of(RETAIN))
            .filter_map(|m| m.opening().map(|c| c.slot))
            .collect();
        if let Some(&slot) = result.paid.last() {
            result.head = slot as usize + 1;
            require(result.head <= result.full.len(), "unbacked opening slot")?;
        }
        result.advance(|id| self.ferry_registered(id));
        Ok(result)
    }

    fn reconstruct(&self, slot: u32, bucket: &Bucket) -> Result<Option<Group>> {
        let ((last, _), group, ids) = bucket;
        let snapshot = last + (5 - last % 4) % 4;
        let seed = snapshot + 1;
        if seed > self.height() || seed / RETAIN != self.height() / RETAIN {
            return Ok(None);
        }
        let freeze = self.block_id(snapshot).ok_or(Error("missing snapshot"))?;
        let draw = self.block_id(seed).ok_or(Error("missing seed"))?;
        let mut members = Vec::with_capacity(SEATS);
        let mut keys = BTreeSet::new();
        let mut records = Vec::new();
        for &(height, id) in ids {
            let seat = FerrySeat::for_output(self, id)?;
            let key = self
                .record(id)
                .ok_or(Error("missing opening receipt"))?
                .public(Role::Ordinary)?
                .compress();
            require(keys.insert(key), "duplicate opening key")?;
            height.encode(&mut records);
            seat.encode(&mut records);
            members.push(seat);
        }
        let plan = hash(
            b"ferry/issue-plan/v1",
            &[
                &self.strand().bytes(),
                &self.period_anchor(),
                group,
                &slot.to_le_bytes(),
                &freeze,
                &draw,
                &records,
            ],
        );
        members.sort_by_cached_key(|s| {
            (
                hash(b"ferry/issue-label/v1", &[&plan, &s.output().bytes()]),
                s.output(),
            )
        });
        Ok(Some(Group {
            slot,
            plan,
            seats: members
                .try_into()
                .map_err(|_| Error("wrong cohort length"))?,
        }))
    }

    pub(crate) fn next_opening(&self) -> Result<Option<Group>> {
        // Leave at least one later master in which a renewal could settle.
        if !premium_height(self.next_height()) || self.seats.len() < SEATS {
            return Ok(None);
        }
        let i = self.openings.head;
        let Some(bucket) = self.openings.full.get(i) else {
            return Ok(None);
        };
        let slot = u32::try_from(i).map_err(|_| Error("opening slot overflow"))?;
        require(
            !self.openings.paid.contains(&slot)
                && bucket.2.iter().all(|&(_, id)| self.ferry_registered(id)),
            "inconsistent opening index",
        )?;
        self.reconstruct(slot, bucket)
    }

    // Wallet reconstruction after a later round. Only the original snapshot
    // and seed are used. Actual rosters must still exclude redeemed seats.
    pub(crate) fn mined_opening(&self, slot: u32) -> Result<Group> {
        require(self.openings.paid.contains(&slot), "unmined ferry opening")?;
        let bucket = self
            .openings
            .full
            .get(slot as usize)
            .ok_or(Error("unknown opening"))?;
        self.reconstruct(slot, bucket)?.ok_or(Error("not seeded"))
    }

    pub(crate) fn check_ferry_opening(
        &self,
        claim: Claim,
        key: &[u8],
        changes: &BTreeMap<OutputId, FerryState>,
    ) -> Result<()> {
        let group = self.next_opening()?.ok_or(Error("no new ferry coverage"))?;
        require(group.slot == claim.slot, "wrong opening slot")?;
        require(
            qualifies(group.job(self, key), claim.nonce),
            "bad opening work",
        )?;
        require(
            group
                .seats
                .iter()
                .all(|s| !changes.contains_key(&s.output())),
            "opening conflicts with redemption",
        )?;
        Ok(())
    }
}

#[test]
fn mined_opening_bucket_order_survives_late_registrations() {
    let row = |h, i| {
        (
            h,
            OutputId {
                height: 1,
                index: i,
            },
        )
    };
    let class = |h, start| (start..start + 128).map(|i| row(h, i)).collect::<Vec<_>>();
    let mut data = BTreeMap::new();
    data.insert([2; 32], class(3, 128));
    data.insert([3; 32], class(3, 0));
    data.insert([1; 32], class(2, 256));
    let before = buckets(data.clone());
    assert_eq!(
        before.iter().map(|r| r.0.1.index).collect::<Vec<_>>(),
        [383, 127, 255]
    );
    data.get_mut(&[1; 32]).unwrap().extend(class(6, 384));
    data.get_mut(&[3; 32]).unwrap().reverse();
    let after = buckets(data);
    assert_eq!(&after[..3], &before);
    assert_eq!(after.len(), 4);
}

#[test]
fn mined_opening_period_limits() {
    assert!(!(0..=RETAIN).any(premium_height));
    for period in 1..=4 {
        let start = period * RETAIN;
        assert!(!premium_height(start + 1));
        assert!(!premium_height(start + 2));
        assert!(premium_height(start + 3));
        assert!(premium_height(start + RETAIN - 1));
        assert!(!premium_height(start + RETAIN));
        let count = (start + 1..=start + RETAIN)
            .filter(|&h| premium_height(h))
            .count();
        assert_eq!(count as u64, crate::amount::PERIOD_PREMIUM_CAP);
    }
}

#[test]
fn mined_opening_million_rows_match_sorted_reference() {
    // Test only the ordering and cursor with synthetic registration positions.
    // This does not generate keys, payments, network traffic or blocks.
    let mut reference = BTreeMap::<Hash, Vec<Row>>::new();
    let mut index = Index::default();
    for i in 0..1_000_000u32 {
        let class = [(i % 3) as u8; 32];
        let row = (
            RETAIN + 1 + u64::from(i / 256),
            OutputId {
                height: 110,
                index: i + 16,
            },
        );
        reference.entry(class).or_default().push(row);
        index.add(class, row);
    }
    for rows in reference.values_mut() {
        rows.reverse();
    }
    let expected = buckets(reference);
    assert_eq!(expected.len(), 7_812);
    assert_eq!(index.partial.values().map(Vec::len).sum::<usize>(), 64);
    assert!(expected.iter().eq(index.full.iter().map(AsRef::as_ref)));
    let damaged = expected
        .iter()
        .step_by(11)
        .map(|g| g.2[27].1)
        .collect::<BTreeSet<_>>();
    for slot in 0..expected.len() {
        if slot % 11 != 0 {
            index.advance(|id| !damaged.contains(&id));
            assert_eq!(index.head, slot);
            index.mark_paid(slot as u32);
        }
    }
    index.advance(|id| !damaged.contains(&id));
    assert_eq!(index.head, expected.len());
    assert_eq!(index.paid.len() + damaged.len(), expected.len());
    println!(
        "1,000,000 synthetic rows. All 7,812 slots match sorting. 64 seats in partial groups."
    );
    println!(
        "Skipped {} damaged groups. Paid {} distinct slots.",
        damaged.len(),
        index.paid.len()
    );
}

#[cfg(test)]
pub(crate) fn check_cached_slots(view: &Ledger) -> Result<()> {
    assert!(view.openings == view.rebuild_openings()?);
    Ok(())
}

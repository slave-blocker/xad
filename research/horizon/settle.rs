//! Test format, independent of production codecs. Accept only the
//! original one-input old-receipt experiment and public integer boundary.
use super::*;

pub(super) struct Candidate {
    pub header: Vec<u8>,
    pub payments: Vec<Vec<u8>>,
    pub reward: Vec<u8>,
    pub leaf: Hash,
    pub peak: usize,
    pub(super) batch: Hash,
}

fn summary(header: &mut Vec<u8>, raw: &[u8], images: &[Compressed]) {
    hash(b"slave", &[raw]).encode(header);
    (images.len() as u16).encode(header);
    (images.len() as u32).encode(header);
    for image in images {
        image.encode(header);
    }
}

// This capability is local to the test harness. An independent wallet
// would reconstruct the candidate and run this check in its own process.
pub(super) struct Permit<'a> {
    solved: Hash,
    ticket: &'a BoundTicket,
    candidate: &'a Candidate,
}

impl Permit<'_> {
    pub fn for_batch(&self, batch: &Batch) -> Result<Hash> {
        require(self.candidate.batch == batch.root, "different payment set")?;
        Ok(self.solved)
    }
}

impl Candidate {
    pub fn check<'a>(
        &'a self,
        ticket: &'a BoundTicket,
        parent: Hash,
        vm: &mut RandomX,
    ) -> Result<Permit<'a>> {
        let solved = ticket.check(Strand::new(0)?, parent, self.leaf, vm)?;
        Ok(Permit {
            solved,
            ticket,
            candidate: self,
        })
    }

    pub fn assemble(
        batch: &Batch,
        rows: &[Hash],
        items: &[full::Item<'_>],
        images: &[Compressed],
        mode: Release,
        parent: Hash,
    ) -> Result<Self> {
        let n = batch.entries;
        require(
            n == rows.len() && n == items.len() && n == images.len(),
            "wrong body count",
        )?;
        let strand = Strand::new(0)?;
        let height = FIRST;
        let mut header = vec![0x21, mode as u8];
        strand.encode(&mut header);
        height.encode(&mut header);
        0u64.encode(&mut header); // fixture timestamp
        batch.epoch.encode(&mut header);
        (n as u16).encode(&mut header);
        let seed = hash(b"lab/horizon/start/v1", &[&header, &parent]);
        let (nonces, tip) = chain::link(seed, rows)?;
        require(
            chain::check_links(seed, rows, &nonces)? == tip,
            "invalid chain",
        )?;
        header.extend(nonces);
        let reward_value = subsidy(height)
            .checked_add(batch.fees)
            .ok_or(Error("fee overflow"))?;
        reward_value.encode(&mut header);
        let reward = Slave::rewards(
            height,
            strand,
            Account::generate(&mut OsRng).address(),
            reward_value,
            DecimalScale::at_height(height),
            &mut OsRng,
        )?
        .bytes();
        Slave::from_bytes(&reward)?.check_coinbase(strand, reward_value)?;
        let payments = full::Slave::pack(height, items)?;
        ((payments.len() + 1) as u32).encode(&mut header);
        let mut first = 0;
        let mut peak = 0;
        for data in &payments {
            let slave = full::Slave::read(data)?;
            let end = first + slave.items.len();
            require(slave.height == height && end <= n, "wrong payment slave")?;
            for (decoded, original) in slave.items.iter().zip(&items[first..end]) {
                require(
                    decoded.kind == original.kind
                        && decoded.payment == original.payment
                        && decoded.proof == original.proof,
                    "changed item",
                )?;
            }
            summary(&mut header, data, &images[first..end]);
            peak = peak.max(data.len());
            first = end;
        }
        require(first == n, "missing payments")?;
        summary(&mut header, &reward, &[]);
        let leaf = hash(
            b"lab/horizon/candidate/v1",
            &[&header, &parent, &tip, &batch.root],
        );
        Ok(Self {
            header,
            payments,
            reward,
            leaf,
            peak,
            batch: batch.root,
        })
    }

    pub fn body_bytes(&self) -> usize {
        self.payments.iter().map(Vec::len).sum()
    }
}

pub(super) fn initial(h: u64) -> Result<PoolLedger> {
    let mut ledger = PoolLedger::default();
    for at in 1..h {
        advance(&mut ledger, at, 0, 0)?;
    }
    Ok(ledger)
}

fn numeric(ledger: &PoolLedger, height: u64, moved: u64, fees: u64) -> Result<MasterPool> {
    let prior = previous_period(height);
    let carry = if height == prior + 1 {
        0
    } else {
        ledger
            .pool_balance(height - 1)
            .ok_or(Error("missing carry"))?
    };
    let credit = subsidy(height)
        .checked_add(carry)
        .and_then(|v| v.checked_add(moved))
        .ok_or(Error("pool overflow"))?;
    let entries = [(prior, moved), (height - 1, carry)];
    let mut raw = credit.bytes();
    let count = entries.iter().filter(|(_, v)| *v > 0).count() as u32;
    (0x80000000u32 | count).encode(&mut raw);
    fees.encode(&mut raw);
    for (h, v) in entries {
        if v != 0 {
            h.encode(&mut raw);
            v.encode(&mut raw);
        }
    }
    MasterPool::from_bytes(&raw)
}

fn advance(ledger: &mut PoolLedger, h: u64, moved: u64, fees: u64) -> Result<()> {
    let pool = numeric(ledger, h, moved, fees)?;
    ledger.apply_amounts(h, pool.created(), pool.fees(), pool.deductions())
}

fn message(raw: &[u8]) -> Hash {
    hash(b"lab/horizon/master/v1", &[raw])
}

pub(super) fn signed(
    permit: &Permit,
    winner: &chain::Winner,
    batch: &Batch,
    total: masks::Amount,
    before: &PoolLedger,
) -> Result<Vec<u8>> {
    require(
        permit.ticket.bytes() == winner.ticket.bytes(),
        "different winning ticket",
    )?;
    let candidate = permit.candidate;
    let seal = Settlement::issue(permit.for_batch(batch)?, total)?;
    let pool = numeric(before, FIRST, seal.total, batch.fees)?;
    let mut raw = candidate.header.clone();
    winner.ticket.encode(&mut raw);
    seal.encode(&mut raw);
    pool.encode(&mut raw);
    winner.sign(message(&raw)).encode(&mut raw);
    Ok(raw)
}

// The caller reconstructed the candidate header from validated rows and
// checked the work. Compare exactly before touching accounting state.
pub(super) fn accept(
    master: &[u8],
    permit: &Permit,
    batch: &Batch,
    ledger: &mut PoolLedger,
) -> Result<u64> {
    let candidate = permit.candidate;
    let ticket = permit.ticket;
    let solved = permit.for_batch(batch)?;
    let mut r = Reader::new(master);
    require(
        r.take(candidate.header.len())? == candidate.header,
        "wrong summary",
    )?;
    let expected = ticket.bytes();
    require(r.take(expected.len())? == expected, "different ticket")?;
    let seal = Settlement::decode(&mut r)?;
    let pool = MasterPool::decode(&mut r)?;
    let signed = &master[..master.len() - r.remaining()];
    let proof = Proof::decode(&mut r)?;
    require(r.remaining() == 0, "trailing bytes")?;
    ticket.verify(message(signed), proof)?;
    let n = batch.entries as u64;
    require(
        (n * CENT..=n * (MINER_SHARE - CENT)).contains(&seal.total),
        "outside batch bounds",
    )?;
    seal.ordinary(solved, batch.sum.ordinary)?;
    seal.exact(batch.sum.audit)?;
    let expected_pool = numeric(ledger, FIRST, seal.total, batch.fees)?;
    require(pool.bytes() == expected_pool.bytes(), "incorrect migration")?;
    ledger.apply_amounts(FIRST, pool.created(), pool.fees(), pool.deductions())?;
    Ok(seal.total)
}

#[test]
fn accounting_forks_do_not_change_the_schedule() -> Result<()> {
    let mut base = initial(CUT)?;
    let mut fork = base.clone();
    let opening = base.pool_balance(RETAIN).unwrap();
    let before = base.supply();
    assert!(advance(&mut base, CUT, opening + 1, 0).is_err());
    assert!(base == fork);
    let moved = 50 * CENT;
    advance(&mut base, CUT, moved, 50 * TICK)?;
    advance(&mut fork, CUT, 0, 0)?;
    assert_eq!(base.supply().issued, fork.supply().issued);
    assert_eq!(
        base.supply().expired + u128::from(moved),
        fork.supply().expired
    );
    assert_eq!(base.supply().remaining, fork.supply().remaining + moved);
    assert_eq!(
        base.supply().issued,
        before.issued + u128::from(subsidy(CUT))
    );
    assert!(base.pool_balance(RETAIN).is_none());
    let saved = base.clone();
    assert!(
        base.apply_amounts(CUT + 1, subsidy(CUT + 1) + CENT, 0, [(RETAIN, CENT)])
            .is_err()
    );
    assert!(base == saved);
    Ok(())
}

// No secret inputs, payment proofs, or test signatures. Check the
// integer supply invariant independently of the submitted commitments.
#[test]
fn public_pool_limit_survives_three_cuts_and_reorgs() -> Result<()> {
    use crate::{amount::RETAINED_LIMIT, protocol::issued_at};
    let mut ledger = initial(CUT)?;
    for cut in [CUT, CUT + RETAIN, CUT + 2 * RETAIN] {
        let old = cut - RETAIN;
        let outstanding = ledger.pool_balance(old).unwrap();
        let carry = ledger.pool_balance(cut - 1).unwrap();
        let reward = subsidy(cut);
        let before = ledger.clone();
        let supply = before.supply();
        let moved = 64 * CENT;
        let fees = 64 * TICK;
        let credit = carry + moved + reward;
        let ok = [(old, moved), (cut - 1, carry)];
        let extra = [(old, moved + 1), (cut - 1, carry)];
        let partial = [(old, moved), (cut - 1, carry - 1)];
        let reversed = [ok[1], ok[0]];
        let duplicate = [ok[0], ok[0]];
        let wrong = [(old + 1, moved), ok[1]];
        for (total, fee, entries) in [
            (credit + 1, fees, ok),
            (credit - 1, fees, ok),
            (credit, fees, extra),
            (credit - 1, fees, partial),
            (credit, fees, reversed),
            (credit, fees, duplicate),
            (credit, fees, wrong),
            (credit, carry + moved + 1, ok),
        ] {
            assert!(ledger.apply_amounts(cut, total, fee, entries).is_err());
            assert!(ledger == before);
        }
        // Try three mutually exclusive endings to the same period.
        for value in [0, moved, outstanding] {
            let mut fork = before.clone();
            advance(&mut fork, cut, value, fees.min(value))?;
            let paid = fork.supply();
            let live = u128::from(carry) + u128::from(reward) + u128::from(value);
            let ceiling = u128::from(RETAINED_LIMIT);
            assert_eq!(paid.issued, issued_at(cut));
            assert_eq!(
                paid.expired - supply.expired,
                u128::from(outstanding - value)
            );
            assert_eq!(paid.reduced - supply.reduced, live.saturating_sub(ceiling));
            assert_eq!(u128::from(paid.remaining), live.min(ceiling));
            assert_eq!(
                paid.issued,
                u128::from(paid.remaining) + paid.expired + paid.reduced
            );
            assert_eq!(fork.pool_balance(old), None);
            if value == outstanding {
                assert!(paid.reduced > supply.reduced);
                ledger = fork;
            }
        }
        if cut < CUT + 2 * RETAIN {
            for at in (cut + 1)..(cut + RETAIN) {
                advance(&mut ledger, at, 0, 0)?;
            }
        }
    }
    Ok(())
}

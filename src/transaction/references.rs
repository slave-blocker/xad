//! A ring is a sorted set of 16 outputs in one source period. Keep each
//! low 24-bit part and rank the ordered high bytes together.
use super::*;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::protocol::{FIRST_PAYMENT_INDEX, RETAIN};

// PaymentProof::read enforces this lower bound per credit, even for
// renewals. Reserve every reward slot plus an entire block of credits.
pub(super) const MIN_CREDIT_BYTES: usize = 4096;
const SLOTS: u32 = crate::amount::SLOTS_PER_MASTER as u32;
const _: () =
    assert!(FIRST_PAYMENT_INDEX as usize + MAX_BLOCK_BYTES / MIN_CREDIT_BYTES <= SLOTS as usize);
const WORDS: u64 = RETAIN * SLOTS as u64;
const HIGHS: usize = WORDS.div_ceil(1 << 24) as usize;
const RANK_BYTES: usize = 10;
pub(super) const BYTES: usize = 3 * RING_SIZE + RANK_BYTES;

// Adding the position turns nondecreasing high bytes into a strictly
// increasing subset of 0..190. Its colexicographic rank fits in 76 bits.
const DOMAIN: usize = HIGHS + RING_SIZE - 1;
const LIMIT: u128 = choose(DOMAIN, RING_SIZE);
const _: () = assert!(WORDS <= u32::MAX as u64 && LIMIT < 1 << (8 * RANK_BYTES));

const fn choose(n: usize, k: usize) -> u128 {
    if n < k {
        return 0;
    }
    let mut value = 1;
    let mut i = 1;
    while i <= k {
        value = value * (n + 1 - i) as u128 / i as u128;
        i += 1;
    }
    value
}

pub(super) fn encode(ids: &References, start: u64, out: &mut Vec<u8>) {
    // An invalid in-memory order or out-of-period ID must never alias
    // a valid ring through ranking or narrowing.
    if !ids.windows(2).all(|p| p[0] < p[1])
        || !ids
            .iter()
            .all(|id| (start + 1..=start + RETAIN).contains(&id.height) && id.index < SLOTS)
    {
        out.extend_from_slice(&[0xff; BYTES]);
        return;
    }
    let mut rank = 0u128;
    for (i, id) in ids.iter().enumerate() {
        let word = (id.height - start - 1) as u32 * SLOTS + id.index;
        out.extend_from_slice(&word.to_le_bytes()[..3]);
        rank += choose((word >> 24) as usize + i, i + 1);
    }
    out.extend_from_slice(&rank.to_le_bytes()[..RANK_BYTES]);
}

pub(super) fn decode(input: &mut Reader<'_>, start: u64) -> Result<References> {
    let low = input.take(3 * RING_SIZE)?;
    let mut bytes = [0; 16];
    bytes[..RANK_BYTES].copy_from_slice(input.take(RANK_BYTES)?);
    let mut rank = u128::from_le_bytes(bytes);
    require(rank < LIMIT, "invalid ring rank")?;

    let mut ids = [OutputId {
        height: 0,
        index: 0,
    }; RING_SIZE];
    let mut top = DOMAIN;
    for i in (0..RING_SIZE).rev() {
        // Find the greatest x with C(x, i+1) <= rank. The search stops
        // by x=i and the next x must be smaller, at most 190 steps total.
        top -= 1;
        while choose(top, i + 1) > rank {
            top -= 1;
        }
        rank -= choose(top, i + 1);
        let mut bytes = [0; 4];
        bytes[..3].copy_from_slice(&low[3 * i..3 * i + 3]);
        bytes[3] = (top - i) as u8;
        let word = u32::from_le_bytes(bytes);
        require(u64::from(word) < WORDS, "ring reference outside period")?;
        ids[i] = OutputId {
            height: start + 1 + u64::from(word / SLOTS),
            index: word % SLOTS,
        };
    }
    // A swap action identifies its lock by slot. Reject duplicate IDs
    // before resolving that slot so re-encoding cannot change the tag.
    require(
        ids.windows(2).all(|pair| pair[0] < pair[1]),
        "unordered or duplicate ring member",
    )?;
    Ok(ids)
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/transaction/references.rs");

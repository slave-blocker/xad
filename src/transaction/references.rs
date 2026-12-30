//! A ring is a sorted set of 16 outputs in one source period. Keep each
//! low 24-bit part and rank the ordered high bytes together.
use super::*;
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::protocol::{FIRST_PAYMENT_INDEX, RETAIN};
use renewal::LANES;

// PaymentProof::read enforces this lower bound per credit, even for
// renewals. Reserve every reward slot plus an entire block of credits.
pub(super) const MIN_CREDIT_BYTES: usize = 4096;
const SLOTS: u32 = 8_448;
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

// A completed ferry uses four distinct rings, each exactly 16 times.
// The directory is sorted, but the two-bit indices preserve signing order.
const _: () = assert!(LANES == 4 && BATCH_SIZE.is_multiple_of(4));

pub(super) fn encode_batch(inputs: &[Input], start: u64, out: &mut Vec<u8>) {
    let mut rings: Vec<_> = inputs.iter().map(|input| &input.ids).collect();
    rings.sort_unstable();
    rings.dedup();
    for ring in &rings {
        encode(ring, start, out);
    }
    for group in inputs.chunks_exact(4) {
        let mut byte = 0;
        for (i, input) in group.iter().enumerate() {
            let lane = rings
                .binary_search_by(|ring| (*ring).cmp(&input.ids))
                .expect("ring in directory");
            byte |= (lane as u8) << (2 * i);
        }
        out.push(byte);
    }
}

pub(super) fn decode_batch(input: &mut Reader<'_>, start: u64) -> Result<Vec<References>> {
    let rings = (0..LANES)
        .map(|_| decode(input, start))
        .collect::<Result<Vec<_>>>()?;
    require(
        rings.windows(2).all(|p| p[0] < p[1]),
        "unordered ferry rings",
    )?;
    let mut counts = [0; LANES];
    let mut ids = Vec::with_capacity(BATCH_SIZE);
    for &byte in input.take(BATCH_SIZE / 4)? {
        for i in 0..4 {
            let lane = usize::from((byte >> (2 * i)) & 3);
            counts[lane] += 1;
            ids.push(rings[lane]);
        }
    }
    require(counts == [RING_SIZE; LANES], "incomplete renewal ring")?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::MAX_HEIGHT;

    #[test]
    fn ring_rank_has_a_fixed_little_endian_encoding() -> Result<()> {
        let ids = std::array::from_fn(|i| OutputId {
            height: 1 + (RETAIN - 1) * i as u64 / 15,
            index: [0, 255, 256, 8_447][i % 4],
        });
        let mut wire = Vec::new();
        encode(&ids, 0, &mut wire);
        // The last member occupies the very last slot in the period.
        // Follow its low 24 bits with the independently calculated rank.
        assert_eq!(
            &wire[45..],
            &[
                0xff, 0xff, 0x05, 0xc0, 0x0c, 0x81, 0x8c, 0xac, 0x9c, 0x40, 0x34, 0x66, 0x0e
            ]
        );
        assert_eq!(decode(&mut Reader::new(&wire), 0)?, ids);
        Ok(())
    }

    #[test]
    fn every_period_includes_its_first_and_last_slots() -> Result<()> {
        for period in 0..MAX_HEIGHT / RETAIN {
            let start = period * RETAIN;
            let mut ids = std::array::from_fn(|i| OutputId {
                height: start + 1,
                index: i as u32,
            });
            ids[RING_SIZE - 1] = OutputId {
                height: start + RETAIN,
                index: SLOTS - 1,
            };
            let mut wire = Vec::new();
            encode(&ids, start, &mut wire);
            assert_eq!(wire.len(), 58);
            assert_eq!(decode(&mut Reader::new(&wire), start)?, ids);
            assert!(decode(&mut Reader::new(&wire[1..]), start).is_err());
            for index in [1u32, 2] {
                wire[..3].copy_from_slice(&index.to_le_bytes()[..3]);
                assert_eq!(
                    decode(&mut Reader::new(&wire), start),
                    Err(Error("unordered or duplicate ring member"))
                );
            }
            wire[3 * RING_SIZE..].copy_from_slice(&LIMIT.to_le_bytes()[..RANK_BYTES]);
            assert!(decode(&mut Reader::new(&wire), start).is_err());
            for (height, index) in [(start, 0), (start + RETAIN + 1, 0), (start + 1, SLOTS)] {
                ids[0] = OutputId { height, index };
                wire.clear();
                encode(&ids, start, &mut wire);
                assert!(decode(&mut Reader::new(&wire), start).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn high_bytes_repeat_jump_and_reach_the_last_bucket() -> Result<()> {
        let id = |word: u32| OutputId {
            height: 1 + u64::from(word / SLOTS),
            index: word % SLOTS,
        };
        // Exercise all 175 buckets, including every carry between them.
        for bucket in 0..HIGHS {
            let at = (bucket as u32) << 24;
            for base in [at.saturating_sub(8), at] {
                let mut ids = std::array::from_fn(|i| id(base + i as u32));
                let mut wire = Vec::new();
                encode(&ids, 0, &mut wire);
                assert_eq!(decode(&mut Reader::new(&wire), 0)?, ids);
                if bucket == HIGHS - 1 && base == at {
                    assert_eq!(
                        &wire[3 * RING_SIZE..],
                        &(LIMIT - 1).to_le_bytes()[..RANK_BYTES]
                    );
                    wire[3 * (RING_SIZE - 1)..3 * RING_SIZE]
                        .copy_from_slice(&WORDS.to_le_bytes()[..3]);
                    assert_eq!(
                        decode(&mut Reader::new(&wire), 0),
                        Err(Error("ring reference outside period"))
                    );
                }
                ids.swap(0, 1);
                wire.clear();
                encode(&ids, 0, &mut wire);
                assert!(decode(&mut Reader::new(&wire), 0).is_err());
            }
        }
        // Every member in a different bucket, with decreasing low bytes.
        let ids = std::array::from_fn(|i| id(((10 * i as u32 + 1) << 24) - i as u32 - 1));
        let mut wire = Vec::new();
        encode(&ids, 0, &mut wire);
        assert_eq!(decode(&mut Reader::new(&wire), 0)?, ids);
        Ok(())
    }

    #[test]
    fn ferry_directory_has_one_encoding_for_each_passenger_order() -> Result<()> {
        let inputs: Vec<_> = (0..BATCH_SIZE)
            .map(|i| Input {
                ids: std::array::from_fn(|j| OutputId {
                    height: 1 + ((3 * i + 2) % LANES) as u64,
                    index: FIRST_PAYMENT_INDEX + j as u32,
                }),
                action: Action::Ordinary,
                serial: None,
                image: Point::IDENTITY,
                pseudo: Point::IDENTITY,
                conversion: None,
            })
            .collect();
        let mut bytes = Vec::new();
        encode_batch(&inputs, 0, &mut bytes);
        assert_eq!(bytes.len(), 248);
        let decoded = decode_batch(&mut Reader::new(&bytes), 0)?;
        assert!(decoded.iter().eq(inputs.iter().map(|input| &input.ids)));

        let mut duplicate = bytes.clone();
        let len = BYTES;
        duplicate.copy_within(..len, len);
        assert_eq!(
            decode_batch(&mut Reader::new(&duplicate), 0),
            Err(Error("unordered ferry rings"))
        );
        assert!(decode_batch(&mut Reader::new(&bytes[..bytes.len() - 1]), 0).is_err());
        bytes[LANES * len] ^= 1;
        assert_eq!(
            decode_batch(&mut Reader::new(&bytes), 0),
            Err(Error("incomplete renewal ring"))
        );
        Ok(())
    }
}

//! Each row is a partition of disjoint ferries. Labels are ranks in the
//! oldest-first, hash-tiebroken queue for ONE compatible source category.
use super::{BATCH_SIZE, Hash, hash};
use std::collections::BTreeSet;

pub(super) type Block = [usize; BATCH_SIZE];

pub(super) fn partitions(n: usize, seed: Hash) -> Vec<Vec<Block>> {
    match n {
        0..64 => Vec::new(),
        64 => vec![vec![std::array::from_fn(|i| i)]],
        65 => (0..65)
            .rev()
            .map(|omit| vec![std::array::from_fn(|i| i + usize::from(i >= omit))])
            .collect(),
        127 | 128 | 256 | 512 | 4096 => affine_planes(n),
        _ => balanced(n, seed),
    }
}

// A point is a vector of base-q digits. Put the primary group number
// in the low digit so normal 1 recovers the oldest-first partition.
// Each direction occurs once by fixing its lowest nonzero digit to 1.
fn affine_planes(n: usize) -> Vec<Vec<Block>> {
    let size = n.max(128);
    let q = size / BATCH_SIZE;
    let mut rows = Vec::new();
    for normal in 1..size {
        let mut first = normal;
        while first % q == 0 {
            first /= q;
        }
        if first % q != 1 {
            continue;
        }
        let mut sides = vec![Vec::new(); q];
        for i in 0..n {
            let point = (i % BATCH_SIZE) * q + i / BATCH_SIZE;
            sides[dot(normal, point, q)].push(i);
        }
        // At n=127 the last binary point is absent. Discard the one
        // short side in each direction and keep the other 64.
        rows.push(
            sides
                .into_iter()
                .filter_map(|side| side.try_into().ok())
                .collect(),
        );
    }
    rows
}

fn dot(mut normal: usize, mut point: usize, q: usize) -> usize {
    if q == 2 {
        return ((normal & point).count_ones() % 2) as usize;
    }
    let mut sum = 0;
    while normal != 0 {
        sum ^= product(normal % q, point % q, q);
        normal /= q;
        point /= q;
    }
    sum
}

// Polynomial arithmetic over GF(2). For degrees 2, 3 and 6 the
// irreducible polynomial x^degree + x + 1 has bit pattern q | 3.
fn product(mut a: usize, mut b: usize, q: usize) -> usize {
    let mut out = 0;
    while b != 0 {
        if b & 1 == 1 {
            out ^= a;
        }
        b >>= 1;
        a <<= 1;
        if a >= q {
            a ^= q | 3;
        }
    }
    out
}

// Bound work for arbitrary populations. Each pass seats the least covered
// outputs first. A prefix of this order preserves max(count)-min(count) <= 1.
// Reject a duplicate pass as a unit so the invariant survives retries.
fn balanced(n: usize, seed: Hash) -> Vec<Vec<Block>> {
    let mut counts = vec![0u8; n];
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    let limit = if n < 128 { 64 } else { 16 };
    let mut order: Vec<_> = (0..n).collect();
    for pass in 0..limit {
        for attempt in 0..8 {
            if pass != 0 {
                order.sort_by_cached_key(|&i| {
                    let tie = hash(
                        b"ferry/balance/v1",
                        &[&seed, &[pass, attempt], &(i as u64).to_le_bytes()],
                    );
                    (counts[i], tie, i)
                });
            }
            let row = order
                .chunks_exact(BATCH_SIZE)
                .map(|ids| {
                    let mut block: Block = ids.try_into().expect("full ferry");
                    block.sort_unstable();
                    block
                })
                .collect::<Vec<_>>();
            if row.iter().any(|block| seen.contains(block)) {
                continue;
            }
            for block in &row {
                seen.insert(*block);
                for &i in block {
                    counts[i] += 1;
                }
            }
            rows.push(row);
            break;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ledger::FERRY_CHOICES;

    fn check(n: usize, rows: &[Vec<Block>]) -> Vec<usize> {
        let mut counts = vec![0usize; n];
        let mut seen = BTreeSet::new();
        assert!(rows.len() <= FERRY_CHOICES);
        for row in rows {
            assert_eq!(row.len(), n / BATCH_SIZE);
            let mut used = BTreeSet::new();
            for block in row {
                assert!(seen.insert(block));
                assert!(block.windows(2).all(|p| p[0] < p[1]));
                for &i in block {
                    assert!(used.insert(i));
                    counts[i] += 1;
                }
            }
        }
        counts
    }

    #[test]
    fn ferry_exact_designs_count_every_pair() {
        for (n, b, r, lambda) in [
            (64, 1, 1, 1),
            (65, 65, 64, 63),
            (127, 127, 64, 32),
            (128, 254, 127, 63),
            (256, 340, 85, 21),
            (512, 584, 73, 9),
            (4096, 4160, 65, 1),
        ] {
            let rows = partitions(n, [1; 32]);
            assert_eq!(rows.iter().flatten().count(), b);
            assert_eq!(check(n, &rows), vec![r; n]);
            let mut pairs = vec![vec![0u8; n]; n];
            for block in rows.iter().flatten() {
                for &i in block {
                    for &j in block {
                        pairs[i][j] += 1;
                    }
                }
            }
            for (i, row) in pairs.iter().enumerate() {
                for (j, &count) in row.iter().enumerate() {
                    assert_eq!(count, if i == j { r as u8 } else { lambda });
                }
            }
        }
    }

    #[test]
    fn ferry_eight_absent_affine_basis_points_can_block_every_choice() {
        // For q=2 the point label is a bit rotation of the seat index.
        // Zero and the seven unit vectors therefore form an affine basis.
        let rows = partitions(128, [0; 32]);
        let basis = [0, 1, 2, 4, 8, 16, 32, 64];
        let available = |absent: &[usize]| {
            rows.iter()
                .flatten()
                .filter(|block| block.iter().all(|i| !absent.contains(i)))
                .count()
        };
        assert_eq!(available(&basis), 0);
        for i in 0..basis.len() {
            let mut seven = basis.to_vec();
            seven.remove(i);
            assert_eq!(available(&seven), 1);
        }
    }

    #[test]
    fn ferry_arbitrary_sizes_balance_seats_and_keep_primary_priority() {
        for n in (66..127).chain([129, 130, 150, 191, 192, 193, 255, 256, 511, 1024, 2048]) {
            let rows = partitions(n, [7; 32]);
            assert_eq!(rows, partitions(n, [7; 32]));
            assert!(rows.len() >= 3);
            assert!(
                rows[0]
                    .iter()
                    .flatten()
                    .copied()
                    .eq(0..n / BATCH_SIZE * BATCH_SIZE)
            );
            let counts = check(n, &rows);
            assert!(*counts.iter().min().unwrap() > 0);
            assert!(counts.iter().max().unwrap() - counts.iter().min().unwrap() <= 1);
        }
    }
}

#[cfg(test)]
mod comparison {
    use super::super::{Candidate, FerryRound};
    use super::*;
    use crate::codec::Encode;
    use crate::protocol::OutputId;

    fn mask(ids: &[OutputId]) -> u128 {
        ids.iter().fold(0, |bits, id| bits | (1u128 << id.index))
    }

    // Reproduce the preceding policy for 128 equally old registrations.
    // There are no left-over seats to prioritize in this population.
    fn previous(id: Hash, seats: &[Candidate]) -> Vec<u128> {
        let mut blocks = Vec::new();
        for index in 0..3 {
            let key = if index == 0 {
                id
            } else {
                hash(b"ferry/alternative/v1", &[&id, &[index]])
            };
            let mut list = seats.to_vec();
            list.sort_by_cached_key(|seat| {
                (
                    hash(
                        b"ferry/shuffle/v1",
                        &[&key, &seat.group, &seat.output.bytes()],
                    ),
                    seat.output,
                )
            });
            for half in list.chunks_exact(BATCH_SIZE) {
                blocks.push(mask(&half.iter().map(|s| s.output).collect::<Vec<_>>()));
            }
        }
        blocks
    }

    fn trial(blocks: &[u128], absent: u128) -> (usize, u32) {
        let mut ready = 0;
        let mut covered = 0u128;
        for &block in blocks {
            if block & absent == 0 {
                ready += 1;
                covered |= block;
            }
        }
        (ready, covered.count_ones())
    }

    #[test]
    fn ferry_design_comparison() {
        let seats: Vec<_> = (0..128)
            .map(|index| Candidate {
                group: [9; 32],
                output: OutputId { height: 1, index },
                registered: 1,
            })
            .collect();
        let seed = [2; 32];
        let old = previous(seed, &seats);
        let round = FerryRound::partition(seed, 2, seats);
        let new: Vec<_> = round
            .partitions
            .iter()
            .flat_map(|p| p.groups.iter().map(|ids| mask(ids)))
            .collect();
        assert_eq!(&old[..2], &new[..2]);
        assert_eq!((old.len(), new.len()), (6, 254));

        // One collector sees every online passenger. Count the union of
        // all ready alternatives before selecting any payment.
        for missing in [0, 1, 2, 4, 6, 8, 12, 16] {
            let mut departures = [0; 2];
            let mut coverage = [0; 2];
            for sample in 0..1024u32 {
                let mut absent = 0u128;
                let mut draw = 0u32;
                while absent.count_ones() < missing {
                    let bytes = hash(
                        b"ferry/dropout-sample/v1",
                        &[&sample.to_le_bytes(), &draw.to_le_bytes()],
                    );
                    absent |= 1u128 << (bytes[0] & 127);
                    draw += 1;
                }
                for (i, blocks) in [&old, &new].into_iter().enumerate() {
                    let (ready, seats) = trial(blocks, absent);
                    if i == 1 && missing <= 2 {
                        assert_eq!(ready, [254, 127, 63][missing as usize]);
                        assert_eq!(seats, 128 - missing);
                    }
                    departures[i] += usize::from(ready > 0);
                    coverage[i] += seats;
                }
            }
            println!(
                "absent={missing}   trials with a full roster={departures:?}   covered seat observations={coverage:?}"
            );
        }
    }
}

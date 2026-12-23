//! Keep every renewal input and every member of every ring in the
//! previous 16-month interval on the transaction's strand.
use super::*;

pub(super) fn previous_only(at: u64, rings: &[References]) -> Result<()> {
    let end = previous_period(at);
    require(
        end >= RETAIN && !rings.is_empty(),
        "no previous-period inputs",
    )?;
    let first = end - RETAIN + 1;
    for ring in rings {
        validate_references(ring, at)?;
        require(
            ring.iter().all(|id| (first..=end).contains(&id.height)),
            "renewal crosses input periods",
        )?;
    }
    Ok(())
}

#[cfg(test)]
fn calendar(start: u64, index: u32) -> References {
    std::array::from_fn(|j| OutputId {
        height: start + j as u64 * crate::protocol::BLOCKS_PER_MONTH + 1,
        index: FIRST_PAYMENT_INDEX + index,
    })
}

#[test]
fn separate_inputs_and_mixed_rings_are_rejected() -> Result<()> {
    for number in 1..=4 {
        let boundary = RETAIN * number;
        let at = boundary + RETAIN;
        let old = calendar(boundary - RETAIN, 0);
        let another_old = calendar(boundary - RETAIN, 1);
        let new = calendar(boundary, 2);
        // All three rings independently pass the ordinary age/month rules.
        for ring in [&old, &another_old, &new] {
            validate_references(ring, at)?;
        }
        previous_only(at, &[old, another_old])?;
        assert!(previous_only(at, &[old, new]).is_err());
        assert!(previous_only(at, &[new, old]).is_err());
        assert!(previous_only(at, &[new]).is_err());
        assert!(previous_only(at, &[]).is_err());
        for pos in 0..RING_SIZE {
            let mut mixed = old;
            mixed[pos] = new[pos];
            mixed.sort_unstable();
            validate_references(&mixed, at)?;
            assert!(previous_only(at, &[mixed]).is_err());
            assert!(previous_only(at, &[another_old, mixed]).is_err());
        }
    }
    Ok(())
}

#[test]
fn eligibility_moves_only_after_the_cut() -> Result<()> {
    assert!(previous_only(RETAIN, &[calendar(0, 0)]).is_err());
    for number in 1..=4 {
        let boundary = RETAIN * number;
        let at = boundary + RETAIN;
        let mut old = calendar(boundary - RETAIN, 0);
        old[RING_SIZE - 1].height = boundary;
        let new = calendar(boundary, 1);
        previous_only(at, &[old])?;
        assert!(previous_only(at, &[new]).is_err());
        assert!(previous_only(at + 1, &[old]).is_err());
        previous_only(at + 1, &[new])?;
    }
    Ok(())
}

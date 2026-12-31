//! A public replay also checks the state that would validate the next
//! master. A different tentative matching can still be valid after a cut.
use super::{Input, Origin, Trail, records::Frame};
use crate::{Result, require};

fn same_totals(a: &Frame, b: &Frame) -> bool {
    if a.height != b.height
        || a.reward != b.reward
        || a.prover != b.prover
        || a.debit != b.debit
        || a.groups.len() != b.groups.len()
    {
        return false;
    }
    // A widening flag describes the calculation available at the time.
    // It may change when the old evidence is gone. It is never a limit.
    a.groups.iter().zip(&b.groups).all(|(left, right)| {
        left.end == right.end
            && left.private_max == right.private_max
            && left.prepaid == right.prepaid
            && left.available == right.available
            && left.unreserved == right.unreserved
            && left.runs == right.runs
    })
}

impl Trail {
    fn covers(&self, frame: &Frame) -> bool {
        for ordinal in 0..frame.groups.len() {
            let tx = frame.payment(ordinal);
            let payment = Origin::payment(frame.height, ordinal);
            for index in 0..tx.count() {
                let input = Input {
                    payment,
                    index: index as u8,
                };
                if !tx
                    .row(index)
                    .iter()
                    .any(|id| self.assigned.get(id) == Some(&input))
                {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn check_replay(&self, replay: &Self) -> Result<()> {
        require(
            self.frames.len() == replay.frames.len()
                && self
                    .frames
                    .iter()
                    .zip(&replay.frames)
                    .all(|(a, b)| same_totals(a, b)),
            "cached funding totals differ from replay",
        )?;
        require(
            self.assigned.len() == replay.assigned.len()
                && (self.assigned == replay.assigned
                    || replay.frames.iter().all(|f| self.covers(f))),
            "cached funding positions differ from replay",
        )?;
        require(
            self.funding == replay.funding,
            "cached funding routes differ from replay",
        )
    }
}

//! Public upper bounds that survive pruning. Keep the largest mature
//! amounts, granting that even an already spent output might be available.
use super::{Observations, Period, ScanWarning, renewal_backing, warning};
use crate::block::SignedMaster;
use crate::ledger::Ledger;
use crate::protocol::{FIRST_PAYMENT_INDEX, OutputId, SPEND_AGE};
use crate::transaction::MAX_INPUTS;
use crate::{Error, Result, require};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Maturity {
    largest: [u64; MAX_INPUTS],
    // Each pending master contributes an output ceiling and its public counts.
    pending: VecDeque<(u64, Activity)>,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Activity {
    pub inputs: usize,
    pub payments: usize,
    pub outputs: usize,
    pub moved: u128,
    pub fees: u128,
}

pub(super) struct Limits {
    pub payments: usize,
    pub outputs: usize,
    pub output: u64,
    pub batch: u64,
    pub window: Window,
}

/// No output born in these consecutive masters can already have been
/// spent within them. Grouping and ring membership may both be unknown.
pub(super) struct Window {
    pub length: usize,
    pub payments: usize,
    extra_inputs: usize,
    extra_outputs: usize,
    moved: u128,
    available: u128,
    largest: [u64; MAX_INPUTS],
}

fn sum(largest: &[u64; MAX_INPUTS], count: usize) -> u128 {
    let top = largest.iter().take(count).map(|&v| u128::from(v));
    // Every further source is bounded by the last stored ceiling.
    top.sum::<u128>()
        + count.saturating_sub(MAX_INPUTS) as u128 * u128::from(largest[MAX_INPUTS - 1])
}

impl Maturity {
    // Each copy stands for a different output with this upper bound.
    pub(super) fn add(&mut self, amount: u64, copies: usize) {
        let start = self.largest.partition_point(|&v| v >= amount);
        let tail = &mut self.largest[start..];
        let keep = copies.min(tail.len());
        tail.rotate_right(keep);
        tail[..keep].fill(amount);
    }

    fn window(&self, room: u64) -> Result<Window> {
        let mut totals = Activity::default();
        let mut older_slots = 0;
        for (_, item) in &self.pending {
            totals.inputs += item.inputs;
            totals.payments += item.payments;
            totals.outputs += item.outputs;
            totals.fees += item.fees;
            totals.moved += item.moved;
            older_slots += usize::from(item.moved > 0);
        }
        let funding = sum(&self.largest, totals.inputs - older_slots) + totals.moved;
        let available = funding
            .checked_sub(totals.fees)
            .ok_or(Error("fees exceed mature funding in the spending window"))?;
        Ok(Window {
            length: self.pending.len(),
            payments: totals.payments,
            extra_inputs: totals.inputs - totals.payments,
            extra_outputs: totals.outputs - totals.payments,
            moved: totals.moved,
            available: available.min(u128::from(room)),
            largest: self.largest,
        })
    }

    fn ceilings(
        &self,
        inputs: usize,
        payments: usize,
        moved: u128,
        fees: u128,
        room: u64,
    ) -> Result<(u64, u64)> {
        if inputs < payments || (moved > 0 && inputs == 0) {
            return Err(Error("too few inputs for public payment totals"));
        }
        // A positive migration occupies at least one of the public inputs.
        let available = sum(&self.largest, inputs - usize::from(moved > 0)) + moved;
        let batch = available
            .checked_sub(fees)
            .ok_or(Error("fees exceed mature input ceilings"))?
            .min(u128::from(room)) as u64;
        if payments <= 1 {
            return Ok((batch, batch));
        }
        // The other transactions each need an input. Either this payment
        // uses only current sources or it gets the entire older subtotal.
        let slots = (inputs - (payments - 1)).min(MAX_INPUTS);
        let largest = sum(&self.largest, slots).max(sum(&self.largest, slots - 1) + moved);
        Ok((largest.min(u128::from(batch)) as u64, batch))
    }
}

impl Period {
    // Called exactly once per consecutive master after advancing rewards.
    pub(super) fn limits(&mut self, chain: &Ledger, master: &SignedMaster) -> Result<Limits> {
        let height = master.height();
        let outputs = chain
            .payment_output_count(height)
            .ok_or(Error("missing payment outputs"))?;
        let activity = Activity {
            inputs: master.images().count(),
            payments: master.payment_count(),
            outputs,
            moved: renewal_backing(master),
            fees: u128::from(master.pool().fees()),
        };
        self.payment_limits(
            master.spend_ages().payment,
            master.pool().created(),
            activity,
        )
    }

    pub(super) fn payment_limits(
        &mut self,
        age: u64,
        credit: u64,
        activity: Activity,
    ) -> Result<Limits> {
        let Activity {
            inputs,
            payments,
            outputs,
            moved,
            fees,
        } = activity;
        if outputs < payments {
            return Err(Error("too few payment outputs"));
        }
        let room = u128::from(credit)
            .checked_sub(self.locked)
            .ok_or(Error("immature rewards exceed pool credit"))? as u64;
        require((1..=SPEND_AGE).contains(&age), "invalid payment age")?;
        // A single signed payment age can release several earlier masters.
        // Once released, none belongs in the no-respend window again.
        while self.maturity.pending.len() >= age as usize {
            let (amount, prior) = self
                .maturity
                .pending
                .pop_front()
                .expect("nonempty pending window");
            self.maturity.add(amount, prior.outputs);
        }
        let (output, batch) = self
            .maturity
            .ceilings(inputs, payments, moved, fees, room)?;
        self.maturity.pending.push_back((output, activity));
        Ok(Limits {
            payments,
            outputs,
            output,
            batch,
            window: self.maturity.window(room)?,
        })
    }
}

impl Window {
    pub(super) fn mature_total(&self, slots: usize) -> u128 {
        sum(&self.largest, slots)
    }

    // k outputs belong to at most k transactions. Give them every spare
    // input slot and the whole renewal_backing, subject to the batch ceiling.
    fn capacity(&self, k: usize) -> u128 {
        if k == 0 {
            return 0;
        }
        let slots = (k + self.extra_inputs).min(k * MAX_INPUTS);
        (self.mature_total(slots) + self.moved).min(self.available)
    }

    // Capacity has nonincreasing increments. Dividing the output count as
    // evenly as possible across buyers maximizes their combined allowance.
    fn aggregate(&self, sales: usize, buyers: usize) -> u128 {
        let active = buyers.min(sales);
        if active == 0 {
            return 0;
        }
        let outputs = sales + self.extra_outputs;
        let base = outputs / active;
        let extra = outputs % active;
        (active - extra) as u128 * self.capacity(base) + extra as u128 * self.capacity(base + 1)
    }

    pub(super) fn bounds(&self, buyers: usize, minimum: u64) -> (u128, u128) {
        // The allowance per sale never increases with the sale count.
        let mut low = 0;
        let mut high = self.payments;
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            // Some buyer has at least this many sales. Even granting
            // that buyer every extra output must cover their own minimum.
            let most = mid.div_ceil(buyers.max(1));
            if self.aggregate(mid, buyers) >= mid as u128 * u128::from(minimum)
                && self.capacity(most + self.extra_outputs) >= most as u128 * u128::from(minimum)
            {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        (low as u128, self.aggregate(low, buyers))
    }
}

impl Observations {
    pub(super) fn check_window(&self, height: u64, window: &Window) -> Option<ScanWarning> {
        let first = OutputId {
            height: height + 1 - window.length as u64,
            index: FIRST_PAYMENT_INDEX,
        };
        let last = OutputId {
            height,
            index: u32::MAX,
        };
        let mut receipts: Vec<_> = self.receipts.range(first..=last).map(|(_, &q)| q).collect();
        receipts.sort_unstable_by(|a, b| b.cmp(a));
        let mut total = 0u128;
        for (index, amount) in receipts.into_iter().enumerate() {
            total += u128::from(amount);
            if total > window.capacity(index + 1) {
                return warning(height, "recent receipts exceed distinct mature funding");
            }
        }
        None
    }
}

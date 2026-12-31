//! Total distance to the nearest reward multiple cannot grow when amounts
//! are added. Fees, migration and splits have explicit allowances even if
//! all payment bodies are gone. No positive lower bound on outputs is used.
use super::{ScanWarning, maturity::Limits, renewal_backing, warning};
use crate::block::SignedMaster;
use crate::protocol::{MINER_SHARE, RETAIN, subsidy};
use crate::{Error, Result};

fn unit(height: u64) -> u64 {
    if height <= RETAIN {
        MINER_SHARE
    } else {
        subsidy(height)
    }
}

pub(super) fn distance(height: u64, amount: u64) -> u128 {
    let step = unit(height);
    let remainder = amount % step;
    u128::from(remainder.min(step - remainder))
}

#[derive(Default, Clone, Copy)]
pub(super) struct Changes {
    pub received: u128,
    pub spent: u128,
}

#[derive(Default)]
pub(super) struct Budget {
    allowance: u128,
    visible: u128,
}

impl Budget {
    pub(super) fn mature(&mut self, height: u64, share: u64) {
        // Distances of the individual shares can exceed the distance of
        // the whole reward. Count them only once they can be spent.
        self.allowance += distance(height, share);
    }

    pub(super) fn check(
        &mut self,
        master: &SignedMaster,
        change: Changes,
        limits: &Limits,
    ) -> Result<Option<ScanWarning>> {
        let height = master.height();
        let outputs = limits.outputs;
        let extra = outputs - limits.payments;
        // A single output inherits the distances of the inputs, plus
        // at most the fee. Each extra split can add at most one unit.
        let step = u128::from(unit(height));
        let increase =
            renewal_backing(master) + u128::from(master.pool().fees()) + extra as u128 * step;
        // Even a completely unknown output is at most half a step away.
        self.allowance += increase.min(outputs as u128 * (step / 2));
        self.visible = self
            .visible
            .checked_sub(change.spent)
            .ok_or(Error("unmatched wallet payment debit"))?
            + change.received;
        if self.visible > self.allowance {
            return Ok(warning(
                height,
                "receipts deviate too far from reward multiples",
            ));
        }
        Ok(None)
    }
}

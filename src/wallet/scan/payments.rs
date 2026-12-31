//! A single receipt may be impossible even when it fits the entire pool.
use super::{Changes, Observations, Period, ScanWarning, ranked::Sources, warning};
use crate::block::SignedMaster;
use crate::ledger::{FundingPayment, Ledger};
#[cfg(test)]
use crate::protocol::RETAIN;
use crate::protocol::{
    BOOTSTRAP_HEIGHTS, BOOTSTRAP_OUTPUTS, FIRST_PAYMENT_INDEX, MINER_SHARE, OutputId,
    previous_period,
};
use crate::transaction::MAX_INPUTS;

// While both release cutoffs are inside bootstrap, all sources are equal
// reward shares. Every other transaction must consume at least one.
fn early_limits(
    mature_rewards: u64,
    inputs: usize,
    payments: usize,
    period: &mut Period,
) -> Option<(u128, u64)> {
    period.bootstrap_inputs += inputs;
    let mature = mature_rewards as usize * BOOTSTRAP_OUTPUTS + period.mature_provers;
    if period.bootstrap_inputs > mature {
        return None;
    }
    let other_payments = payments.saturating_sub(1);
    let largest = inputs.checked_sub(other_payments)?.min(MAX_INPUTS) as u64 * MINER_SHARE;
    let unseen = period.unseen.last_mut()?;
    *unseen = largest.min(*unseen);
    Some((inputs as u128 * u128::from(MINER_SHARE), largest))
}

impl Period {
    // The wallet already counts its own receipts. Only reserve the rest
    // of the payments that still cannot have been spent in this master.
    fn reserve_unseen(&mut self, height: u64, age: u64, minimum: u128) -> Option<ScanWarning> {
        self.locked_payments
            .truncate(age.saturating_sub(1) as usize);
        let earlier = self.locked_payments.iter().sum::<u128>();
        self.locked_payments.push_front(minimum);
        let room = self.unseen.last_mut().expect("checked current credit");
        if earlier + minimum > u128::from(*room) {
            return warning(
                height,
                "wallet claims leave too little for immature payment outputs",
            );
        }
        // A hidden output born now may itself hold today's minimum.
        // Only earlier obligations reduce its individual ceiling.
        *room -= earlier as u64;
        None
    }
}

#[test]
fn newly_mature_bootstrap_masters_contribute_all_their_slots_once() {
    let mut period = Period::default();
    period.unseen.push(u64::MAX);
    let slots = BOOTSTRAP_OUTPUTS;
    assert!(early_limits(1, slots, slots, &mut period).is_some());
    period.unseen.push(u64::MAX);
    let limits = early_limits(3, 2 * slots, 2 * slots, &mut period);
    assert_eq!(
        limits,
        Some(((2 * slots) as u128 * u128::from(MINER_SHARE), MINER_SHARE))
    );
    assert!(early_limits(3, 1, 1, &mut period).is_none());
}

#[test]
fn newly_mature_other_receipts_leave_the_required_reserve() {
    let mut period = Period::default();
    for (offset, age, room, minimum) in [
        (1, 10, 300, 100),
        (2, 10, 300, 200),
        (3, 2, 200, 0),
        (4, 1, 0, 0),
    ] {
        period.unseen.push(room);
        assert_eq!(period.reserve_unseen(RETAIN + offset, age, minimum), None);
    }
    assert_eq!(period.unseen, [300, 200, 0, 0]);
}

impl Observations {
    pub(super) fn check_payments(
        &self,
        chain: &Ledger,
        master: &SignedMaster,
        change: Changes,
        period: &mut Period,
    ) -> Option<ScanWarning> {
        let height = master.height();
        let fees = master.pool().fees();
        let ages = master.spend_ages();
        let age = ages.payment;
        let early = height.saturating_sub(ages.youngest()) <= BOOTSTRAP_HEIGHTS;
        if !early && change.payment_receipts == 0 && master.payment_count() == 0 {
            return period.reserve_unseen(height, age, 0);
        }
        let first = OutputId {
            height,
            index: FIRST_PAYMENT_INDEX,
        };
        let last = OutputId {
            height,
            index: u32::MAX,
        };
        let mut receipts = self.receipts.range(first..=last).peekable();
        if early {
            let Some((total, largest)) = early_limits(
                height.saturating_sub(ages.reward),
                master.images().count(),
                master.payment_count(),
                period,
            ) else {
                return warning(height, "more inputs than mature bootstrap outputs");
            };
            if change.payment_receipts + u128::from(fees) > total {
                return warning(
                    height,
                    "receipts and fees exceed all mature bootstrap inputs spent",
                );
            }
            if receipts.clone().any(|(_, &amount)| amount > largest) {
                return warning(
                    height,
                    "receipt exceeds the largest possible bootstrap payment",
                );
            }
        }

        let Some(payments) = chain.funding_payments(height) else {
            return warning(height, "missing retained payment records");
        };
        let mut minimum = 0;
        let mut end = FIRST_PAYMENT_INDEX;
        for tx in payments {
            end += tx.outputs as u32;
            let mut required = u128::from(tx.fee());
            let mut opened = 0;
            while let Some((_, &amount)) = receipts.next_if(|(id, _)| id.index < end) {
                required += u128::from(amount);
                opened += 1;
            }
            let complete = opened == tx.outputs;
            if tx.private_max > 0 {
                // A renewal has one positive output. Reserve only the minimum
                // for an unseen receipt. A recipient can check the exact debit.
                if required > u128::from(tx.private_max)
                    || (complete && required <= u128::from(tx.fee()))
                {
                    return warning(height, "renewal receipt outside public funding limits");
                }
                minimum += u128::from(!complete);
            } else if let Some(issue) =
                self.check_funding(chain, height, tx, period, required, complete)
            {
                return Some(issue);
            }
        }
        period.reserve_unseen(height, age, minimum)
    }

    fn check_funding(
        &self,
        chain: &Ledger,
        height: u64,
        tx: FundingPayment<'_>,
        period: &mut Period,
        required: u128,
        complete: bool,
    ) -> Option<ScanWarning> {
        // Ordinary payments can only use sources from this period. If
        // every output is known, no input may exceed the exact total.
        let boundary = tx.boundary;
        let cap = if complete {
            u64::try_from(required).unwrap_or(u64::MAX)
        } else {
            u64::MAX
        };
        let ceiling = |id| self.current_ceiling(chain, id, &period.unseen, boundary, cap);
        let limits: Vec<_> = tx
            .sources()
            .map(|ring| {
                ring.iter()
                    .copied()
                    .filter(|id| previous_period(id.height) == boundary)
                    .map(ceiling)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let generous = limits.iter().map(|&v| u128::from(v)).sum::<u128>();
        if required > generous {
            if complete {
                return warning(height, "payment total cannot match the available inputs");
            }
            return warning(
                height,
                "visible payment outputs and fee exceed possible inputs",
            );
        }

        // Keep the joint check local to payments this wallet received.
        // Public fees alone still undergo the individual ceiling check.
        if required == u128::from(tx.fee()) {
            return None;
        }
        for (ring, maximum) in tx.sources().zip(limits) {
            // Give every other ring its full maximum. Any gap must
            // come from this ring.
            let others = generous - u128::from(maximum);
            if required <= others {
                continue;
            }
            let minimum = required - others;
            let choices = ring
                .iter()
                .copied()
                .filter(|&id| {
                    previous_period(id.height) == boundary && u128::from(ceiling(id)) >= minimum
                })
                .collect();
            if !period.funding.include(choices) {
                return warning(
                    height,
                    "visible payments require more distinct funding outputs than available",
                );
            }
        }
        // A large input may come from any ring. Match the amounts
        // independently so that a source cannot be counted twice.
        let sources = Sources::current(tx, ceiling);
        if !sources.require(required, tx.sources().len(), &mut period.ranked) {
            return warning(
                height,
                "payments lack distinct sources large enough for their totals",
            );
        }
        None
    }

    fn known_amount(&self, chain: &Ledger, id: OutputId) -> Option<u64> {
        if id.index >= FIRST_PAYMENT_INDEX {
            self.receipts.get(&id).copied()
        } else if id.height <= BOOTSTRAP_HEIGHTS && (id.index as usize) < BOOTSTRAP_OUTPUTS {
            Some(MINER_SHARE)
        } else {
            chain.master(id.height)?.reward_amount(id.index)
        }
    }

    // Same-period amounts are already in the units of the spending master,
    // even when we scan the transaction after a later cutoff.
    pub(super) fn current_ceiling(
        &self,
        chain: &Ledger,
        id: OutputId,
        unseen: &[u64],
        boundary: u64,
        cap: u64,
    ) -> u64 {
        if let Some(amount) = self.known_amount(chain, id) {
            return if amount <= cap { amount } else { 0 };
        }
        // A hidden output can be below its ceiling. It stays eligible.
        let position = (id.height - boundary - 1) as usize;
        unseen.get(position).copied().unwrap_or(u64::MAX).min(cap)
    }
}

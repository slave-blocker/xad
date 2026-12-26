//! A single receipt may be impossible even when it fits the entire pool.
use super::{Changes, Observations, Period, ScanWarning, migration, ranked::Sources, warning};
use crate::amount::DecimalScale;
use crate::block::SignedMaster;
use crate::ledger::{FundingPayment, Ledger};
use crate::protocol::{
    BOOTSTRAP_HEIGHTS, BOOTSTRAP_OUTPUTS, FIRST_PAYMENT_INDEX, MINER_SHARE, OutputId, RETAIN,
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
        let moved = migration(master);
        if !early && change.payment_receipts == 0 && fees == 0 && moved == 0 {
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
            minimum += u128::from(tx.migration()).saturating_sub(required);
            if required > 0 || complete {
                if let Some(issue) =
                    self.check_funding(chain, height, tx, period, required, complete)
                {
                    return Some(issue);
                }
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
        let boundary = previous_period(height);
        let moved = u128::from(tx.migration());
        // With no hidden change the wallet knows the exact sum of current
        // inputs. A known larger value cannot be one of them.
        let cap = if complete {
            let Some(room) = required.checked_sub(moved) else {
                return warning(height, "migration exceeds all payment outputs and fee");
            };
            u64::try_from(room).unwrap_or(u64::MAX)
        } else {
            u64::MAX
        };
        let ceiling = |id| self.current_ceiling(chain, id, &period.unseen, boundary, cap);
        let limits: Vec<_> = tx
            .sources()
            .map(|ring| {
                let old = ring.partition_point(|id| previous_period(id.height) != boundary);
                let maximum = ring[old..].iter().map(|&id| ceiling(id)).max().unwrap_or(0);
                (maximum, old != 0)
            })
            .collect();
        if required > payment_ceiling(tx.migration(), limits.iter().copied()) {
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
        let generous = moved + limits.iter().map(|&(v, _)| u128::from(v)).sum::<u128>();
        for (ring, (maximum, _)) in tx.sources().zip(limits) {
            // Give every other ring its full maximum and also allow the
            // entire older subtotal. Any gap must come from this ring.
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
        let current = required.saturating_sub(moved);
        if !self.cover_amounts(chain, tx, period, cap, current) {
            return warning(
                height,
                "payments lack distinct sources large enough for their totals",
            );
        }
        None
    }

    // The large input a payment needs may come from any of its rings.
    // Do not charge a payment twice in the same matching.
    fn cover_amounts(
        &self,
        chain: &Ledger,
        tx: FundingPayment<'_>,
        period: &mut Period,
        cap: u64,
        current: u128,
    ) -> bool {
        let boundary = tx.boundary;
        let moved = u128::from(tx.migration());
        let inputs = tx.sources().len();
        if current > 0 {
            let recent = Sources::current(tx, |id| {
                self.current_ceiling(chain, id, &period.unseen, boundary, cap)
            });
            if !recent.require(current, inputs - usize::from(moved > 0), &mut period.ranked) {
                return false;
            }
        }
        if moved == 0 {
            return true;
        }
        let mut older = Sources::default();
        for ring in tx.sources() {
            older.add_ring(
                ring.iter()
                    .copied()
                    .filter(|id| previous_period(id.height) != boundary)
                    .map(|id| {
                        (
                            id,
                            self.older_ceiling(chain, tx, id, &period.previous_unseen),
                        )
                    }),
            );
        }
        older.require(moved, inputs - usize::from(current > 0), &mut period.ranked)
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

    // Older amounts are rounded per output into the spending transaction's
    // units. A hidden amount can be smaller than its ceiling. A discarded
    // history supplies no such ceiling, so grant the entire migration.
    fn older_ceiling(
        &self,
        chain: &Ledger,
        tx: FundingPayment<'_>,
        id: OutputId,
        unseen: &[u64],
    ) -> u64 {
        let moved = tx.migration();
        let scale = DecimalScale::at_height(id.height);
        if let Some(amount) = self.known_amount(chain, id) {
            let adjusted = scale.value_at(amount, tx.scale).unwrap_or(moved);
            return if adjusted <= moved { adjusted } else { 0 };
        }
        hidden_older_ceiling(id, unseen, moved, tx.scale)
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

fn hidden_older_ceiling(id: OutputId, unseen: &[u64], moved: u64, target: DecimalScale) -> u64 {
    let scale = DecimalScale::at_height(id.height);
    let position = ((id.height - 1) % RETAIN) as usize;
    unseen
        .get(position)
        .and_then(|&amount| scale.value_at(amount, target).ok())
        .unwrap_or(moved)
        .min(moved)
}

// Relax distinctness across rings. A positive older subtotal occupies at
// least one ring, so remove the cheapest eligible current-period maximum.
fn payment_ceiling(moved: u64, limits: impl Iterator<Item = (u64, bool)>) -> u128 {
    let mut total = u128::from(moved);
    let mut smallest = None;
    for (maximum, has_old) in limits {
        total += u128::from(maximum);
        if has_old && moved > 0 {
            smallest = Some(maximum.min(smallest.unwrap_or(u64::MAX)));
        }
    }
    total - u128::from(smallest.unwrap_or(0))
}

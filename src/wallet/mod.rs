//! A wallet has one set of private keys, but separate balances, inputs,
//! change and settlement transactions for each of the eight strands.
mod ferries;
pub use ferries::{FerryCandidate, FerryCoverage, FerryFilter};
mod funding;
mod readiness;
pub use readiness::{FerryReadiness, READINESS_TTL_MS};
mod renewal;
pub use renewal::RenewalPlan;
mod scan;
pub use scan::{SaleBound, ScanReport, ScanWarning, sale_bound};
pub mod swap;
mod vault;

use crate::crypto::clsag::key_image;
use crate::ledger::Ledger;
use crate::output::{Account, Address, Opening, Payment, Role};
use crate::protocol::{OutputId, RETAIN, SpendAges, expiry, linear_height, previous_period};
use crate::select::has_ring_with;
use crate::transaction::fail_stop::funding::serial::Serial;
use crate::transaction::{self, Action, Spend, Transaction, WorkLevel};
use crate::{Error, Hash, Result, require};
use rand_core::{CryptoRngCore, OsRng};
use std::collections::BTreeMap;
use swap::Session;

// An ordinary receipt is unavailable once either identifier was consumed.
// Check the actual per-strand index even when no proof was requested.
fn spent_at(chain: &Ledger, opening: &Opening) -> Option<u64> {
    let image = key_image(opening.secret).compress();
    let serial = Serial::new(opening.debit).expect("nonzero wallet debit key");
    chain
        .spend_height(&image)
        .into_iter()
        .chain(chain.spend_height(&serial.marker()))
        .min_by_key(|&height| linear_height(height, chain.height()))
}

pub struct Wallet {
    account: Account,
    sessions: BTreeMap<Hash, Session>,
    work_level: WorkLevel,
}

fn check_fee(fee: u64) -> Result<()> {
    require(
        fee >= transaction::PAYMENT_FEE,
        "the fee must be at least one atom",
    )
}

/// Amount in whole units of the strand’s next master.
pub struct Coin {
    pub id: OutputId,
    pub amount: u64,
    pub last_spend_height: u64,
    /// Available for an ordinary payment in the current period.
    pub spendable: bool,
    /// Old balance large enough for a batch submission. Completion depends on the rest of the group.
    pub renewable: bool,
}

/// Totals in the same next-master units as individual coins.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Balance {
    pub total: u128,
    pub spendable: u128,
    pub renewable: u128,
    /// Face value of the largest current set that fits one transaction,
    /// before subtracting its fee or considering pending transactions.
    pub one_payment: u128,
}

// Current payments need an ordinary decoy set. An older receipt can
// register before the other 63 compatible passengers arrive.
struct AvailableRings {
    at: u64,
    ages: SpendAges,
    current: Option<u64>,
    previous: Option<u64>,
}

// A wrapped predecessor has a different physical label than the first
// pass through this period. Only the ledger can identify which is live.
fn older_period(first: u64, at: u64) -> Option<u64> {
    let start = previous_period(first);
    (linear_height(start + 1, at) + RETAIN - 1 == previous_period(at)).then_some(start)
}

impl AvailableRings {
    fn new(chain: &Ledger) -> Self {
        Self::from_index(
            chain.first_height(),
            chain.next_height(),
            chain.next_spend_ages(),
            || chain.ordinary_outputs(),
        )
    }

    fn from_index<I: Iterator<Item = OutputId>>(
        first: u64,
        at: u64,
        ages: SpendAges,
        index: impl Fn() -> I,
    ) -> Self {
        let boundary = previous_period(at);
        Self {
            at,
            ages,
            current: has_ring_with(index(), boundary, at, ages).then_some(boundary),
            previous: older_period(first, at),
        }
    }

    fn coin(&self, id: OutputId, amount: u64) -> Result<Coin> {
        let mature = amount > 0 && id.eligible_with(self.at, self.ages);
        let period = Some(previous_period(id.height));
        Ok(Coin {
            id,
            amount,
            last_spend_height: expiry(id.height)?,
            spendable: mature && period == self.current,
            renewable: mature && amount > transaction::RENEWAL_FEE && period == self.previous,
        })
    }
}

// Keep the wallet's usual order until the input limit is reached.
// A later, larger coin can then replace the smallest selected coin.
fn include_coin<T>(selected: &mut Vec<(T, u64)>, coin: T, amount: u64) -> u64 {
    if selected.len() < transaction::PAYMENT_LIMIT {
        selected.push((coin, amount));
        return amount;
    }
    let smallest = selected
        .iter_mut()
        .min_by_key(|(_, value)| *value)
        .expect("full input list");
    let extra = amount.saturating_sub(smallest.1);
    if extra > 0 {
        *smallest = (coin, amount);
    }
    extra
}

impl Wallet {
    pub fn new() -> Self {
        Self::generate(&mut OsRng)
    }

    pub(crate) fn generate(rng: &mut impl CryptoRngCore) -> Self {
        Self {
            account: Account::generate(rng),
            sessions: BTreeMap::new(),
            work_level: WorkLevel::default(),
        }
    }

    /// Work chosen for new transactions during this wallet session.
    pub fn work_level(&self) -> WorkLevel {
        self.work_level
    }

    /// Reopening the wallet restores level zero (no expansion). A prepared
    /// swap retains its original signed transaction across retries.
    pub fn set_work_level(&mut self, level: WorkLevel) {
        self.work_level = level;
    }

    pub fn address(&self) -> Address {
        self.account.address()
    }

    fn unspent<'a>(
        &'a self,
        chain: &'a Ledger,
        period: Option<u64>,
    ) -> impl Iterator<Item = Spend> + 'a {
        chain
            .outputs()
            .filter(move |(id, _)| period.is_none_or(|start| previous_period(id.height) == start))
            .filter_map(|(id, output)| {
                let opening = output.open(&self.account, chain.strand(), Role::Ordinary)?;
                spent_at(chain, &opening).is_none().then_some(Spend {
                    id,
                    action: Action::Ordinary,
                    opening,
                })
            })
    }

    /// Locked swap funds are reported separately by the swap session.
    pub fn coins(&self, chain: &Ledger) -> Result<Vec<Coin>> {
        let available = AvailableRings::new(chain);
        self.unspent(chain, None)
            .map(|coin| {
                let amount = coin.units(chain.next_scale())?;
                available.coin(coin.id, amount)
            })
            .collect()
    }

    pub fn balance(&self, chain: &Ledger) -> Result<Balance> {
        let mut balance = Balance::default();
        let mut largest = Vec::new();
        for coin in self.coins(chain)? {
            balance.total += u128::from(coin.amount);
            if coin.spendable {
                balance.spendable += u128::from(coin.amount);
                balance.one_payment += u128::from(include_coin(&mut largest, (), coin.amount));
            } else if coin.renewable {
                balance.renewable += u128::from(coin.amount);
            }
        }
        Ok(balance)
    }

    /// New payments and fees always use four decimal places.
    pub fn send_atoms(
        &self,
        chain: &Ledger,
        recipient: Address,
        amount: u128,
        fee: u128,
    ) -> Result<Transaction> {
        let scale = chain.next_scale();
        self.send(
            chain,
            recipient,
            scale.exact_units(amount)?,
            scale.exact_units(fee)?,
        )
    }

    /// The payment and fee are whole units at the next master height.
    pub fn send(
        &self,
        chain: &Ledger,
        recipient: Address,
        amount: u64,
        fee: u64,
    ) -> Result<Transaction> {
        self.pay(chain, Payment::ordinary(recipient, amount), fee)
    }

    fn select_payment(&self, chain: &Ledger, needed: u128) -> Result<(Vec<Spend>, u128)> {
        let mut total = 0u128;
        let mut inputs = Vec::new();
        let current = previous_period(chain.next_height());
        for coin in self.unspent(chain, Some(current)) {
            let amount = coin.units(chain.next_scale())?;
            if !coin
                .id
                .eligible_with(chain.next_height(), chain.next_spend_ages())
                || amount == 0
            {
                continue;
            }
            total += u128::from(include_coin(&mut inputs, coin, amount));
            if total >= needed {
                break;
            }
        }
        Ok((inputs.into_iter().map(|(coin, _)| coin).collect(), total))
    }

    fn payment_inputs(&self, chain: &Ledger, amount: u64, fee: u64) -> Result<(Vec<Spend>, u64)> {
        check_fee(fee)?;
        require(amount != 0, "zero payment")?;
        let needed = u128::from(amount) + u128::from(fee);
        let (inputs, total) = self.select_payment(chain, needed)?;
        require(
            total >= needed,
            "insufficient mature current-period funds in one transaction",
        )?;
        let change = u64::try_from(total - needed).map_err(|_| Error("change overflow"))?;
        Ok((inputs, change))
    }

    fn pay(&self, chain: &Ledger, payment: Payment, fee: u64) -> Result<Transaction> {
        let (inputs, change) = self.payment_inputs(chain, payment.amount, fee)?;
        let mut payments = vec![payment];
        if change > 0 {
            payments.push(Payment::ordinary(self.address(), change));
        }
        transaction::build_with_work(
            chain,
            &chain.decoys(),
            &inputs,
            &mut payments,
            fee,
            self.work_level,
            &mut OsRng,
        )
    }
}

impl From<&Wallet> for Address {
    fn from(wallet: &Wallet) -> Self {
        wallet.address()
    }
}

impl Default for Wallet {
    fn default() -> Self {
        Self::new()
    }
}

impl Wallet {
    /// Explicit disclosure only. Reveals the output linked to a confirmed
    /// key image. Fails if this output could have authorized the input.
    pub fn prove_exclusion(&self, chain: &Ledger, id: OutputId) -> Result<crate::SafetyProof> {
        let opening = chain
            .output(id)
            .and_then(|o| o.open(&self.account, chain.strand(), Role::Ordinary))
            .ok_or(Error("no ordinary wallet output at that position"))?;
        crate::SafetyProof::excluded(chain, id, opening.secret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RING_SIZE;
    use crate::protocol::{
        BLOCKS_PER_MONTH, FIRST_PAYMENT_INDEX, LOOP_START, MAX_HEIGHT, SPEND_AGE,
    };

    #[test]
    fn fee_bids_cannot_wrap_the_required_payment_amount() -> Result<()> {
        let wallet = Wallet::new();
        let chain = Ledger::new(crate::protocol::Strand::new(0)?);
        assert!(check_fee(0).is_err());
        check_fee(transaction::PAYMENT_FEE)?;
        check_fee(25)?;
        assert_eq!(
            wallet.payment_inputs(&chain, 1, u64::MAX).err(),
            Some(Error(
                "insufficient mature current-period funds in one transaction"
            ))
        );
        Ok(())
    }

    #[test]
    fn a_confirmed_split_reward_can_supply_the_first_ring_after_rollover() -> Result<()> {
        let old = OutputId {
            height: RETAIN,
            index: 0,
        };
        let reward = OutputId {
            height: RETAIN + 1,
            index: 0,
        };
        let index = || {
            let prior = (0..RING_SIZE).map(|month| OutputId {
                height: 1 + month as u64 * BLOCKS_PER_MONTH,
                index: 0,
            });
            let slots = (0..RING_SIZE as u32).map(|index| OutputId { index, ..reward });
            prior.chain([old]).chain(slots)
        };
        let at = reward.height + 1;
        let waiting = AvailableRings::from_index(1, at, SpendAges::default(), index);
        assert!(waiting.current.is_none());
        assert!(!waiting.coin(reward, 100)?.spendable);
        assert!(!waiting.coin(old, 100)?.renewable);

        let ages = SpendAges {
            reward: 1,
            ..SpendAges::default()
        };
        let ready = AvailableRings::from_index(1, at, ages, index);
        assert!(ready.coin(reward, 100)?.spendable);
        assert!(ready.previous.is_some());
        let renewed = ready.coin(old, 100)?;
        assert!(renewed.renewable && !renewed.spendable);
        Ok(())
    }

    #[test]
    fn old_receipt_can_register_without_monthly_decoys() {
        let old = OutputId {
            height: 1,
            index: 0,
        };
        let available =
            AvailableRings::from_index(1, RETAIN + 1, SpendAges::default(), || [old].into_iter());
        let coin = available.coin(old, 3).unwrap();
        assert!(coin.renewable && !coin.spendable);
    }

    #[test]
    fn old_balances_are_batch_only_during_rollover() {
        let prior = (0..RING_SIZE).map(|month| OutputId {
            height: 1 + month as u64 * BLOCKS_PER_MONTH,
            index: 0,
        });
        let new = (0..RING_SIZE).map(|i| OutputId {
            height: RETAIN + 1,
            index: FIRST_PAYMENT_INDEX + i as u32,
        });
        let old_coin = prior.clone().next().unwrap();
        let new_coin = new.clone().next().unwrap();
        let index = || prior.clone().chain(new.clone());
        let initial =
            AvailableRings::from_index(1, RETAIN + 1, SpendAges::default(), || prior.clone());
        let old = initial.coin(old_coin, 10).unwrap();
        assert!(old.renewable && !old.spendable);
        assert!(initial.current.is_none());

        let waiting =
            AvailableRings::from_index(1, RETAIN + SPEND_AGE, SpendAges::default(), index);
        let immature = waiting.coin(new_coin, 10).unwrap();
        assert!(!immature.spendable && !immature.renewable);
        assert!(waiting.current.is_none());

        let ready =
            AvailableRings::from_index(1, RETAIN + SPEND_AGE + 1, SpendAges::default(), index);
        let mature = ready.coin(new_coin, 10).unwrap();
        assert!(mature.spendable && !mature.renewable);
        assert!(ready.coin(old_coin, 10).unwrap().renewable);
        assert!(!ready.coin(old_coin, 0).unwrap().renewable);
        assert_eq!(ready.current, Some(RETAIN));
        assert!(!ready.coin(old_coin, 1).unwrap().renewable);
        assert!(!ready.coin(old_coin, 2).unwrap().renewable);
        assert!(ready.coin(old_coin, 3).unwrap().renewable);
    }

    #[test]
    fn previous_batch_period_uses_retained_labels_on_each_pass() {
        let at = LOOP_START + 1;
        for (end, other) in [(LOOP_START, MAX_HEIGHT), (MAX_HEIGHT, LOOP_START)] {
            let first = end - RETAIN + 1;
            let index = || {
                (0..RING_SIZE).map(|month| OutputId {
                    height: first + month as u64 * BLOCKS_PER_MONTH,
                    index: 0,
                })
            };
            let available = AvailableRings::from_index(first, at, SpendAges::default(), index);
            let real = index().next().unwrap();
            let alias = OutputId {
                height: other - RETAIN + 1,
                ..real
            };
            let coin = available.coin(real, 10).unwrap();
            assert!(coin.renewable && !coin.spendable);
            assert_eq!(coin.last_spend_height, LOOP_START + RETAIN);
            assert!(!available.coin(alias, 10).unwrap().renewable);
        }
    }
}

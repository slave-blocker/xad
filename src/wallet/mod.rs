//! A wallet has one set of private keys, but separate balances, inputs,
//! change and settlement transactions for each of the eight strands.
mod funding;
mod scan;
pub use scan::{SaleBound, ScanReport, ScanWarning, sale_bound};
pub mod swap;
mod vault;

use crate::crypto::{clsag::key_image, curve::Compressed};
use crate::ledger::Ledger;
use crate::output::{Account, Address, Opening, Payment, Role};
use crate::protocol::{OutputId, expiry};
use crate::transaction::fail_stop::funding::serial::Serial;
use crate::transaction::{self, Action, MAX_INPUTS, Spend, Transaction, View};
use crate::{Error, Hash, Result, require};
use rand_core::{CryptoRngCore, OsRng};
use std::collections::{BTreeMap, BTreeSet};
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
        .min()
}

pub struct Wallet {
    account: Account,
    sessions: BTreeMap<Hash, Session>,
}

/// Amount in whole units of the strand’s next master.
pub struct Coin {
    pub id: OutputId,
    pub amount: u64,
    pub last_spend_height: u64,
    pub spendable: bool,
}

/// Totals in the same next-master units as individual coins.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Balance {
    pub total: u128,
    pub spendable: u128,
    /// Face value of the largest mature set that fits one transaction,
    /// before subtracting its fee or considering pending transactions.
    pub one_payment: u128,
}

// Keep the wallet's usual order until the input limit is reached.
// A later, larger coin can then replace the smallest selected coin.
fn include_coin<T>(selected: &mut Vec<(T, u64)>, coin: T, amount: u64) -> u64 {
    if selected.len() < MAX_INPUTS {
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
        }
    }

    pub fn address(&self) -> Address {
        self.account.address()
    }

    fn unspent<'a>(&'a self, chain: &'a Ledger) -> impl Iterator<Item = Spend> + 'a {
        self.unspent_after(chain, 0)
    }

    fn unspent_after<'a>(
        &'a self,
        chain: &'a Ledger,
        after: u64,
    ) -> impl Iterator<Item = Spend> + 'a {
        chain
            .outputs()
            .filter(move |(id, _)| id.height > after)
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
        let enough = crate::select::has_ring(chain.ordinary_outputs(), chain.next_height());
        self.unspent(chain)
            .map(|coin| {
                let amount = coin.units(chain.next_scale())?;
                Ok(Coin {
                    id: coin.id,
                    amount,
                    spendable: amount != 0 && enough && coin.id.eligible(chain.next_height()),
                    last_spend_height: expiry(coin.id.height)?,
                })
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
            }
        }
        Ok(balance)
    }

    /// Fund each missing payment with a different mature coin. Keep the
    /// whole amount in this wallet and never consume a pending payment.
    pub(crate) fn mining_payments(
        &self,
        chain: &Ledger,
        count: usize,
        pending: &BTreeSet<Compressed>,
    ) -> Result<Vec<Transaction>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut reserved = pending.clone();
        for session in self.sessions.values() {
            reserved.extend(session.funding_images(chain.strand()));
        }
        let mut coins = Vec::with_capacity(count);
        for coin in self.unspent(chain) {
            if !coin.id.eligible(chain.next_height()) {
                continue;
            }
            let amount = coin.units(chain.next_scale())?;
            if amount > 0
                && reserved.insert(key_image(coin.opening.secret).compress())
                && reserved.insert(Serial::new(coin.opening.debit)?.marker())
            {
                coins.push((coin, amount));
                if coins.len() == count {
                    break;
                }
            }
        }
        require(
            coins.len() == count,
            "insufficient mature miner inputs for required payments",
        )?;
        let index = chain.decoys();
        let to = self.address();
        coins
            .into_iter()
            .map(|(coin, amount)| {
                transaction::build(
                    chain,
                    &index,
                    &[coin],
                    &mut [Payment::ordinary(to, amount)],
                    0,
                    &mut OsRng,
                )
            })
            .collect()
    }

    /// New payments and fees always use 12 decimal places.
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

    fn select_payment(
        &self,
        chain: &Ledger,
        after: u64,
        needed: u128,
    ) -> Result<(Vec<Spend>, u128)> {
        let mut total = 0u128;
        let mut inputs = Vec::new();
        for coin in self.unspent_after(chain, after) {
            let amount = coin.units(chain.next_scale())?;
            if !coin.id.eligible(chain.next_height()) || amount == 0 {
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
        require(amount != 0, "zero payment")?;
        let needed = u128::from(amount) + u128::from(fee);
        // Try current funds first so paying need not publish an older input
        // subtotal. Fall back to the ordinary oldest-first selection.
        let boundary = crate::protocol::previous_period(chain.next_height());
        let (mut inputs, mut total) = self.select_payment(chain, boundary, needed)?;
        if boundary != 0 && total < needed {
            (inputs, total) = self.select_payment(chain, 0, needed)?;
        }
        require(
            total >= needed,
            "insufficient mature funds in one transaction",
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
        transaction::build(
            chain,
            &chain.decoys(),
            &inputs,
            &mut payments,
            fee,
            &mut OsRng,
        )
    }

    /// Renew only when paying back to this wallet moves the expiry forward.
    /// The caller can repeat after confirmation for more than MAX_INPUTS.
    pub fn renew(&self, chain: &Ledger, fee: u64) -> Result<Transaction> {
        let at = chain.next_height();
        let new_expiry = expiry(at)?;
        let mut inputs = Vec::new();
        let mut total = 0u64;
        for coin in self.unspent(chain) {
            if coin.id.eligible(at) && expiry(coin.id.height)? < new_expiry {
                let amount = coin.units(chain.next_scale())?;
                if amount == 0 {
                    continue;
                }
                let Some(sum) = total.checked_add(amount) else {
                    break;
                };
                total = sum;
                inputs.push(coin);
                if inputs.len() == MAX_INPUTS {
                    break;
                }
            }
        }
        require(
            !inputs.is_empty() && total > fee,
            "no renewable balance above fee",
        )?;
        let mut payments = [Payment::ordinary(self.address(), total - fee)];
        transaction::build(
            chain,
            &chain.decoys(),
            &inputs,
            &mut payments,
            fee,
            &mut OsRng,
        )
    }
}

impl Default for Wallet {
    fn default() -> Self {
        Self::new()
    }
}

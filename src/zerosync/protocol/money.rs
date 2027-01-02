//! Public monetary inputs to the conservation guest. The native validator
//! maintains its own counters in ledger/pools.rs and never trusts this replay.
use super::{Hash, PERIOD, STRANDS, label};
use anyhow::{Result, ensure};
use risc0_zkvm::sha::{Impl, Sha256};

pub const CAP: u64 = 184_467_440_737;
pub const MAX_BONUS: u64 = STRANDS as u64 * super::MAX_HEIGHT;
pub const INITIAL: u64 = 264_000;
pub const TAIL: u64 = 6_000;
pub const CARRY: u64 = CAP - PERIOD * TAIL - MAX_BONUS;
pub const MIN_FEE: u64 = 2;
pub const REWARDS: usize = 60;
pub const PAYMENTS: usize = 10;
pub const MINER_SLOTS: u64 = 16;

pub fn digest(bytes: &[u8]) -> Hash {
    Impl::hash_bytes(bytes).as_bytes().try_into().unwrap()
}

fn subsidy(h: u64) -> u64 {
    match h {
        0 => 0,
        1..=691_200 => INITIAL,
        _ => TAIL,
    }
}

/// The signed master ID binds the public numbers to the exact native block.
/// All quantities are public integers. No ring choice or wallet key is used.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: Hash,
    pub reward: u64,
    pub fees: u64,
    pub checkpoint: u64,
    pub conservation: u64,
    pub renewals: u64,
    pub renewal_fees: u64,
    pub upper: u64,
    pub reward_age: u64,
    pub payment_age: u64,
}

pub const ROW_LEN: usize = 32 + 9 * 8;

impl Row {
    pub fn bytes(&self) -> [u8; ROW_LEN] {
        let mut bytes = [0; ROW_LEN];
        bytes[..32].copy_from_slice(&self.id);
        let fields = [
            self.reward,
            self.fees,
            self.checkpoint,
            self.conservation,
            self.renewals,
            self.renewal_fees,
            self.upper,
            self.reward_age,
            self.payment_age,
        ];
        write_words(&mut bytes[32..], &fields);
        bytes
    }

    pub fn read(bytes: &[u8; ROW_LEN]) -> Self {
        let [
            reward,
            fees,
            checkpoint,
            conservation,
            renewals,
            renewal_fees,
            upper,
            reward_age,
            payment_age,
        ] = read_words(&bytes[32..]);
        Self {
            id: bytes[..32].try_into().unwrap(),
            reward,
            fees,
            checkpoint,
            conservation,
            renewals,
            renewal_fees,
            upper,
            reward_age,
            payment_age,
        }
    }

    fn check(&self, h: u64) -> Result<()> {
        ensure!(
            self.fees < CAP && self.reward == subsidy(h) + self.fees,
            "invalid miner reward"
        );
        let minimum = super::paid::MIN_CHECKPOINT_MASTERS;
        ensure!(
            self.checkpoint <= MAX_BONUS
                && self.conservation <= MAX_BONUS - self.checkpoint
                && (self.checkpoint == 0 || self.checkpoint >= minimum)
                && (self.conservation == 0
                    || (self.checkpoint != 0 && self.conservation >= minimum)),
            "invalid prover rewards"
        );
        if self.renewals == 0 {
            ensure!(
                self.renewal_fees == 0 && self.upper == 0,
                "unexpected renewals"
            );
        } else {
            ensure!(
                h > PERIOD
                    && self.renewals <= u64::from(u16::MAX)
                    && (self.renewals * MIN_FEE..=self.fees).contains(&self.renewal_fees)
                    && (self.renewals + self.renewal_fees..=CAP).contains(&self.upper),
                "invalid renewal interval"
            );
        }
        Ok(())
    }
}

/// These fields are sufficient for the next public transition. Expired and
/// reduced value cannot be reintroduced by the next payment or proof.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Book {
    pub opening_low: u64,
    pub opening_high: u64,
    pub moved_low: u64,
    pub moved_high: u64,
    pub issued: u64,
    pub reduction: u64,
    pub reward_age: u64,
    pub payment_age: u64,
    pub rewards: [u64; REWARDS],
    pub payments: [u64; PAYMENTS],
    pub held: u64,
}

pub const BOOK_LEN: usize = (9 + REWARDS + PAYMENTS) * 8;

fn write_words(out: &mut [u8], values: &[u64]) {
    for (bytes, value) in out.chunks_exact_mut(8).zip(values) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
}

fn read_words<const N: usize>(bytes: &[u8]) -> [u64; N] {
    std::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

impl Book {
    pub fn bytes(&self) -> [u8; BOOK_LEN] {
        let mut bytes = [0; BOOK_LEN];
        let fields = [
            self.opening_low,
            self.opening_high,
            self.moved_low,
            self.moved_high,
            self.issued,
            self.reduction,
            self.reward_age,
            self.payment_age,
            self.held,
        ];
        write_words(&mut bytes, &fields);
        write_words(&mut bytes[72..], &self.rewards);
        write_words(&mut bytes[72 + REWARDS * 8..], &self.payments);
        bytes
    }

    pub fn read(bytes: &[u8; BOOK_LEN]) -> Result<Self> {
        let [
            opening_low,
            opening_high,
            moved_low,
            moved_high,
            issued,
            reduction,
            reward_age,
            payment_age,
            held,
        ] = read_words(bytes);
        let rewards = read_words::<REWARDS>(&bytes[72..]);
        let payments = read_words::<PAYMENTS>(&bytes[72 + REWARDS * 8..]);
        ensure!(
            opening_low <= opening_high
                && opening_high <= CARRY
                && moved_low <= moved_high
                && moved_high <= opening_high
                && moved_low <= opening_low
                && issued <= CAP - opening_high
                && reduction <= CAP - CARRY
                && held <= moved_high + issued,
            "invalid public opening"
        );
        ensure!(
            (1..=REWARDS as u64).contains(&reward_age)
                && (1..=PAYMENTS as u64).contains(&payment_age)
                && rewards
                    .iter()
                    .chain(&payments)
                    .try_fold(0u64, |s, n| s.checked_add(*n))
                    == Some(held),
            "invalid maturity opening"
        );
        Ok(Self {
            opening_low,
            opening_high,
            moved_low,
            moved_high,
            issued,
            reduction,
            reward_age,
            payment_age,
            rewards,
            payments,
            held,
        })
    }

    fn release(&mut self, h: u64, row: &Row, credit: u64) -> Result<()> {
        ensure!(
            h > REWARDS as u64 || row.reward_age == REWARDS as u64,
            "early bootstrap release"
        );
        for (slots, next, prior) in [
            (self.rewards.as_mut_slice(), row.reward_age, self.reward_age),
            (
                self.payments.as_mut_slice(),
                row.payment_age,
                self.payment_age,
            ),
        ] {
            let period = slots.len() as u64;
            ensure!(
                (1..=period.min(prior + 1)).contains(&next),
                "invalid maturity"
            );
            for age in next..=prior {
                let slot = ((h + period - age) % period) as usize;
                self.held -= std::mem::take(&mut slots[slot]);
            }
        }
        let reward = row.reward + row.checkpoint + row.conservation;
        self.held += reward + row.renewals;
        ensure!(self.held <= credit, "insufficient mature balance");
        self.rewards[h as usize % REWARDS] = reward;
        self.payments[h as usize % PAYMENTS] = row.renewals;
        self.reward_age = row.reward_age;
        self.payment_age = row.payment_age;
        Ok(())
    }

    pub fn advance(&mut self, logical: u64, row: &Row) -> Result<()> {
        let h = label(logical);
        ensure!(h > 0, "no genesis issuance");
        row.check(h)?;
        let issue = subsidy(h) + row.checkpoint + row.conservation;
        let remaining = if h <= 2 * PERIOD {
            2 * PERIOD - h
        } else {
            (PERIOD - h % PERIOD) % PERIOD
        };
        ensure!(
            self.opening_high + self.issued + issue + remaining * subsidy(h) <= CAP,
            "issuance consumes mining reserve"
        );
        ensure!(
            row.fees - row.renewal_fees <= self.issued + self.moved_high,
            "unfunded fees"
        );

        let boundary = (h - 1) / PERIOD * PERIOD;
        let locked = row.reward_age.saturating_sub(h - boundary);
        let unit = subsidy(boundary) / MINER_SLOTS;
        let share = unit.saturating_sub(PROTECTED);
        let kept =
            (u128::from(share) * u128::from(BASIS) / u128::from(BASIS + self.reduction)) as u64;
        let hold = locked
            .checked_mul((kept + unit.min(PROTECTED)) * MINER_SLOTS)
            .ok_or_else(|| anyhow::anyhow!("invalid hold"))?;
        ensure!(self.opening_high >= hold, "missing held rewards");
        self.moved_low += row.renewals + row.renewal_fees;
        self.moved_high = (self.moved_high + row.upper).min(self.opening_high - hold);
        ensure!(self.moved_low <= self.moved_high, "renewal overdraw");
        self.opening_low = self.opening_low.max(self.moved_low);
        self.issued += issue;
        let credit = self.issued + self.moved_high;
        let due = (PERIOD - h % PERIOD) % PERIOD * subsidy(h);
        ensure!(
            self.moved_high == 0 || credit + due <= ACTIVE_LIMIT,
            "private reduction"
        );
        self.release(h, row, credit)?;
        if h.is_multiple_of(PERIOD) {
            self.close();
        }
        Ok(())
    }
    #[cfg(not(feature = "renewal-v19"))]
    fn close(&mut self) {
        self.reduction = self.issued.saturating_sub(CARRY);
        let kept = self.issued - self.reduction;
        self.opening_low = kept + self.moved_low;
        self.opening_high = kept + self.moved_high;
        self.moved_low = 0;
        self.moved_high = 0;
        self.issued = 0;
        self.rewards.fill(0);
        self.payments.fill(0);
        self.held = 0;
    }
}

/// The ledger computes this from accepted public balances. The guest has to
/// reproduce it from the supplied opening and the individual signed rows.
pub fn link(previous: Hash, before: Hash, after: Hash, strand: usize, h: u64, row: &Row) -> Hash {
    let mut bytes = [0; 120 + ROW_LEN];
    bytes[..8].copy_from_slice(b"XADrow04");
    bytes[8..40].copy_from_slice(&previous);
    bytes[40..72].copy_from_slice(&before);
    bytes[72..104].copy_from_slice(&after);
    bytes[104..112].copy_from_slice(&(strand as u64).to_le_bytes());
    bytes[112..120].copy_from_slice(&h.to_le_bytes());
    bytes[120..].copy_from_slice(&row.bytes());
    digest(&bytes)
}
// A v19 period reserves the next period's issuance at conversion.
const ACTIVE_LIMIT: u64 = if cfg!(feature = "renewal-v19") {
    CAP
} else {
    CARRY
};

#[cfg(feature = "renewal-v19")]
impl Book {
    fn close(&mut self) {
        let high = self.issued + self.moved_high;
        self.reduction = high.saturating_sub(CARRY);
        self.opening_low = (self.issued + self.moved_low).min(CARRY);
        self.opening_high = high.min(CARRY);
        self.moved_low = 0;
        self.moved_high = 0;
        self.issued = 0;
        self.rewards.fill(0);
        self.payments.fill(0);
        self.held = 0;
    }
}

pub const PROTECTED: u64 = if cfg!(feature = "renewal-v19") {
    MIN_FEE + 1
} else {
    0
};
pub const BASIS: u64 = CARRY - PERIOD * 8_448 * PROTECTED;

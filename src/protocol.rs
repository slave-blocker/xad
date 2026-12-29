//! Shared, integer-only protocol rules. Heights are per strand. The first
//! block after genesis has height one. Output IDs use per-master slots.
use crate::codec::{Decode, Encode, Reader};
use crate::{Error, RING_SIZE, Result, require};

/// Last master of the preceding 16-month interval, or genesis.
pub(crate) fn previous_period(height: u64) -> u64 {
    height.saturating_sub(1) / RETAIN * RETAIN
}

pub const STRANDS: usize = 8;
pub const TARGET_SECONDS: u64 = 120;
pub const DECIMAL_PLACES: usize = 4;
pub const ATOMS_PER_XAD: u64 = 10u64.pow(DECIMAL_PLACES as u32);
pub const INITIAL_SUBSIDY: u64 = 264 * ATOMS_PER_XAD / 10;
pub const TAIL_SUBSIDY: u64 = 6 * ATOMS_PER_XAD / 10;

pub const STANDARD_MONTH: u64 = 30 * 86_400 / TARGET_SECONDS;
pub const BLOCKS_PER_MONTH: u64 = STANDARD_MONTH;
pub const RETAIN: u64 = 16 * BLOCKS_PER_MONTH;
/// A full history has two halves. Only the newer half survives each cut.
pub const HISTORY_LIMIT: u64 = 2 * RETAIN;
/// After three periods the entire next window pays the tail subsidy.
/// Four rotating periods keep both live halves and their predecessor
/// distinct. The sealed parent, never a lap number, identifies a period.
pub const LOOP_START: u64 = 3 * RETAIN;
pub const MAX_HEIGHT: u64 = 7 * RETAIN;
const CYCLE: u64 = MAX_HEIGHT - LOOP_START;

/// A block number is unique within the retained history. Its number
/// and finite phase together form a bounded internal coordinate.
pub const fn block_number(height: u64) -> u64 {
    if height == 0 {
        0
    } else {
        (height - 1) % HISTORY_LIMIT + 1
    }
}

pub(crate) fn write_position(height: u64, out: &mut Vec<u8>) {
    let phase = height.saturating_sub(1) / HISTORY_LIMIT;
    ((phase << 32) | block_number(height)).encode(out);
}

pub(crate) fn read_position(input: &mut Reader<'_>) -> Result<u64> {
    let wire = u64::decode(input)?;
    let number = wire & u64::from(u32::MAX);
    let phase = wire >> 32;
    require(
        (1..=HISTORY_LIMIT).contains(&number) && phase <= 3,
        "invalid block number",
    )?;
    let height = phase * HISTORY_LIMIT + number;
    require(height <= MAX_HEIGHT, "invalid block phase")?;
    Ok(height)
}

pub fn next_height(tip: u64) -> u64 {
    if tip == MAX_HEIGHT {
        LOOP_START + 1
    } else {
        tip + 1
    }
}

/// Compare old labels on the same axis as a master in the first
/// period after wrap. Only for arithmetic, never for looking up an ID.
pub fn linear_height(height: u64, tip: u64) -> u64 {
    if tip > LOOP_START
        && tip <= LOOP_START + RETAIN
        && height > MAX_HEIGHT - RETAIN
        && height <= MAX_HEIGHT
    {
        height - CYCLE
    } else {
        height
    }
}

/// Distance along a retained branch. Callers must also check the exact
/// master ID or label at the resulting position.
pub(crate) fn distance(from: u64, to: u64) -> Option<u64> {
    if from > MAX_HEIGHT || to > MAX_HEIGHT {
        return None;
    }
    let n = if to < from && to > LOOP_START {
        (to + CYCLE).checked_sub(from)?
    } else {
        to.checked_sub(from)?
    };
    (n <= HISTORY_LIMIT).then_some(n)
}

pub(crate) fn advance(from: u64, count: u64) -> Option<u64> {
    if from > MAX_HEIGHT || count > HISTORY_LIMIT {
        return None;
    }
    let end = from + count;
    Some(if end > MAX_HEIGHT { end - CYCLE } else { end })
}
/// Payment confirmations, including the funding master. Each qualifying
/// local or side master counts once regardless of mining difficulty.
pub const SPEND_AGE: u64 = 10;
/// Blocks reserved for each of the claim and refund windows on a strand.
pub(crate) const SWAP_MARGIN: u64 = 2 * SPEND_AGE;
/// Each distinct confirming master contributes one, on any strand.
pub const REWARD_AGE: u64 = 60;

/// Minimum local distances permitted by a ticket's confirmed ancestry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpendAges {
    pub payment: u64,
    pub reward: u64,
}

impl Default for SpendAges {
    fn default() -> Self {
        Self {
            payment: SPEND_AGE,
            reward: REWARD_AGE,
        }
    }
}

impl SpendAges {
    pub(crate) fn valid(self) -> bool {
        (1..=SPEND_AGE).contains(&self.payment) && (1..=REWARD_AGE).contains(&self.reward)
    }

    pub(crate) fn later(self, distance: u64) -> Self {
        Self {
            payment: (self.payment + distance).min(SPEND_AGE),
            reward: (self.reward + distance).min(REWARD_AGE),
        }
    }

    pub(crate) fn stricter_than(self, other: Self) -> bool {
        self.payment > other.payment || self.reward > other.reward
    }

    pub(crate) fn youngest(self) -> u64 {
        self.payment.min(self.reward)
    }
}
pub const MIN_BLOCK_OUTPUTS: usize = 16;
/// One atom per newly covered master. A single guest step can advance
/// each strand by at most MAX_HEIGHT, even across a label rollover.
pub const MAX_PROVER_REWARD: u64 = if cfg!(feature = "paid-checkpoints") {
    STRANDS as u64 * MAX_HEIGHT
} else {
    0
};

/// One atom per master gives ticket coverage and public issuance the same
/// range. Zero represents an omitted, unpaid or already settled claim.
pub(crate) fn valid_checkpoint_amount(amount: u64) -> bool {
    #[cfg(feature = "paid-checkpoints")]
    if amount != 0 {
        return (crate::zerosync::MIN_CHECKPOINT_MASTERS..=MAX_PROVER_REWARD).contains(&amount);
    }
    amount == 0
}

pub const PROVER_INDEX: u32 = MIN_BLOCK_OUTPUTS as u32;
// Before the first subsidy matures, the coinbase supplies all outputs.
pub const BOOTSTRAP_HEIGHTS: u64 = REWARD_AGE;
pub const BOOTSTRAP_OUTPUTS: usize = MIN_BLOCK_OUTPUTS;
const _: () = assert!(TAIL_SUBSIDY >= MIN_BLOCK_OUTPUTS as u64);
/// Reserve one byte of slot numbers for miner outputs. The index selects
/// the reward or payment lock even across a history cutoff.
pub const FIRST_PAYMENT_INDEX: u32 = 256;
pub const MINER_SHARE: u64 = INITIAL_SUBSIDY / BOOTSTRAP_OUTPUTS as u64;
const _: () = assert!(INITIAL_SUBSIDY == MINER_SHARE * BOOTSTRAP_OUTPUTS as u64);

/// Only the two nonrepeating initial periods pay the high subsidy.
pub const fn subsidy(height: u64) -> u64 {
    match height {
        0 => 0,
        1..=HISTORY_LIMIT => INITIAL_SUBSIDY,
        _ => TAIL_SUBSIDY,
    }
}

/// Every non-genesis master pays at least one reward. Count all payment
/// outputs, including change and every member of a renewal batch.
pub const fn coinbase_outputs(payment_outputs: usize) -> usize {
    if cfg!(feature = "paid-checkpoints") {
        MIN_BLOCK_OUTPUTS
    } else if payment_outputs < MIN_BLOCK_OUTPUTS {
        MIN_BLOCK_OUTPUTS - payment_outputs
    } else {
        1
    }
}

/// Assign indivisible leftover atoms to the first slots in order.
pub fn reward_share(total: u64, count: usize, slot: u32) -> Option<u64> {
    if count > MIN_BLOCK_OUTPUTS || slot as usize >= count {
        return None;
    }
    let n = count as u64;
    Some(total / n + u64::from(u64::from(slot) < total % n))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Strand(u8);

impl Strand {
    pub fn new(value: u8) -> Result<Self> {
        require((value as usize) < STRANDS, "invalid strand")?;
        Ok(Self(value))
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }

    pub fn all() -> [Self; STRANDS] {
        std::array::from_fn(|i| Self(i as u8))
    }
}

impl Encode for Strand {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}

impl Decode for Strand {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Self::new(u8::decode(input)?)
    }
}

/// Permanent height-zero roots. They create no pool, ticket or spendable outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenesisBlock {
    pub strand: Strand,
    pub height: u64,
    pub parent: crate::Hash,
    pub issued: u64,
}

impl GenesisBlock {
    const fn new(index: u8) -> Self {
        Self {
            strand: Strand(index),
            height: 0,
            parent: [0; 32],
            issued: 0,
        }
    }

    pub fn id(&self) -> crate::Hash {
        let domain: &[u8] = if cfg!(feature = "paid-checkpoints") {
            b"genesis/paid-checkpoints/v3"
        } else {
            b"genesis/expiry-pools/4dp/v8"
        };
        crate::crypto::hash(domain, &[&self.bytes()])
    }
}

pub static GENESIS_BLOCKS: [GenesisBlock; STRANDS] = [
    GenesisBlock::new(0),
    GenesisBlock::new(1),
    GenesisBlock::new(2),
    GenesisBlock::new(3),
    GenesisBlock::new(4),
    GenesisBlock::new(5),
    GenesisBlock::new(6),
    GenesisBlock::new(7),
];

impl Encode for GenesisBlock {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        self.height.encode(out);
        self.parent.encode(out);
        self.issued.encode(out);
    }
}

impl Decode for GenesisBlock {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let block = Self {
            strand: Strand::decode(input)?,
            height: u64::decode(input)?,
            parent: input.array()?,
            issued: u64::decode(input)?,
        };
        require(
            block == GENESIS_BLOCKS[block.strand.index()],
            "invalid genesis block",
        )?;
        Ok(block)
    }
}

/// The first cut is at month 32. The retained half counts toward the next
/// 32 months, so all subsequent cuts are 16 months apart.
pub(crate) fn last_cutoff(tip: u64) -> u64 {
    if tip < HISTORY_LIMIT {
        return 0;
    }
    tip - tip % RETAIN
}

/// First position in the linear accounting window. For physical block
/// labels across the wrap use Ledger::first_height().
pub fn first_retained(tip: u64) -> u64 {
    last_cutoff(tip).saturating_sub(RETAIN) + 1
}

/// The output survives the end of its own 16-month half and expires at
/// the end of the next one. That last master may still include its spend.
pub fn expiry(height: u64) -> Result<u64> {
    require((1..=MAX_HEIGHT).contains(&height), "invalid output height")?;
    advance(height.next_multiple_of(RETAIN), RETAIN).ok_or(Error("invalid expiry"))
}

/// A conditional output must settle in its funding period. It cannot
/// renew, even though its record survives the rollover.
pub(crate) fn check_swap_window(funded_at: u64, refund_at: u64) -> Result<()> {
    require(
        funded_at > 0
            && refund_at <= MAX_HEIGHT
            && refund_at.saturating_sub(funded_at) >= SPEND_AGE + SWAP_MARGIN,
        "insufficient time to claim after maturity",
    )?;
    let last = funded_at
        .checked_next_multiple_of(RETAIN)
        .ok_or(Error("swap rollover overflow"))?;
    require(
        last.saturating_sub(refund_at) >= SWAP_MARGIN,
        "insufficient time to refund before rollover",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutputId {
    pub height: u64,
    pub index: u32,
}

impl OutputId {
    pub fn month(self) -> u64 {
        self.height.saturating_sub(1) / BLOCKS_PER_MONTH
    }

    pub fn eligible(self, at: u64) -> bool {
        self.eligible_with(at, SpendAges::default())
    }

    pub(crate) fn eligible_with(self, at: u64, ages: SpendAges) -> bool {
        if !ages.valid() {
            return false;
        }
        let age = if self.index < FIRST_PAYMENT_INDEX {
            ages.reward
        } else {
            ages.payment
        };
        let h = linear_height(self.height, at);
        at <= MAX_HEIGHT && h >= first_retained(at.saturating_sub(1)) && at.saturating_sub(h) >= age
    }
}

impl Encode for OutputId {
    fn encode(&self, out: &mut Vec<u8>) {
        self.height.encode(out);
        self.index.encode(out);
    }
}

impl Decode for OutputId {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let height = u64::decode(input)?;
        require((1..=MAX_HEIGHT).contains(&height), "invalid output height")?;
        Ok(Self {
            height,
            index: u32::decode(input)?,
        })
    }
}

pub type References = [OutputId; RING_SIZE];

/// The first reward of month 16 is an ordinary decoy even if every
/// earlier payment in that month created only conditional swap outputs.
pub(crate) fn monthly_rings(start: u64, at: u64) -> bool {
    at.saturating_sub(linear_height(start.saturating_add(1), at).saturating_sub(1))
        > RETAIN - BLOCKS_PER_MONTH + REWARD_AGE
}

/// Ordinary payments and registration funding follow the monthly rule.
/// Renewal rings use the older period. Only ferry participants register.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RingPolicy {
    Payment,
    Renewal,
}

/// Check a ring for ordinary payment selection.
pub fn validate_references(ids: &References, at: u64) -> Result<()> {
    validate_references_with(ids, at, SpendAges::default())
}

pub(crate) fn validate_references_with(ids: &References, at: u64, ages: SpendAges) -> Result<()> {
    check_ring(ids, at, ages, RingPolicy::Payment)
}

fn check_ring(ids: &References, at: u64, ages: SpendAges, policy: RingPolicy) -> Result<()> {
    require(
        ids.iter().all(|id| id.eligible_with(at, ages)),
        "expired or immature ring member",
    )?;
    let start = previous_period(ids[0].height);
    let monthly = match policy {
        RingPolicy::Payment => monthly_rings(start, at),
        RingPolicy::Renewal => {
            require(
                linear_height(start + 1, at) + RETAIN - 1 == previous_period(at),
                "renewal needs older inputs",
            )?;
            false
        }
    };
    for pair in ids.windows(2) {
        require(pair[0] < pair[1], "unordered or duplicate ring member")?;
        require(
            previous_period(pair[1].height) == start,
            "ring crosses an expiry period",
        )?;
        if monthly {
            require(
                pair[0].month() != pair[1].month(),
                "two ring members in one month",
            )?;
        }
    }
    Ok(())
}

/// Checking every input separately would still allow a transaction to
/// combine one legal older ring with a legal current one.
#[cfg(test)]
pub(crate) fn validate_transaction_rings<'a>(
    rings: impl IntoIterator<Item = &'a References>,
    at: u64,
) -> Result<()> {
    validate_rings_with(rings, at, SpendAges::default(), RingPolicy::Payment)
}

pub(crate) fn validate_rings_with<'a>(
    rings: impl IntoIterator<Item = &'a References>,
    at: u64,
    ages: SpendAges,
    policy: RingPolicy,
) -> Result<()> {
    let mut rings = rings.into_iter();
    let first = rings.next().ok_or(Error("missing input ring"))?;
    check_ring(first, at, ages, policy)?;
    let start = previous_period(first[0].height);
    for ring in rings {
        check_ring(ring, at, ages, policy)?;
        require(
            previous_period(ring[0].height) == start,
            "transaction crosses expiry periods",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renewal_rings_allow_one_month_but_still_require_mature_distinct_old_outputs() {
        let renew = |ring: &References, at| {
            validate_rings_with([ring], at, SpendAges::default(), RingPolicy::Renewal)
        };
        for end in [RETAIN, HISTORY_LIMIT, MAX_HEIGHT] {
            let ring = std::array::from_fn(|i| OutputId {
                height: end,
                index: FIRST_PAYMENT_INDEX + i as u32,
            });
            let mature = advance(end, SPEND_AGE).unwrap();
            renew(&ring, mature).unwrap();
            assert!(validate_references(&ring, mature).is_err());
            assert!(renew(&ring, mature - 1).is_err());
            let last = advance(end, RETAIN).unwrap();
            renew(&ring, last).unwrap();
            assert!(renew(&ring, next_height(last)).is_err());
            let mut reversed = ring;
            reversed.swap(0, 1);
            assert!(renew(&reversed, mature).is_err());
            let mut duplicate = ring;
            duplicate[1] = duplicate[0];
            assert!(renew(&duplicate, mature).is_err());
        }
    }

    #[test]
    fn reward_split_covers_every_shortfall_and_preserves_every_atom() {
        for (outputs, count) in [
            (0, 16),
            (1, 15),
            (5, 11),
            (14, 2),
            (15, 1),
            (16, 1),
            (64, 1),
        ] {
            let expected = if cfg!(feature = "paid-checkpoints") {
                16
            } else {
                count
            };
            assert_eq!(coinbase_outputs(outputs), expected);
        }
        for count in 1..=MIN_BLOCK_OUTPUTS {
            for total in [INITIAL_SUBSIDY, TAIL_SUBSIDY, TAIL_SUBSIDY + 1, u64::MAX] {
                let shares: Vec<_> = (0..count as u32)
                    .map(|i| reward_share(total, count, i).unwrap())
                    .collect();
                assert_eq!(shares.iter().sum::<u64>(), total);
                assert!(shares.is_sorted_by(|a, b| a >= b));
                assert!(shares[0] - shares[count - 1] <= 1);
                assert_eq!(reward_share(total, count, count as u32), None);
            }
        }
        assert_eq!(reward_share(6000, 0, 0), None);
        assert_eq!(reward_share(6000, 17, 0), None);
    }

    #[test]
    fn block_one_repeats_without_genesis_or_bootstrap() {
        assert_eq!(block_number(0), 0);
        assert_eq!(block_number(HISTORY_LIMIT), 691_200);
        assert_eq!(subsidy(HISTORY_LIMIT), INITIAL_SUBSIDY);
        for last in [HISTORY_LIMIT, 2 * HISTORY_LIMIT, 3 * HISTORY_LIMIT] {
            let first = next_height(last);
            assert_eq!(block_number(first), 1);
            assert_eq!(subsidy(first), TAIL_SUBSIDY);
            assert_eq!(coinbase_outputs(0), MIN_BLOCK_OUTPUTS);
        }
        let mut h = 0;
        for _ in 0..MAX_HEIGHT + CYCLE {
            let next = next_height(h);
            assert_eq!(block_number(next), block_number(h) % HISTORY_LIMIT + 1);
            assert!((1..=MAX_HEIGHT).contains(&next));
            h = next;
        }
        assert_eq!(h, MAX_HEIGHT);
    }

    #[test]
    fn phase_and_number_are_canonical() {
        for h in [
            1,
            HISTORY_LIMIT,
            HISTORY_LIMIT + 1,
            LOOP_START + 1,
            MAX_HEIGHT,
        ] {
            let mut wire = vec![];
            write_position(h, &mut wire);
            assert_eq!(wire[..4], (block_number(h) as u32).to_le_bytes());
            assert_eq!(read_position(&mut Reader::new(&wire)), Ok(h));
        }
        for wire in [
            0u64,
            1 << 32,
            HISTORY_LIMIT + 1,
            (3 << 32) + RETAIN + 1,
            u64::MAX,
        ] {
            assert!(read_position(&mut Reader::new(&wire.to_le_bytes())).is_err());
        }
    }

    #[test]
    fn retained_age_and_expiry_cross_the_phase_wrap() -> Result<()> {
        let id = OutputId {
            height: MAX_HEIGHT,
            index: FIRST_PAYMENT_INDEX,
        };
        let end = expiry(id.height)?;
        assert_eq!(end, LOOP_START + RETAIN);
        assert!(!id.eligible(LOOP_START + SPEND_AGE - 1));
        assert!(id.eligible(LOOP_START + SPEND_AGE));
        assert!(id.eligible(end));
        assert!(!id.eligible(end + 1));
        for n in [0, 1, RETAIN - 1, RETAIN, HISTORY_LIMIT] {
            let from = MAX_HEIGHT - 2;
            assert_eq!(distance(from, advance(from, n).unwrap()), Some(n));
        }
        assert_eq!(distance(MAX_HEIGHT, LOOP_START), None);
        assert_eq!(advance(MAX_HEIGHT, HISTORY_LIMIT + 1), None);
        Ok(())
    }
}

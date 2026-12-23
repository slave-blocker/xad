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
pub const SPEND_AGE: u64 = 10;
/// Blocks reserved for each of the claim and refund windows on a strand.
pub(crate) const SWAP_MARGIN: u64 = 2 * SPEND_AGE;
pub const REWARD_AGE: u64 = 60;
pub const BOOTSTRAP_HEIGHTS: u64 = 60;
pub const BOOTSTRAP_OUTPUTS: usize = 16;
pub const MIN_PAYMENTS: usize = 16;
/// Reserve one byte of slot numbers for miner outputs. The index alone
/// determines maturity, even for references across a history cutoff.
pub const FIRST_PAYMENT_INDEX: u32 = 256;
pub const MINER_SHARE: u64 = INITIAL_SUBSIDY / BOOTSTRAP_OUTPUTS as u64;
const _: () = assert!(INITIAL_SUBSIDY == MINER_SHARE * BOOTSTRAP_OUTPUTS as u64);

/// Absolute height on this strand. The first cut pays the last initial reward.
pub const fn subsidy(height: u64) -> u64 {
    match height {
        0 => 0,
        1..=HISTORY_LIMIT => INITIAL_SUBSIDY,
        _ => TAIL_SUBSIDY,
    }
}

/// Lifetime issuance in atoms, including the subsidy at this height.
pub fn issued_at(height: u64) -> u128 {
    let initial = height.min(HISTORY_LIMIT);
    u128::from(initial) * u128::from(INITIAL_SUBSIDY)
        + u128::from(height - initial) * u128::from(TAIL_SUBSIDY)
}

pub const fn coinbase_outputs(height: u64) -> usize {
    if height == 0 {
        0
    } else if height <= BOOTSTRAP_HEIGHTS {
        BOOTSTRAP_OUTPUTS
    } else {
        1
    }
}

pub const fn minimum_payments(height: u64) -> usize {
    if height <= BOOTSTRAP_HEIGHTS {
        0
    } else {
        MIN_PAYMENTS
    }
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
        crate::crypto::hash(b"genesis/expiry-pools/4dp/v7", &[&self.bytes()])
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

/// Cut after validating the master at the cutoff height.
pub fn first_retained(tip: u64) -> u64 {
    last_cutoff(tip).saturating_sub(RETAIN) + 1
}

/// The output survives the end of its own 16-month half and expires at
/// the end of the next one. That last master may still include its spend.
pub fn expiry(height: u64) -> Result<u64> {
    require(height != 0, "no genesis outputs")?;
    height
        .checked_next_multiple_of(RETAIN)
        .and_then(|end| end.checked_add(RETAIN))
        .ok_or(Error("expiry overflow"))
}

/// A conditional output must settle in its funding period. It cannot
/// enter a renewal batch, even though its record survives the rollover.
pub(crate) fn check_swap_window(funded_at: u64, refund_at: u64) -> Result<()> {
    require(
        funded_at > 0 && refund_at.saturating_sub(funded_at) >= SPEND_AGE + SWAP_MARGIN,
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
        let age = if self.index < FIRST_PAYMENT_INDEX {
            REWARD_AGE
        } else {
            SPEND_AGE
        };
        self.height >= first_retained(at.saturating_sub(1)) && at.saturating_sub(self.height) >= age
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
        require(height > 0, "invalid output height")?;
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
    at.saturating_sub(start) > RETAIN - BLOCKS_PER_MONTH + REWARD_AGE
}

/// A ring belongs to its source period. At rollover old rings keep their
/// monthly rule while the new period starts its own decoy population.
pub fn validate_references(ids: &References, at: u64) -> Result<()> {
    require(
        ids.iter().all(|id| id.eligible(at)),
        "expired or immature ring member",
    )?;
    let start = previous_period(ids[0].height);
    let monthly = monthly_rings(start, at);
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
pub(crate) fn validate_transaction_rings<'a>(
    rings: impl IntoIterator<Item = &'a References>,
    at: u64,
) -> Result<()> {
    let mut rings = rings.into_iter();
    let first = rings.next().ok_or(Error("missing input ring"))?;
    validate_references(first, at)?;
    let start = previous_period(first[0].height);
    for ring in rings {
        validate_references(ring, at)?;
        require(
            previous_period(ring[0].height) == start,
            "transaction crosses expiry periods",
        )?;
    }
    Ok(())
}

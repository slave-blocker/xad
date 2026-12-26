//! The master commits to each ordered slave body and repeats its ordered
//! key images. Slaves have no proof of work or independent reward.
mod miner;
mod packing;
pub use miner::Coinbase;
pub(crate) use packing::Packing;
pub use packing::SLAVE_TARGET_BYTES;

use crate::codec::{Decode, Encode, Reader, put_list};
use crate::crypto::{curve::Compressed, hash, relation::Proof};
use crate::difficulty::MAX_BLOCK_BYTES;
use crate::output::{Address, Output};
use crate::pool::MasterPool;
use crate::protocol::{
    BOOTSTRAP_HEIGHTS, MIN_BLOCK_OUTPUTS, REWARD_AGE, SPEND_AGE, SpendAges, Strand,
    coinbase_outputs, previous_period, reward_share,
};
use crate::ticket::{Solution, Ticket, VerifyWork, monero::ParentProof};
use crate::transaction::{
    BATCH_SIZE, Effects, MAX_INPUTS, MIN_SIGNED_INPUT_BYTES, PAYMENT_LIMIT, Transaction, View,
};
use crate::{Error, Hash, Result, require};
use rand_core::CryptoRngCore;

// A complete group cannot be split among masters. Allow up to 32 KiB
// per member including its share of header and coinbase overhead. A
// single group may need two extra range proofs after a supply reduction.
pub(crate) const BATCH_BLOCK_FLOOR: usize = BATCH_SIZE * 32 * 1024;
const _: () = assert!(BATCH_BLOCK_FLOOR <= MAX_BLOCK_BYTES);
const MAX_SLAVES: usize = 2048;
const MINER_SLAVE: u16 = 1 << 15;
const MASTER_FORMAT: u8 = if cfg!(feature = "paid-checkpoints") {
    0x50
} else {
    0x78
};
const RENEWAL_FORMAT: u8 = if cfg!(feature = "paid-checkpoints") {
    0x40
} else {
    0x68
};
// Every payment has at least one signed input. Bound both wire lists
// before decoding, then check the actual body length including its header.
const MAX_SLAVE_PAYMENTS: usize = SLAVE_TARGET_BYTES / MIN_SIGNED_INPUT_BYTES;
const MAX_SLAVE_IMAGES: usize = BATCH_SIZE;
const _: () = assert!(MAX_SLAVE_PAYMENTS <= u8::MAX as usize);
const _: () = assert!(MAX_SLAVE_IMAGES >= MAX_SLAVE_PAYMENTS);
const _: () = assert!(MAX_SLAVE_IMAGES >= MAX_INPUTS);
const _: () = assert!(BATCH_SIZE * MIN_SIGNED_INPUT_BYTES > SLAVE_TARGET_BYTES);
const _: () = assert!(MAX_SLAVE_IMAGES * crate::RING_SIZE <= u16::MAX as usize);

#[derive(Clone)]
pub struct Slave {
    height: u64,
    transactions: Vec<Transaction>,
    coinbase: Option<Coinbase>,
}

impl Slave {
    pub fn transaction_count(&self) -> usize {
        self.transactions.len() + usize::from(self.coinbase.is_some())
    }

    /// Ordinary spends only. Issuance is available via coinbase().
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    fn summary(&self) -> Result<Summary> {
        let bytes = self.bytes();
        packing::check_size(self.transaction_count(), bytes.len())?;
        Ok(Summary {
            hash: hash(b"slave", &[&bytes]),
            payments: self.transactions.len() as u8,
            advance: 0,
            reward_advance: 0,
            extra_rewards: match self.coinbase() {
                Some(tx) if self.height > BOOTSTRAP_HEIGHTS => {
                    tx.outputs().len().min(MIN_BLOCK_OUTPUTS).saturating_sub(1) as u8
                }
                _ => 0,
            },
            images: self
                .transactions
                .iter()
                .flat_map(Transaction::images)
                .collect(),
        })
    }
}

impl Encode for Slave {
    fn encode(&self, out: &mut Vec<u8>) {
        crate::protocol::write_position(self.height, out);
        if let Some(tx) = self.coinbase() {
            (MINER_SLAVE | 1).encode(out);
            0u16.encode(out);
            tx.encode(out);
            return;
        }
        (self.transactions.len() as u16).encode(out);
        0u16.encode(out); // Reserved in the expiry-pool format.
        for tx in &self.transactions {
            tx.encode(out);
        }
    }
}

impl Decode for Slave {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let start = input.remaining();
        let height = crate::protocol::read_position(input)?;
        let tag = u16::decode(input)?;
        let count = usize::from(tag & !MINER_SLAVE);
        require(u16::decode(input)? == 0, "nonzero reserved slave field")?;
        if tag & MINER_SLAVE != 0 {
            require(count == 1, "expected one coinbase")?;
            let coinbase = Coinbase::decode(input)?;
            require(coinbase.height() == height, "wrong coinbase height")?;
            return Ok(Self {
                height,
                coinbase: Some(coinbase),
                transactions: Vec::new(),
            });
        }
        require(count > 0, "empty slave block")?;
        require(
            count <= MAX_SLAVE_PAYMENTS,
            "invalid slave transaction count",
        )?;
        // Stop as soon as the byte budget is exceeded, even when the
        // advertised list contains many more large transactions.
        let mut transactions = Vec::new();
        for _ in 0..count {
            transactions.push(Transaction::decode(input)?);
            packing::check_size(count, start - input.remaining())?;
        }
        Ok(Self {
            height,
            transactions,
            coinbase: None,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Summary {
    hash: Hash,
    payments: u8,
    // Reuse the zero high byte of the former u16 payment count. The first
    // 60 rewards still have 16 implicit slots. All earlier valid summaries
    // therefore keep their exact bytes and signatures.
    extra_rewards: u8,
    // High nibble of the allocation byte in the final summary. Zero
    // preserves the original ten-confirmation rule and its signed bytes.
    advance: u8,
    // The coinbase has no payments or images. Its count byte instead
    // encodes 60 minus the reward age, preserving legacy zero bytes.
    reward_advance: u8,
    images: Vec<Compressed>,
}

impl Summary {
    // A batch is always larger than a normal slave. The authenticated body
    // must contain exactly one group with 64 independent authorizations.
    fn is_batch(&self) -> bool {
        self.payments == 1 && self.images.len() == BATCH_SIZE
    }

    fn signed_payments(&self) -> Result<usize> {
        require(
            self.extra_rewards == 0 && self.advance == 0 && self.reward_advance == 0,
            "reward count outside coinbase",
        )?;
        let groups = usize::from(self.payments);
        if self.is_batch() {
            return Ok(BATCH_SIZE);
        }
        require(
            (1..=MAX_SLAVE_PAYMENTS).contains(&groups)
                && (groups..=groups * MAX_INPUTS).contains(&self.images.len()),
            "invalid slave payment count",
        )?;
        Ok(groups)
    }
}

impl Encode for Summary {
    fn encode(&self, out: &mut Vec<u8>) {
        self.hash.encode(out);
        (if self.images.is_empty() {
            self.reward_advance
        } else {
            self.payments
        })
        .encode(out);
        (self.extra_rewards | self.advance << 4).encode(out);
        put_list(&self.images, out);
    }
}

impl Decode for Summary {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let hash = input.array()?;
        let count = u8::decode(input)?;
        let allocation = u8::decode(input)?;
        let images = input.list(MAX_SLAVE_IMAGES)?;
        let (payments, reward_advance) = if images.is_empty() {
            (0, count)
        } else {
            (count, 0)
        };
        Ok(Self {
            hash,
            payments,
            reward_advance,
            extra_rewards: allocation & 15,
            advance: allocation >> 4,
            images,
        })
    }
}

#[test]
fn earlier_signed_summaries_keep_their_bytes() -> Result<()> {
    // Both the bootstrap and single-output coinbases used the zero count.
    for (payments, inputs) in [(0u16, 0), (1, 1), (1, BATCH_SIZE), (2, 3)] {
        let mut original = [9u8; 32].bytes();
        payments.encode(&mut original);
        put_list(
            &vec![[1u8; crate::crypto::curve::WIDTH]; inputs],
            &mut original,
        );
        let mut summary = Summary::from_bytes(&original)?;
        assert_eq!(summary.bytes(), original);
        assert_eq!(summary.extra_rewards, 0);
        if payments != 0 {
            summary.signed_payments()?;
            summary.extra_rewards = 1;
            assert!(summary.signed_payments().is_err());
        }
    }
    Ok(())
}

#[derive(Clone)]
struct Master {
    strand: Strand,
    height: u64,
    timestamp: u64,
    ticket: Ticket,
    merged: Option<Box<ParentProof>>,
    reward: u64,
    pool: MasterPool,
    slaves: Vec<Summary>,
}

impl Master {
    fn reward_outputs(&self) -> usize {
        if self.height <= BOOTSTRAP_HEIGHTS {
            MIN_BLOCK_OUTPUTS
        } else {
            1 + usize::from(self.slaves.last().expect("checked coinbase").extra_rewards)
        }
    }

    fn check_layout(&self) -> Result<()> {
        let (last, payments) = self
            .slaves
            .split_last()
            .ok_or(Error("missing coinbase slave"))?;
        require(
            last.images.is_empty()
                && last.payments == 0
                && u64::from(last.advance) < SPEND_AGE
                && u64::from(last.reward_advance) < REWARD_AGE,
            "wrong coinbase position",
        )?;
        require(
            (1..=crate::protocol::MAX_HEIGHT).contains(&self.height),
            "invalid master position",
        )?;
        require(
            self.timestamp < crate::difficulty::CLOCK,
            "invalid master time",
        )?;
        let count = payments
            .iter()
            .try_fold(0usize, |n, s| -> Result<_> { Ok(n + s.signed_payments()?) })?;
        require(
            payments.iter().filter(|s| s.is_batch()).count() <= self.ticket.renewals().len(),
            "missing renewal ticket commitments",
        )?;
        let fees = self.pool.fees();
        if count == 0 {
            require(fees == 0, "fees without payments")?;
        } else {
            crate::transaction::check_payment_fee(fees, count)?;
        }
        if self.height <= BOOTSTRAP_HEIGHTS {
            require(
                count == 0
                    && last.extra_rewards == 0
                    && last.advance == 0
                    && last.reward_advance == 0
                    && fees == 0,
                "invalid initial allocation",
            )?;
        }
        // The signed summaries bound the possible number of outputs.
        // The actual bodies must establish the exact count before acceptance.
        require(
            (coinbase_outputs(count * PAYMENT_LIMIT)..=coinbase_outputs(count))
                .contains(&self.reward_outputs()),
            "impossible reward output count",
        )?;
        self.pool.check_balance(self.height, fees)?;
        require(
            self.reward == miner::reward_total(self.height, fees)?,
            "incorrect miner reward",
        )
    }

    fn message(&self) -> Hash {
        hash(b"master/sign", &[&self.bytes()])
    }
}

impl Encode for Master {
    fn encode(&self, out: &mut Vec<u8>) {
        // Bit 5 requires a single coinbase and signed payment counts. Bit 6 selects expiry pools. Bit 7 selects a parent proof.
        let format = if self.ticket.renewals().is_empty() {
            MASTER_FORMAT
        } else {
            RENEWAL_FORMAT
        };
        (format | self.strand.index() as u8 | (u8::from(self.merged.is_some()) << 7)).encode(out);
        crate::protocol::write_position(self.height, out);
        self.timestamp.encode(out);
        self.ticket.encode(out);
        if let Some(parent) = &self.merged {
            parent.encode(out);
        }
        self.reward.encode(out);
        self.pool.encode(out);
        put_list(&self.slaves, out);
    }
}

impl Decode for Master {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let tag = u8::decode(input)?;
        let format = tag & 0x78;
        require(
            matches!(format, MASTER_FORMAT | RENEWAL_FORMAT),
            "unsupported master format",
        )?;
        let master = Self {
            strand: Strand::new(tag & 7)?,
            height: crate::protocol::read_position(input)?,
            timestamp: u64::decode(input)?,
            ticket: Ticket::read(input, format == RENEWAL_FORMAT)?,
            merged: if tag & 0x80 != 0 {
                Some(Box::new(ParentProof::decode(input)?))
            } else {
                None
            },
            reward: u64::decode(input)?,
            pool: MasterPool::decode(input)?,
            slaves: input.list(MAX_SLAVES)?,
        };
        master.check_layout()?;
        Ok(master)
    }
}

/// The signed portion survives local body pruning. It cannot be submitted
/// as a block on its own.
#[derive(Clone)]
pub struct SignedMaster {
    #[cfg(feature = "paid-checkpoints")]
    pub(crate) attachment: Option<std::sync::Arc<crate::zerosync::Checkpoint>>,
    master: Master,
    signature: Proof,
}

impl Encode for SignedMaster {
    fn encode(&self, out: &mut Vec<u8>) {
        self.master.encode(out);
        self.signature.encode(out);
        #[cfg(feature = "paid-checkpoints")]
        crate::zerosync::write_attachment(self.attachment.as_ref(), out);
    }
}

impl Decode for SignedMaster {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            master: Master::decode(input)?,
            signature: Proof::decode(input)?,
            #[cfg(feature = "paid-checkpoints")]
            attachment: crate::zerosync::read_attachment(input)?,
        })
    }
}

impl SignedMaster {
    #[cfg(feature = "paid-checkpoints")]
    pub fn checkpoint_id(&self) -> Hash {
        self.master.ticket.checkpoint
    }
    #[cfg(feature = "paid-checkpoints")]
    pub fn checkpoint_coverage(&self) -> u64 {
        self.master.ticket.covered
    }
    #[cfg(feature = "paid-checkpoints")]
    pub(crate) fn paid_ticket(&self) -> &Ticket {
        &self.master.ticket
    }

    pub fn is_merge_mined(&self) -> bool {
        self.master.merged.is_some()
    }

    pub(crate) fn renewals(&self) -> &[Hash] {
        self.master.ticket.renewals()
    }

    pub(crate) fn extra_bytes(&self) -> usize {
        #[cfg(feature = "paid-checkpoints")]
        let extra = crate::zerosync::attachment_bytes(self.attachment.as_deref());
        #[cfg(not(feature = "paid-checkpoints"))]
        let extra = 0;
        extra
            + self.master.ticket.extra_bytes()
            + self
                .master
                .merged
                .as_ref()
                .map_or(0, |proof| proof.bytes().len())
    }

    pub fn strand(&self) -> Strand {
        self.master.strand
    }
    pub fn height(&self) -> u64 {
        self.master.height
    }
    pub fn number(&self) -> u64 {
        crate::protocol::block_number(self.height())
    }
    pub fn timestamp(&self) -> u64 {
        self.master.timestamp
    }
    pub fn parent(&self) -> Hash {
        self.ticket_tip(self.strand())
    }
    /// The signed ticket commits to one master ID per strand.
    pub fn ticket_tip(&self, strand: Strand) -> Hash {
        self.master.ticket.parent(strand)
    }
    pub(crate) fn side_links(&self) -> impl Iterator<Item = (Strand, Hash)> + '_ {
        Strand::all()
            .into_iter()
            .filter(|&s| s != self.strand())
            .map(|s| (s, self.ticket_tip(s)))
    }
    pub fn slave_count(&self) -> usize {
        self.master.slaves.len()
    }

    pub(crate) fn weight_limit(&self, standard: usize) -> usize {
        match self.master.slaves.as_slice() {
            [group, _] if group.is_batch() => standard.max(BATCH_BLOCK_FLOOR),
            _ => standard,
        }
    }

    pub(crate) fn payment_count(&self) -> usize {
        self.master
            .slaves
            .iter()
            .map(|s| usize::from(s.payments))
            .sum()
    }

    pub(crate) fn renewal_batches(&self) -> usize {
        self.master.slaves.iter().filter(|s| s.is_batch()).count()
    }

    /// Count each signed payment even when a batch occupies a single group.
    pub(crate) fn signed_payment_count(&self) -> usize {
        self.payment_count() + self.renewal_batches() * (BATCH_SIZE - 1)
    }

    pub fn slave_hash(&self, index: usize) -> Option<Hash> {
        self.master.slaves.get(index).map(|s| s.hash)
    }
    pub fn images(&self) -> impl Iterator<Item = Compressed> + '_ {
        self.master
            .slaves
            .iter()
            .flat_map(|s| s.images.iter().copied())
    }
    pub fn reward(&self) -> u64 {
        self.master.reward
    }

    /// Minimum age of current-period payment outputs for this master.
    /// The ticket's dependencies must justify any new early releases.
    pub fn payment_age(&self) -> u64 {
        SPEND_AGE - u64::from(self.master.slaves.last().expect("checked coinbase").advance)
    }

    fn encoded_reward_age(&self) -> u64 {
        REWARD_AGE
            - u64::from(
                self.master
                    .slaves
                    .last()
                    .expect("checked coinbase")
                    .reward_advance,
            )
    }

    // The first master of a new period cannot spend current-period rewards.
    // Carry the previous period's closing lock for a public supply replay.
    pub(crate) fn opening_reward_age(&self) -> Option<u64> {
        (self.height() == previous_period(self.height()) + 1).then(|| self.encoded_reward_age())
    }

    pub fn spend_ages(&self) -> SpendAges {
        let reward = if self.opening_reward_age().is_some() {
            REWARD_AGE
        } else {
            self.encoded_reward_age()
        };
        SpendAges {
            payment: self.payment_age(),
            reward,
        }
    }

    pub fn reward_outputs(&self) -> usize {
        self.master.reward_outputs()
    }

    /// Separate issuance in the final coinbase, outside the miner split.
    pub fn prover_reward(&self) -> u64 {
        self.pool().prover_reward()
    }

    pub fn reward_amount(&self, slot: u32) -> Option<u64> {
        if slot == crate::protocol::PROVER_INDEX && self.prover_reward() > 0 {
            return Some(self.prover_reward());
        }
        reward_share(self.reward(), self.reward_outputs(), slot)
    }

    pub(crate) fn check_output_count(&self, payments: usize) -> Result<()> {
        require(
            self.reward_outputs() == coinbase_outputs(payments),
            "wrong reward split for payment outputs",
        )
    }

    pub fn pool(&self) -> &MasterPool {
        &self.master.pool
    }

    pub(crate) fn raw_id(&self) -> Hash {
        hash(b"master", &[&self.master.bytes(), &self.signature.bytes()])
    }

    pub(crate) fn verify(
        &self,
        parent: Hash,
        difficulty: u64,
        verifier: &mut impl VerifyWork,
    ) -> Result<()> {
        self.master
            .ticket
            .verify_signature(&self.master.message(), &self.signature)?;
        self.master.ticket.verify(
            self.strand(),
            parent,
            difficulty,
            self.master.merged.as_deref(),
            verifier,
        )
    }

    pub(crate) fn check_slave(&self, index: usize, body: &Slave) -> Result<()> {
        let expected = self
            .master
            .slaves
            .get(index)
            .ok_or(Error("unknown slave index"))?;
        require(body.height == self.height(), "wrong slave height")?;
        if index + 1 == self.slave_count() {
            body.check_coinbase(
                self.strand(),
                self.reward(),
                self.reward_outputs(),
                self.prover_reward(),
            )?;
        } else {
            require(body.coinbase.is_none(), "unexpected coinbase")?;
        }
        require(
            body.transactions
                .iter()
                .all(|tx| tx.strand() == self.strand()),
            "wrong slave strand",
        )?;
        for tx in &body.transactions {
            if let Some(id) = tx.renewal_commitment() {
                require(
                    self.renewals().binary_search(&id).is_ok(),
                    "renewal missing from ticket",
                )?;
            }
        }
        let mut actual = body.summary()?;
        // Both ages belong to the signed master.
        actual.advance = expected.advance;
        actual.reward_advance = expected.reward_advance;
        require(&actual == expected, "slave hash or key images mismatch")
    }

    /// Authenticate a peer response against this local master and slot.
    pub fn decode_slave(&self, index: usize, bytes: &[u8]) -> Result<Slave> {
        require(bytes.len() <= MAX_BLOCK_BYTES, "oversized slave")?;
        let expected = self.slave_hash(index).ok_or(Error("unknown slave index"))?;
        require(hash(b"slave", &[bytes]) == expected, "slave hash mismatch")?;
        let body = Slave::from_bytes(bytes)?;
        self.check_slave(index, &body)?;
        Ok(body)
    }
}

/// A complete master and its corresponding slave blocks.
#[derive(Clone)]
pub struct Block {
    signed: SignedMaster,
    bodies: Vec<Slave>,
}

impl Encode for Block {
    fn encode(&self, out: &mut Vec<u8>) {
        self.signed.encode(out);
        for body in &self.bodies {
            body.encode(out);
        }
    }
}

impl Decode for Block {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let start = input.remaining();
        let signed = SignedMaster::decode(input)?;
        let mut bodies = Vec::new();
        for _ in 0..signed.slave_count() {
            bodies.push(Slave::decode(input)?);
            require(
                start - input.remaining() <= MAX_BLOCK_BYTES,
                "oversized block",
            )?;
        }
        Self::join(signed, bodies)
    }
}

fn total_fees<'a>(mut transactions: impl Iterator<Item = &'a Transaction>) -> Result<u64> {
    transactions.try_fold(0u64, |sum, tx| {
        sum.checked_add(tx.fee()).ok_or(Error("miner fee overflow"))
    })
}

impl Block {
    pub fn master(&self) -> &SignedMaster {
        &self.signed
    }
    pub fn slave(&self, index: usize) -> Option<&Slave> {
        self.bodies.get(index)
    }
    pub(crate) fn join(signed: SignedMaster, bodies: Vec<Slave>) -> Result<Self> {
        let block = Self { signed, bodies };
        block.check_bodies()?;
        Ok(block)
    }
    pub fn strand(&self) -> Strand {
        self.signed.strand()
    }
    pub fn height(&self) -> u64 {
        self.signed.height()
    }
    pub fn number(&self) -> u64 {
        crate::protocol::block_number(self.height())
    }
    pub fn timestamp(&self) -> u64 {
        self.signed.timestamp()
    }
    pub fn parent(&self) -> Hash {
        self.signed.parent()
    }
    pub fn slave_count(&self) -> usize {
        self.bodies.len()
    }

    /// Counts ordinary payments and the single coinbase.
    pub fn transaction_count(&self) -> usize {
        self.bodies.iter().map(Slave::transaction_count).sum()
    }

    /// Ordinary spends eligible for requeueing after a reorganization.
    pub fn transactions(&self) -> impl Iterator<Item = &Transaction> {
        self.bodies.iter().flat_map(|b| &b.transactions)
    }

    pub(crate) fn fees(&self) -> Result<u64> {
        total_fees(self.transactions())
    }

    pub fn reward(&self) -> u64 {
        self.signed.reward()
    }

    pub(crate) fn miner_slave(&self) -> &Slave {
        self.bodies.last().expect("validated miner slave")
    }

    pub fn coinbase(&self) -> &Coinbase {
        self.miner_slave().coinbase().expect("validated coinbase")
    }

    pub fn outputs(&self) -> impl Iterator<Item = &Output> {
        self.coinbase()
            .outputs()
            .iter()
            .chain(self.transactions().flat_map(Transaction::outputs))
    }

    pub(crate) fn assemble(
        solution: Solution,
        timestamp: u64,
        miner: Address,
        packing: Packing,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        let strand = solution.strand();
        let mut bodies = packing.bodies;
        let transactions = bodies.iter().flat_map(Slave::transactions);
        require(
            transactions.clone().all(|tx| tx.strand() == strand),
            "wrong transaction strand",
        )?;
        let fees = total_fees(transactions.clone())?;
        let rewards = coinbase_outputs(transactions.clone().map(|tx| tx.outputs().len()).sum());
        let pool = MasterPool::rollover(packing.height, packing.carry, fees, transactions)?;
        let reward = miner::reward_total(packing.height, fees)?;
        bodies.push(Slave::rewards(
            packing.height,
            strand,
            miner,
            reward,
            rewards,
            packing.scale,
            rng,
        )?);
        #[cfg(feature = "paid-checkpoints")]
        let pool = {
            let mut pool = pool;
            let amount = solution.candidate.prover_reward;
            if amount != 0 {
                let proof = solution
                    .candidate
                    .receipt
                    .as_deref()
                    .ok_or(Error("missing checkpoint"))?;
                bodies.last_mut().unwrap().pay_prover(
                    solution.ticket(),
                    proof,
                    packing.scale,
                    amount,
                )?;
                pool.issue_checkpoint(amount)?;
            }
            pool
        };
        require(
            packing.ages.valid() && (1..=REWARD_AGE).contains(&packing.opening_reward_age),
            "invalid spend ages",
        )?;
        let mut summaries = bodies
            .iter()
            .map(Slave::summary)
            .collect::<Result<Vec<_>>>()?;
        let last = summaries.last_mut().expect("just added coinbase");
        last.advance = (SPEND_AGE - packing.ages.payment) as u8;
        let reward_age = if packing.height == previous_period(packing.height) + 1 {
            require(
                packing.ages == SpendAges::default(),
                "early release at period start",
            )?;
            packing.opening_reward_age
        } else {
            packing.ages.reward
        };
        last.reward_advance = (REWARD_AGE - reward_age) as u8;
        let master = Master {
            strand,
            height: packing.height,
            timestamp: timestamp % crate::difficulty::CLOCK,
            ticket: solution.ticket().clone(),
            merged: solution.merged.clone(),
            reward,
            pool,
            slaves: summaries,
        };
        master.check_layout()?;
        #[cfg(feature = "paid-checkpoints")]
        let attachment = solution.attachment().cloned();
        let signature = solution.sign(&master.message(), rng);
        Ok(Self {
            signed: SignedMaster {
                master,
                signature,
                #[cfg(feature = "paid-checkpoints")]
                attachment,
            },
            bodies,
        })
    }

    fn check_bodies(&self) -> Result<()> {
        self.signed.master.check_layout()?;
        require(
            self.signed.slave_count() == self.bodies.len(),
            "wrong slave count",
        )?;
        self.signed
            .check_output_count(self.transactions().map(|tx| tx.outputs().len()).sum())?;
        for (index, body) in self.bodies.iter().enumerate() {
            self.signed.check_slave(index, body)?;
        }
        Ok(())
    }

    pub(crate) fn verify_payments(&self, view: &impl View) -> Result<Effects> {
        self.check_bodies()?;
        let mut effects = Effects::default();
        for tx in self.transactions() {
            effects.merge(tx.verify(view)?)?;
        }
        let fees = self.fees()?;
        let pool = self.master().pool();
        pool.check_balance(self.height(), fees)?;
        self.miner_slave()
            .add_coinbase_outputs(view, &mut effects)?;
        pool.check_migrations(self.height(), self.transactions())?;
        Ok(effects)
    }
}

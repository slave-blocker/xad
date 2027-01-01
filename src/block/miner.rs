//! A single input-free coinbase in the last slave spends the signed
//! allocation. Each slot's value follows from the total and the split count.
use super::{Effects, Slave, View};
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::output::{Address, Output};
use crate::protocol::{MIN_BLOCK_OUTPUTS, Strand, reward_share, subsidy};
use crate::{Error, Hash, Result, require};
use rand_core::CryptoRngCore;

#[derive(Clone)]
pub struct Coinbase {
    strand: Strand,
    height: u64,
    amount: u64,
    outputs: Vec<Output>,
}

impl Coinbase {
    pub fn height(&self) -> u64 {
        self.height
    }

    pub fn id(&self) -> Hash {
        hash(b"coinbase", &[&self.bytes()])
    }

    pub fn amount(&self) -> u64 {
        self.amount
    }

    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }
}

impl Encode for Coinbase {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        crate::protocol::write_position(self.height, out);
        self.amount.encode(out);
        (self.outputs.len() as u8).encode(out);
        for output in &self.outputs {
            output.encode(out);
        }
    }
}

impl Decode for Coinbase {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let strand = Strand::decode(input)?;
        let height = crate::protocol::read_position(input)?;
        let amount = u64::decode(input)?;
        let count = usize::from(u8::decode(input)?);
        require(
            height != 0
                && (1..=MIN_BLOCK_OUTPUTS + usize::from(cfg!(feature = "paid-checkpoints")))
                    .contains(&count),
            "wrong coinbase output count",
        )?;
        let outputs = (0..count)
            .map(|_| Output::decode(input))
            .collect::<Result<_>>()?;
        Ok(Self {
            strand,
            height,
            amount,
            outputs,
        })
    }
}

pub(super) fn reward_total(height: u64, fees: u64) -> Result<u64> {
    subsidy(height)
        .checked_add(fees)
        .ok_or(Error("miner reward overflow"))
}

impl Slave {
    pub(crate) fn rewards(
        height: u64,
        strand: Strand,
        miner: Address,
        total: u64,
        count: usize,
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(
            height > 0 && (1..=MIN_BLOCK_OUTPUTS).contains(&count),
            "invalid reward allocation",
        )?;
        let mut coinbase = Coinbase {
            strand,
            height,
            amount: total,
            outputs: Vec::with_capacity(count),
        };
        for i in 0..count {
            let amount =
                reward_share(total, count, i as u32).ok_or(Error("invalid reward slot"))?;
            coinbase
                .outputs
                .push(Output::reward(miner, strand, amount, scale, rng)?);
        }
        Ok(Self {
            height,
            coinbase: Some(coinbase),
            transactions: Vec::new(),
            #[cfg(feature = "paid-checkpoints")]
            evidence: None,
        })
    }

    pub fn coinbase(&self) -> Option<&Coinbase> {
        self.coinbase.as_ref()
    }

    pub(crate) fn check_coinbase(
        &self,
        strand: Strand,
        total: u64,
        count: usize,
        prover: u64,
    ) -> Result<()> {
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        require(self.transactions.is_empty(), "mixed coinbase slave")?;
        require(
            tx.strand == strand && tx.height == self.height,
            "wrong coinbase context",
        )?;
        require(
            Some(tx.amount) == total.checked_add(prover),
            "incorrect coinbase amount",
        )?;
        require(
            tx.outputs.len() == count + usize::from(prover > 0),
            "wrong coinbase output count",
        )?;
        if prover > 0 {
            tx.outputs[count].check_reward(prover)?;
        }
        for (i, output) in tx.outputs().iter().take(count).enumerate() {
            let amount =
                reward_share(total, count, i as u32).ok_or(Error("invalid reward slot"))?;
            output.check_reward(amount)?;
        }
        Ok(())
    }

    pub(crate) fn add_coinbase_outputs(
        &self,
        view: &impl View,
        effects: &mut Effects,
    ) -> Result<()> {
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        for output in tx.outputs() {
            effects.add_output(view, output)?;
        }
        Ok(())
    }
}

#[cfg(feature = "paid-checkpoints")]
impl Coinbase {
    fn prover_output(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Statement,
        scale: DecimalScale,
        amount: u64,
    ) -> Result<Output> {
        require(
            ticket.checkpoint == proof.id()
                && self.strand == proof.paying_strand()
                && amount == ticket.covered,
            "wrong prover allocation",
        )?;
        let seed = hash(b"prover/reward/v4", &[&ticket.bytes()]);
        Output::prover_reward(
            proof.beneficiary(),
            self.strand,
            amount,
            scale,
            &seed,
            crate::protocol::PROVER_INDEX as u8,
        )
    }
}

#[cfg(feature = "paid-checkpoints")]
impl Slave {
    pub(super) fn pay_prover(
        &mut self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Checkpoint,
        scale: DecimalScale,
        amount: u64,
    ) -> Result<()> {
        let tx = self.coinbase.as_mut().ok_or(Error("missing coinbase"))?;
        let output = tx.prover_output(ticket, proof, scale, amount)?;
        tx.amount = tx
            .amount
            .checked_add(amount)
            .ok_or(Error("coinbase overflow"))?;
        tx.outputs.push(output);
        Ok(())
    }

    pub(crate) fn check_prover(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Statement,
        scale: DecimalScale,
        amount: u64,
    ) -> Result<()> {
        if amount == 0 {
            return Ok(());
        }
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        let expected = tx.prover_output(ticket, proof, scale, amount)?;
        require(
            tx.outputs
                .get(MIN_BLOCK_OUTPUTS)
                .is_some_and(|o| o.bytes() == expected.bytes()),
            "incorrect prover payment",
        )
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/block/miner.rs");

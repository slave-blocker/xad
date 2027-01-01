//! A single input-free coinbase in the last slave spends the signed
//! allocation. Each slot's value follows from the total and the split count.
use super::{Effects, Slave, View};
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::output::{Address, Output};
use crate::protocol::{
    CONSERVATION_INDEX, MIN_BLOCK_OUTPUTS, PROVER_INDEX, ProofRewards, Strand, reward_share,
    subsidy,
};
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
            height != 0 && (MIN_BLOCK_OUTPUTS..=MIN_BLOCK_OUTPUTS + 2).contains(&count),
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
        scale: DecimalScale,
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        require(height > 0, "invalid reward height")?;
        let count = MIN_BLOCK_OUTPUTS;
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
        prover: ProofRewards,
    ) -> Result<()> {
        let count = MIN_BLOCK_OUTPUTS;
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        require(self.transactions.is_empty(), "mixed coinbase slave")?;
        require(
            tx.strand == strand && tx.height == self.height,
            "wrong coinbase context",
        )?;
        require(
            Some(tx.amount) == total.checked_add(prover.total()),
            "incorrect coinbase amount",
        )?;
        require(
            tx.outputs.len() == count + prover.outputs(),
            "wrong coinbase output count",
        )?;
        for (i, output) in tx.outputs.iter().enumerate().skip(count) {
            output.check_reward(prover.at(i as u32).ok_or(Error("unexpected prover slot"))?)?;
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

impl Coinbase {
    fn prover_outputs(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Statement,
        scale: DecimalScale,
        claims: ProofRewards,
    ) -> Result<Vec<Output>> {
        require(
            ticket.checkpoint == proof.id()
                && self.strand == proof.paying_strand()
                && claims == ticket.covered
                && claims.conservation() == proof.conservation_count(),
            "wrong prover allocation",
        )?;
        let seed = hash(b"prover/reward/v5", &[&ticket.bytes()]);
        let mut outputs = Vec::with_capacity(claims.outputs());
        for slot in [PROVER_INDEX, CONSERVATION_INDEX] {
            let Some(amount) = claims.at(slot) else {
                continue;
            };
            let address = if slot == PROVER_INDEX {
                proof.beneficiary()
            } else {
                proof
                    .conservation_beneficiary()
                    .ok_or(Error("missing conservation address"))?
            };
            outputs.push(Output::prover_reward(
                address,
                self.strand,
                amount,
                scale,
                &seed,
                slot as u8,
            )?);
        }
        Ok(outputs)
    }
}

impl Slave {
    pub(super) fn pay_prover(
        &mut self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Checkpoint,
        scale: DecimalScale,
        claims: ProofRewards,
    ) -> Result<()> {
        let tx = self.coinbase.as_mut().ok_or(Error("missing coinbase"))?;
        let outputs = tx.prover_outputs(ticket, proof, scale, claims)?;
        tx.amount = tx
            .amount
            .checked_add(claims.total())
            .ok_or(Error("coinbase overflow"))?;
        tx.outputs.extend(outputs);
        Ok(())
    }

    pub(crate) fn check_prover(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Statement,
        scale: DecimalScale,
        claims: ProofRewards,
    ) -> Result<()> {
        if claims.total() == 0 {
            return Ok(());
        }
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        let expected = tx.prover_outputs(ticket, proof, scale, claims)?;
        require(
            tx.outputs
                .iter()
                .skip(MIN_BLOCK_OUTPUTS)
                .map(Encode::bytes)
                .eq(expected.iter().map(Encode::bytes)),
            "incorrect prover payment",
        )
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/block/miner.rs");

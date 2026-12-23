//! A single input-free coinbase in the last slave spends the signed
//! allocation. Only the bootstrap coinbase has multiple outputs.
use super::{Effects, Slave, View};
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::output::{Address, Output};
use crate::protocol::{
    BOOTSTRAP_HEIGHTS, INITIAL_SUBSIDY, MINER_SHARE, Strand, coinbase_outputs, subsidy,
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

    fn output_amount(&self) -> Result<u64> {
        require(self.height > 0, "genesis has no coinbase")?;
        if self.height <= BOOTSTRAP_HEIGHTS {
            // No spend can mature during bootstrap, so there are no fees.
            require(self.amount == INITIAL_SUBSIDY, "incorrect bootstrap reward")?;
            Ok(MINER_SHARE)
        } else {
            Ok(self.amount)
        }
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
            height != 0 && count == coinbase_outputs(height),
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
        let count = coinbase_outputs(height);
        let mut coinbase = Coinbase {
            strand,
            height,
            amount: total,
            outputs: Vec::with_capacity(count),
        };
        let amount = coinbase.output_amount()?;
        for _ in 0..count {
            coinbase
                .outputs
                .push(Output::reward(miner, strand, amount, scale, rng)?);
        }
        Ok(Self {
            height,
            coinbase: Some(coinbase),
            transactions: Vec::new(),
        })
    }

    pub fn coinbase(&self) -> Option<&Coinbase> {
        self.coinbase.as_ref()
    }

    pub(crate) fn check_coinbase(&self, strand: Strand, total: u64) -> Result<()> {
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        require(self.transactions.is_empty(), "mixed coinbase slave")?;
        require(
            tx.strand == strand && tx.height == self.height,
            "wrong coinbase context",
        )?;
        require(tx.amount == total, "incorrect coinbase amount")?;
        require(
            tx.outputs.len() == coinbase_outputs(self.height),
            "wrong coinbase output count",
        )?;
        let amount = tx.output_amount()?;
        for output in tx.outputs() {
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

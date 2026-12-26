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
            height != 0 && (1..=MIN_BLOCK_OUTPUTS).contains(&count),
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
        })
    }

    pub fn coinbase(&self) -> Option<&Coinbase> {
        self.coinbase.as_ref()
    }

    pub(crate) fn check_coinbase(&self, strand: Strand, total: u64, count: usize) -> Result<()> {
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        require(self.transactions.is_empty(), "mixed coinbase slave")?;
        require(
            tx.strand == strand && tx.height == self.height,
            "wrong coinbase context",
        )?;
        require(tx.amount == total, "incorrect coinbase amount")?;
        require(tx.outputs.len() == count, "wrong coinbase output count")?;
        for (i, output) in tx.outputs().iter().enumerate() {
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

#[test]
fn rejects_wrong_reward_count_total_or_remainder_order() -> Result<()> {
    let height = crate::protocol::HISTORY_LIMIT + 1;
    let strand = Strand::new(0)?;
    let mut slave = Slave::rewards(
        height,
        strand,
        crate::wallet::Wallet::new().address(),
        6000,
        11,
        DecimalScale::at_height(height),
        &mut rand_core::OsRng,
    )?;
    slave.check_coinbase(strand, 6000, 11)?;
    assert!(slave.check_coinbase(strand, 6000, 10).is_err());
    assert!(slave.check_coinbase(strand, 6001, 11).is_err());
    // The total is still 6000 but the extra atom belongs in an earlier slot.
    slave.coinbase.as_mut().unwrap().outputs.swap(0, 10);
    assert!(slave.check_coinbase(strand, 6000, 11).is_err());
    Ok(())
}

#[cfg(feature = "paid-checkpoints")]
impl Coinbase {
    fn prover_outputs(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Checkpoint,
        scale: DecimalScale,
    ) -> Result<Vec<Output>> {
        require(
            self.outputs.len() == MIN_BLOCK_OUTPUTS && ticket.checkpoint == proof.id(),
            "wrong prover allocation",
        )?;
        let seed = hash(b"prover/reward/v3", &[&ticket.bytes()]);
        let payee = proof.beneficiary();
        (0..proof.prover_slots(ticket.lag)?)
            .map(|i| {
                let amount = reward_share(self.amount, MIN_BLOCK_OUTPUTS, i as u32)
                    .ok_or(Error("invalid prover slot"))?;
                Output::prover_reward(payee, self.strand, amount, scale, &seed, i as u8)
            })
            .collect()
    }
}

#[cfg(feature = "paid-checkpoints")]
impl Slave {
    pub(super) fn pay_prover(
        &mut self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Checkpoint,
        scale: DecimalScale,
    ) -> Result<()> {
        let tx = self.coinbase.as_mut().ok_or(Error("missing coinbase"))?;
        for (slot, output) in tx
            .prover_outputs(ticket, proof, scale)?
            .into_iter()
            .enumerate()
        {
            tx.outputs[slot] = output;
        }
        Ok(())
    }

    pub(crate) fn check_prover(
        &self,
        ticket: &crate::ticket::Ticket,
        proof: &crate::zerosync::Checkpoint,
        scale: DecimalScale,
    ) -> Result<()> {
        let tx = self.coinbase().ok_or(Error("missing coinbase"))?;
        for (slot, output) in tx
            .prover_outputs(ticket, proof, scale)?
            .into_iter()
            .enumerate()
        {
            require(
                tx.outputs[slot].bytes() == output.bytes(),
                "incorrect prover payment",
            )?;
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "paid-checkpoints"))]
#[test]
fn paid_prover_output_cannot_be_redirected_to_the_miner() -> Result<()> {
    let block = super::Block::from_bytes(include_bytes!("../../tests/paid/first.block"))?;
    let master = block.master();
    let proof = master.attachment.as_deref().unwrap();
    let scale = crate::node::Node::new().ledger(block.strand()).next_scale();
    let mut slave = block.miner_slave().clone();
    slave.check_prover(master.paid_ticket(), proof, scale)?;
    slave.coinbase.as_mut().unwrap().outputs.swap(0, 15);
    assert_eq!(
        slave.check_prover(master.paid_ticket(), proof, scale),
        Err(Error("incorrect prover payment"))
    );
    Ok(())
}

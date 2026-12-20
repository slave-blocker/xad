//! An isolated view of accepted parent outputs for experiments. This is
//! not a block store. It starts with the first 16 bootstrap rewards and
//! models payments in the initial period, before migration or reduction.
use super::*;
use crate::protocol::{FIRST_PAYMENT_INDEX, INITIAL_SUBSIDY, MINER_SHARE, RETAIN, REWARD_AGE};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Record {
    pub output: InvoiceOutput,
    pub tag: Tag,
    pub amount: Amount,
}

#[derive(Clone)]
pub struct Book {
    pub(super) parameters: Arc<Parameters>,
    pub(super) strand: Strand,
    pub(super) height: u64,
    outputs: BTreeMap<OutputId, Record>,
    pub(super) destinations: BTreeSet<Compressed>,
    images: BTreeSet<Compressed>,
    next_index: u32,
    fees: u64,
    halt: Option<Certificate>,
}

impl Book {
    pub fn bootstrap(
        parameters: Arc<Parameters>,
        strand: Strand,
        invoices: &[Invoice; RING_SIZE],
        rng: &mut impl CryptoRngCore,
    ) -> Result<Self> {
        let mut outputs = BTreeMap::new();
        let mut destinations = BTreeSet::new();
        for (i, invoice) in invoices.iter().enumerate() {
            let id = OutputId {
                height: 1,
                index: i as u32,
            };
            let (output, _) = invoice.output(strand, MINER_SHARE, true, rng)?;
            require(
                output.value == commitment(MINER_SHARE, Scalar::ZERO),
                "incorrect invoice reward",
            )?;
            let destination = output.destination.compress();
            require(
                destinations.insert(destination),
                "duplicate bootstrap invoice",
            )?;
            let amount = parameters.range.amount(MINER_SHARE, &[Fr::zero(); 2]);
            outputs.insert(
                id,
                Record {
                    output,
                    tag: invoice.rerandomize(Fr::zero()),
                    amount,
                },
            );
        }
        Ok(Self {
            parameters,
            strand,
            height: REWARD_AGE + 1,
            outputs,
            destinations,
            images: BTreeSet::new(),
            next_index: FIRST_PAYMENT_INDEX,
            fees: 0,
            halt: None,
        })
    }

    pub(super) fn record_at(&self, id: OutputId) -> Result<&Record> {
        self.outputs.get(&id).ok_or(Error("unknown invoice source"))
    }

    pub(super) fn index(&self) -> Vec<OutputId> {
        self.outputs
            .keys()
            .filter(|id| id.height < self.height)
            .copied()
            .collect()
    }

    pub(super) fn running(&self) -> Result<()> {
        require(self.halt.is_none(), "invoice experiment halted")
    }

    pub fn advance_to(&mut self, height: u64) -> Result<()> {
        self.running()?;
        require(
            height > self.height && height <= RETAIN,
            "outside invoice period",
        )?;
        self.height = height;
        self.next_index = FIRST_PAYMENT_INDEX;
        Ok(())
    }

    pub fn fees(&self) -> u64 {
        self.fees
    }

    /// The lab holds fees separately. No fresh issuance follows bootstrap.
    pub fn remaining(&self) -> u64 {
        INITIAL_SUBSIDY - self.fees
    }

    /// Reject malformed transactions without changing any accepted state.
    pub fn accept(&mut self, payment: &Envelope) -> Result<Vec<OutputId>> {
        payment.verify(self)?;
        let tx = &payment.body;
        let next = self
            .next_index
            .checked_add(tx.outputs.len() as u32)
            .ok_or(Error("invoice index overflow"))?;
        require(tx.fee <= self.remaining(), "invoice pool underflow")?;
        let mut ids = Vec::new();
        for extra in &tx.outputs {
            let id = OutputId {
                height: self.height,
                index: self.next_index,
            };
            self.outputs.insert(
                id,
                Record {
                    output: extra.delivery.clone(),
                    tag: extra.tag,
                    amount: extra.amount(),
                },
            );
            self.destinations
                .insert(extra.delivery.destination.compress());
            self.next_index += 1;
            ids.push(id);
        }
        debug_assert_eq!(next, self.next_index);
        self.images.insert(tx.image.compress());
        self.fees += tx.fee;
        Ok(ids)
    }

    /// Halt only on public evidence checked against the fixed protocol maps.
    pub fn report(&mut self, certificate: Certificate) -> Result<()> {
        certificate.verify()?;
        self.halt.get_or_insert(certificate);
        Ok(())
    }

    pub fn halt_proof(&self) -> Option<Certificate> {
        self.halt
    }

    pub(super) fn spent(&self, image: &Compressed) -> bool {
        self.images.contains(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    #[test]
    fn recipient_checks_the_tag_and_the_second_amount_even_on_an_openable_note() {
        let (mut book, owner, id) = super::super::tests::bootstrap(4);
        let source = book.outputs.get_mut(&id).unwrap();
        source.amount[1] += G2::generator();
        assert_eq!(
            owner.received(&book, id),
            Err(Error("wrong invoice amount"))
        );
        let source = book.outputs.get_mut(&id).unwrap();
        source.amount[1] -= G2::generator();
        source.tag[3] += G2::generator();
        assert_eq!(owner.received(&book, id), Err(Error("wrong invoice tag")));
        book.outputs.get_mut(&id).unwrap().tag[3] -= G2::generator();
        assert_eq!(owner.received(&book, id), Ok(MINER_SHARE));
        assert!(Receiver::new(&mut OsRng).received(&book, id).is_err());
    }
}

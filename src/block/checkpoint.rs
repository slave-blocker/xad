//! A broadcast proof slave always contains a verified receipt. Only the
//! ledger's authenticated local storage path can read a pruned statement.
use super::{Block, CHECKPOINT_SLAVE, SignedMaster, Slave};
use crate::codec::{Decode, Encode, Reader};
use crate::zerosync::{Checkpoint, ReceiptRef, Statement};
use crate::{Error, Result, require};
use std::sync::Arc;

#[derive(Clone)]
pub(super) enum Evidence {
    Verified(ReceiptRef),
    Local {
        statement: Arc<Statement>,
        packet_len: u32,
    },
}

impl Slave {
    /// Only the dedicated ZeroSync slave carries a verified receipt.
    pub fn checkpoint(&self) -> Option<&Checkpoint> {
        self.receipt().map(AsRef::as_ref)
    }

    pub(crate) fn receipt(&self) -> Option<&ReceiptRef> {
        match self.evidence.as_ref()? {
            Evidence::Verified(proof) => Some(proof),
            Evidence::Local { .. } => None,
        }
    }

    pub(crate) fn statement(&self) -> Option<&Statement> {
        match self.evidence.as_ref()? {
            Evidence::Verified(proof) => Some(proof),
            Evidence::Local { statement, .. } => Some(statement),
        }
    }

    pub(super) fn proof(height: u64, receipt: ReceiptRef) -> Self {
        Self {
            height,
            transactions: Vec::new(),
            coinbase: None,
            evidence: Some(Evidence::Verified(receipt)),
        }
    }

    pub(crate) fn prune_checkpoint(&mut self) {
        if let Some(proof) = self.checkpoint() {
            self.evidence = Some(Evidence::Local {
                statement: Arc::new(proof.statement().clone()),
                packet_len: proof.as_bytes().len() as u32,
            });
        }
    }

    pub(crate) fn missing_bytes(&self) -> usize {
        match &self.evidence {
            Some(Evidence::Local { packet_len, .. }) => *packet_len as usize - Statement::SIZE,
            _ => 0,
        }
    }

    // The reserved field is nonzero and therefore invalid on the network.
    pub(super) fn encode_evidence(&self, out: &mut Vec<u8>) -> bool {
        let Some(evidence) = &self.evidence else {
            return false;
        };
        CHECKPOINT_SLAVE.encode(out);
        match evidence {
            Evidence::Verified(receipt) => {
                0u16.encode(out);
                crate::zerosync::write_attachment(Some(receipt), out);
            }
            Evidence::Local {
                statement,
                packet_len,
            } => {
                1u16.encode(out);
                packet_len.encode(out);
                statement.write_local(out);
            }
        }
        true
    }

    pub(crate) fn read_pruned(master: &SignedMaster, input: &mut Reader<'_>) -> Result<Self> {
        let height = crate::protocol::read_position(input)?;
        require(
            height == master.height()
                && master.checkpoint_slave_index().is_some()
                && u16::decode(input)? == CHECKPOINT_SLAVE
                && u16::decode(input)? == 1,
            "wrong local checkpoint slot",
        )?;
        let packet_len = u32::decode(input)?;
        require(
            (Statement::SIZE + 1..=crate::zerosync::MAX_PACKET_BYTES)
                .contains(&(packet_len as usize)),
            "invalid original receipt length",
        )?;
        let statement = Arc::new(Statement::read_local(input)?);
        require(
            statement.id() == master.checkpoint_id(),
            "wrong local checkpoint ID",
        )?;
        Ok(Self {
            height,
            transactions: Vec::new(),
            coinbase: None,
            evidence: Some(Evidence::Local {
                statement,
                packet_len,
            }),
        })
    }
}

impl Block {
    pub(crate) fn checkpoint_statement(&self) -> Option<&Statement> {
        self.slave(self.signed.checkpoint_slave_index()?)?
            .statement()
    }

    pub(crate) fn proof_slave_mut(&mut self) -> Option<&mut Slave> {
        self.bodies.get_mut(self.signed.checkpoint_slave_index()?)
    }

    /// Only called after authenticating the entire local record against pins.
    pub(crate) fn read_pruned(input: &mut Reader<'_>) -> Result<Self> {
        let signed = SignedMaster::decode(input)?;
        let slot = signed
            .checkpoint_slave_index()
            .ok_or(Error("missing checkpoint slot"))?;
        let mut bodies = Vec::new();
        for i in 0..signed.slave_count() {
            let slave = if i == slot {
                Slave::read_pruned(&signed, input)?
            } else {
                Slave::read(input, Some(&signed.master.slaves[i]))?
            };
            bodies.push(slave);
        }
        Ok(Self { signed, bodies })
    }
}

#[test]
fn paid_summary_authenticates_the_slot_and_rejects_noncanonical_layouts() -> Result<()> {
    let first = crate::zerosync::fixture::first()?;
    let mut signed = first.master().clone();
    let id = signed.raw_id();
    signed.master.slaves[0].hash[0] ^= 1;
    assert_ne!(id, signed.raw_id());
    assert!(signed.check_slave(0, first.slave(0).unwrap()).is_err());
    let master = &first.master().master;
    let mut duplicate = master.clone();
    duplicate.slaves.insert(0, master.slaves[0].clone());
    assert!(duplicate.check_layout().is_err());
    let mut misplaced = master.clone();
    misplaced.slaves.swap(0, 1);
    assert!(misplaced.check_layout().is_err());
    let mut allocated = master.clone();
    allocated.slaves[0].extra_rewards = 1;
    assert!(allocated.check_layout().is_err());
    let mut empty = master.clone();
    empty.ticket.checkpoint = [0; 32];
    assert!(empty.check_layout().is_err());
    Ok(())
}

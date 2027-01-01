//! An operator can hand this contribution to another ZeroSync prover. The
//! final checkpoint contains just the combined seal and the public result.
use super::{IMAGE, MAX_PACKET_BYTES, ProvingReport, ProvingRequest, pinned_elf, prove_cpu};
use crate::codec::{Decode, Encode};
use crate::node::Node;
use crate::output::Address;
use crate::protocol::{MAX_PROVER_REWARD, STRANDS, Strand};
use crate::zerosync::protocol::conservation::{Audit, CLAIM_LEN, PROVE_AUDIT, Replay, start};
use crate::zerosync::protocol::paid::{MIN_CHECKPOINT_MASTERS, new_masters};
use crate::zerosync::{
    label,
    money::{Book, Row},
    verify_seal,
};
use crate::{Error, Hash, Result, require};
use anyhow::ensure;
use risc0_zkvm::ExecutorEnv;
use std::path::Path;
use std::time::Duration;

pub struct ConservationRequest {
    claim: [u8; CLAIM_LEN],
    rows: Vec<u8>,
    amount: u64,
}

impl Node {
    pub fn conservation_request(
        &self,
        address: Address,
        limit: u64,
    ) -> Result<ConservationRequest> {
        self.ensure_running()?;
        let prior = self
            .settled_checkpoint()
            .ok_or(Error("unsettled genesis checkpoint"))?;
        let heights = self.checkpoint_heights(Some(prior))?;
        let starts = start(prior.conservation_heights(), &heights);
        let fresh = new_masters(prior.heights(), &heights).map_err(Error)?;
        let budget = limit.min(MAX_PROVER_REWARD.saturating_sub(fresh));
        let mut end = starts;
        let mut remaining = budget;
        // Rotate the first strand so a bounded CPU job does not always
        // allocate the entire batch to the same busy strand.
        for offset in 0..STRANDS {
            let i = (prior.paying_strand().index() + offset) % STRANDS;
            let take = remaining.min(heights[i] - starts[i]);
            end[i] += take;
            remaining -= take;
        }
        let amount = budget - remaining;
        require(
            amount >= MIN_CHECKPOINT_MASTERS,
            "conservation requires at least 20 unproved masters",
        )?;
        let audit = Audit {
            end,
            amount,
            payee: address
                .bytes()
                .try_into()
                .map_err(|_| Error("invalid conservation address"))?,
            root: self.history.audit_endpoints(&starts, &end)?.root(),
        };
        let mut rows = Vec::new();
        for strand in Strand::all() {
            let i = strand.index();
            if end[i] == starts[i] {
                continue;
            }
            let chain = self.ledger(strand);
            let first = chain.money_link(starts[i])?;
            let opening = chain.book_at(starts[i])?.bytes();
            let book = Book::read(&opening).map_err(|_| Error("invalid audit opening"))?;
            rows.extend_from_slice(&first);
            rows.extend_from_slice(&opening);
            let mut replay = Replay::new(book, first);
            for h in starts[i] + 1..=end[i] {
                let row = chain
                    .master(label(h))
                    .ok_or(Error("missing public master"))?
                    .money_row()
                    .bytes();
                replay
                    .push(i, h, &Row::read(&row))
                    .map_err(|_| Error("public conservation replay failed"))?;
                rows.extend_from_slice(&row);
            }
            require(
                replay.finish() == chain.money_link(end[i])?,
                "guest differs from native accounting",
            )?;
        }
        Ok(ConservationRequest {
            claim: audit.claim(IMAGE.into(), prior.id(), &starts),
            rows,
            amount,
        })
    }

    /// Check the contribution before launching a nonce search or a prover.
    pub fn combined_request(&self, address: Address, bytes: &[u8]) -> Result<ProvingRequest> {
        let mut request = self.zerosync_request(address)?;
        let prior = self
            .settled_checkpoint()
            .ok_or(Error("unsettled genesis checkpoint"))?;
        require(
            (CLAIM_LEN + 1..=MAX_PACKET_BYTES).contains(&bytes.len()),
            "wrong conservation length",
        )?;
        let (claim, seal) = bytes.split_at(CLAIM_LEN);
        let (image, parent, starts, audit) =
            Audit::read_claim(claim).map_err(|_| Error("invalid conservation claim"))?;
        require(
            image == Hash::from(IMAGE) && parent == prior.id(),
            "wrong conservation parent",
        )?;
        Address::from_bytes(&audit.payee)?;
        let view = &request.view.heights;
        let fresh = new_masters(prior.heights(), view).map_err(Error)?;
        let expected = audit
            .check(prior.conservation_heights(), view, fresh)
            .map_err(|_| Error("invalid conservation batch"))?;
        require(
            audit.amount > 0
                && starts == expected
                && self.history.audit_endpoints(&starts, &audit.end)?.root() == audit.root,
            "conservation claim outside local history",
        )?;
        request.contribution = Some(verify_seal(claim, seal)?);
        request.audit = audit;
        Ok(request)
    }
}

impl ConservationRequest {
    pub fn masters(&self) -> u64 {
        self.amount
    }

    pub fn prove(
        self,
        guest: &[u8],
        r0vm: impl AsRef<Path>,
    ) -> anyhow::Result<(Vec<u8>, ProvingReport)> {
        let elf = pinned_elf(guest)?;
        let mut builder = ExecutorEnv::builder();
        builder
            .segment_limit_po2(18)
            .session_limit(Some(8 << 20))
            .write_slice(&PROVE_AUDIT)
            .write_slice(&self.claim)
            .write_slice(&self.rows);
        let (receipt, report) = prove_cpu(&elf, r0vm, builder.build()?, Duration::ZERO)?;
        ensure!(
            receipt.journal.bytes.as_slice() == self.claim,
            "wrong conservation journal"
        );
        let mut wire = self.claim.to_vec();
        wire.extend_from_slice(&crate::zerosync::seal::encode(receipt.inner.succinct()?)?);
        ensure!(
            wire.len() <= MAX_PACKET_BYTES,
            "oversize conservation proof"
        );
        verify_seal(&self.claim, &wire[CLAIM_LEN..])?;
        Ok((wire, report))
    }
}

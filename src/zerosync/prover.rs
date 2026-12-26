//! CPU-only, caller-driven proof production. No peer can start a prover.
use super::protocol::{Record, State, View, meets_target, sha256d};
use super::{ENVELOPE, IMAGE, MAGIC, MAX_PACKET_BYTES, genesis, verify_packet};
use crate::node::Node;
use crate::protocol::Strand;
use anyhow::{Result, bail, ensure};
use bincode::Options;
use risc0_binfmt::ProgramBinary;
use risc0_zkvm::{ExecutorEnv, ExternalProver, Prover, ProverOpts, compute_image_id};
use std::path::Path;
use std::time::{Duration, Instant};

// Each request appends one record within the guest's batch limit.
const _: () = assert!(super::protocol::MAX_BATCH >= 1);

/// A frozen public view and the previous receipt. No wallet, private
/// state, slave body or live node reference is needed while proving.
pub struct ProvingRequest {
    #[cfg(feature = "paid-checkpoints")]
    payee: [u8; super::protocol::paid::ADDRESS],
    view: View,
    timestamp: u64,
    previous: Option<std::sync::Arc<[u8]>>,
}

#[derive(Debug)]
pub struct ProvingReport {
    pub search: Duration,
    pub proving: Duration,
    pub user_cycles: u64,
    pub total_cycles: u64,
}

impl Node {
    pub fn zerosync_request(
        &self,
        #[cfg(feature = "paid-checkpoints")] address: crate::output::Address,
    ) -> crate::Result<ProvingRequest> {
        self.ensure_running()?;
        #[cfg(not(feature = "paid-checkpoints"))]
        let prior = self.zerosync();
        #[cfg(feature = "paid-checkpoints")]
        let prior = self.history.watermark();
        let mut view = View {
            heights: self.history.heights(),
            tips: self.tips(),
            anchors: Strand::all().map(|s| self.ledger(s).period_anchor()),
        };
        if let Some(previous) = prior {
            for (height, &old) in view.heights.iter_mut().zip(previous.heights()) {
                *height = super::protocol::advance(old, *height)
                    .ok_or(crate::Error("invalid ZeroSync height transition"))?;
            }
        }
        #[cfg(feature = "paid-checkpoints")]
        if prior.is_none() {
            // The first recursive statement always roots at native genesis,
            // even if the native network has already produced masters.
            return Ok(ProvingRequest {
                payee: crate::codec::Encode::bytes(&address)
                    .try_into()
                    .map_err(|_| crate::Error("invalid payout address"))?,
                view: genesis().last.view,
                timestamp: 0,
                previous: None,
            });
        }
        crate::require(
            prior.map_or([0; 8], |p| *p.heights()) != view.heights,
            "no new masters to checkpoint",
        )?;
        let mut timestamp = prior.map_or(0, |p| p.state.last.timestamp());
        for strand in Strand::all() {
            let chain = self.ledger(strand);
            if chain.height() != 0 {
                let tip = chain
                    .master(chain.height())
                    .ok_or(crate::Error("missing local tip"))?;
                timestamp = timestamp.max(tip.timestamp());
            }
        }
        Ok(ProvingRequest {
            #[cfg(feature = "paid-checkpoints")]
            payee: crate::codec::Encode::bytes(&address)
                .try_into()
                .map_err(|_| crate::Error("invalid payout address"))?,
            view,
            timestamp,
            previous: prior.map(|p| p.wire.clone()),
        })
    }
}

fn mine(
    base: &State,
    view: View,
    timestamp: u64,
    #[cfg(feature = "paid-checkpoints")] payee: &[u8; super::protocol::paid::ADDRESS],
) -> Result<Record> {
    #[cfg(feature = "paid-checkpoints")]
    let mut header = base.paid_template(&view, timestamp, payee)?;
    #[cfg(not(feature = "paid-checkpoints"))]
    let mut header = base.template(&view, timestamp)?;
    let bits = base.next_bits();
    for nonce in 0..=u32::MAX {
        header[80..].copy_from_slice(&nonce.to_le_bytes());
        if meets_target(&sha256d(&header), bits) {
            return Ok(Record { header, view });
        }
    }
    bail!("bounded CPU checkpoint search exhausted")
}

impl ProvingRequest {
    /// Prove one checkpoint, recursively consuming the previous receipt
    /// when present. The caller supplies its local guest and r0vm binary.
    pub fn prove(self, guest: &[u8], r0vm: impl AsRef<Path>) -> Result<(Vec<u8>, ProvingReport)> {
        let elf = ProgramBinary::new(guest, risc0_zkos_v1compat::V1COMPAT_ELF).encode();
        let image = compute_image_id(&elf)?;
        ensure!(
            image == IMAGE,
            "ZeroSync guest {image} differs from pinned image {IMAGE}"
        );
        let mut builder = ExecutorEnv::builder();
        builder.segment_limit_po2(18).session_limit(Some(8 << 20));
        let mut previous_journal = genesis().journal(IMAGE.into()).to_vec();
        #[cfg(feature = "paid-checkpoints")]
        previous_journal.resize(super::protocol::paid::PAID_LEN, 0);
        let mut state = if let Some(bytes) = self.previous {
            let (state, receipt) = verify_packet(&bytes)?;
            previous_journal = receipt.journal.bytes.clone();
            builder.add_assumption(receipt);
            state
        } else {
            genesis()
        };
        let start = Instant::now();
        let row = mine(
            &state,
            self.view,
            self.timestamp,
            #[cfg(feature = "paid-checkpoints")]
            &self.payee,
        )?;
        let search = start.elapsed();
        builder.write_slice(&previous_journal);
        #[cfg(feature = "paid-checkpoints")]
        {
            builder.write_slice(&self.payee).write_slice(&row.bytes());
            state.paid_append(row, &self.payee)?;
        }
        #[cfg(not(feature = "paid-checkpoints"))]
        {
            builder.write_slice(&[1u32]).write_slice(&row.bytes());
            state.append(row)?;
        }
        let env = builder.build()?;
        let prover = ExternalProver::new("ipc", r0vm);
        let start = Instant::now();
        let info = prover.prove_with_opts(env, &elf, &ProverOpts::succinct())?;
        let report = ProvingReport {
            search,
            proving: start.elapsed(),
            user_cycles: info.stats.user_cycles,
            total_cycles: info.stats.total_cycles,
        };
        #[cfg(feature = "paid-checkpoints")]
        ensure!(
            info.receipt.journal.bytes.as_slice() == state.paid_journal(IMAGE.into(), &self.payee),
            "wrong paid checkpoint journal"
        );
        let mut wire = Vec::from(*MAGIC);
        wire.extend_from_slice(&[0; 8]);
        wire.extend_from_slice(&info.receipt.journal.bytes);
        bincode::options().serialize_into(&mut wire, info.receipt.inner.succinct()?)?;
        ensure!(wire.len() <= MAX_PACKET_BYTES, "oversize ZeroSync proof");
        let length = u32::try_from(wire.len() - ENVELOPE)?;
        wire[8..12].copy_from_slice(&length.to_le_bytes());
        let (verified, _) = verify_packet(&wire)?;
        ensure!(
            verified == state,
            "ZeroSync guest disagreed with native replay"
        );
        Ok((wire, report))
    }
}

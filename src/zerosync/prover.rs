//! CPU-only, caller-driven proof production. No peer can start a prover.
mod audit;
pub use audit::ConservationRequest;

use super::protocol::conservation::{Audit, PROVE_CHECKPOINT, start};
use super::protocol::{Record, State, View, meets_target, sha256d};
use super::{ENVELOPE, IMAGE, MAGIC, MAX_PACKET_BYTES, genesis, verify_packet};
use crate::node::Node;
use crate::protocol::Strand;
use anyhow::{Result, bail, ensure};
use risc0_binfmt::ProgramBinary;
use risc0_zkvm::{ExecutorEnv, ExternalProver, Prover, ProverOpts, compute_image_id};
use std::path::Path;
use std::time::{Duration, Instant};

/// A frozen public view and the previous receipt. No wallet, private
/// state, slave body or live node reference is needed while proving.
pub struct ProvingRequest {
    payee: [u8; super::protocol::paid::ADDRESS],
    view: View,
    timestamp: u64,
    previous: Option<std::sync::Arc<[u8]>>,
    audit: Audit,
    contribution: Option<risc0_zkvm::Receipt>,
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
        address: crate::output::Address,
    ) -> crate::Result<ProvingRequest> {
        self.ensure_running()?;
        let prior = self.history.watermark();
        let Some(previous) = prior else {
            // The first recursive statement always roots at native genesis,
            // even if the native network has already produced masters.
            return Ok(ProvingRequest {
                payee: crate::codec::Encode::bytes(&address)
                    .try_into()
                    .map_err(|_| crate::Error("invalid payout address"))?,
                view: genesis().last.view,
                timestamp: 0,
                previous: None,
                audit: Audit::empty([0; super::protocol::STRANDS]),
                contribution: None,
            });
        };
        let heights = self.checkpoint_heights(prior)?;
        super::protocol::paid::paid_coverage(previous.heights(), &heights).map_err(crate::Error)?;
        let view = View {
            heights,
            tips: self.tips(),
            anchors: Strand::all().map(|s| self.ledger(s).period_anchor()),
        };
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
            payee: crate::codec::Encode::bytes(&address)
                .try_into()
                .map_err(|_| crate::Error("invalid payout address"))?,
            view,
            timestamp,
            previous: prior.map(|p| p.wire.clone()),
            audit: Audit::empty(start(previous.conservation_heights(), &heights)),
            contribution: None,
        })
    }
}

fn mine(
    base: &State,
    view: View,
    timestamp: u64,
    payee: &[u8; super::protocol::paid::ADDRESS],
    audit: &Audit,
) -> Result<Record> {
    let mut header = base.paid_template(&view, timestamp, payee, audit)?;
    let bits = base.next_bits();
    for nonce in 0..=u32::MAX {
        header[80..].copy_from_slice(&nonce.to_le_bytes());
        if meets_target(&sha256d(&header), bits) {
            return Ok(Record { header, view });
        }
    }
    bail!("bounded CPU checkpoint search exhausted")
}

fn pinned_elf(guest: &[u8]) -> Result<Vec<u8>> {
    let elf = ProgramBinary::new(guest, risc0_zkos_v1compat::V1COMPAT_ELF).encode();
    let image = compute_image_id(&elf)?;
    ensure!(
        image == IMAGE,
        "ZeroSync guest {image} differs from pinned image {IMAGE}"
    );
    Ok(elf)
}

fn prove_cpu(
    guest: &[u8],
    r0vm: impl AsRef<Path>,
    env: ExecutorEnv<'_>,
    search: Duration,
) -> Result<(risc0_zkvm::Receipt, ProvingReport)> {
    let prover = ExternalProver::new("ipc", r0vm);
    let start = Instant::now();
    let info = prover.prove_with_opts(env, guest, &ProverOpts::succinct())?;
    let report = ProvingReport {
        search,
        proving: start.elapsed(),
        user_cycles: info.stats.user_cycles,
        total_cycles: info.stats.total_cycles,
    };
    Ok((info.receipt, report))
}

impl ProvingRequest {
    /// Prove one checkpoint, recursively consuming the previous receipt
    /// when present. The caller supplies its local guest and r0vm binary.
    pub fn prove(self, guest: &[u8], r0vm: impl AsRef<Path>) -> Result<(Vec<u8>, ProvingReport)> {
        let elf = pinned_elf(guest)?;
        let mut builder = ExecutorEnv::builder();
        builder.segment_limit_po2(18).session_limit(Some(8 << 20));
        let mut previous_journal = genesis().journal(IMAGE.into()).to_vec();
        previous_journal.resize(super::protocol::paid::PAID_LEN, 0);
        let mut state = if let Some(bytes) = self.previous {
            let (state, receipt) = verify_packet(&bytes)?;
            previous_journal = receipt.journal.bytes.clone();
            builder.add_assumption(receipt);
            state.state
        } else {
            genesis()
        };
        let start = Instant::now();
        let row = mine(&state, self.view, self.timestamp, &self.payee, &self.audit)?;
        let search = start.elapsed();
        if let Some(receipt) = self.contribution {
            builder.add_assumption(receipt);
        }
        builder
            .write_slice(&PROVE_CHECKPOINT)
            .write_slice(&previous_journal);
        builder
            .write_slice(&self.payee)
            .write_slice(&row.bytes())
            .write_slice(&self.audit.bytes());
        state.paid_append(row, &self.payee, &self.audit)?;
        let (receipt, report) = prove_cpu(&elf, r0vm, builder.build()?, search)?;
        ensure!(
            receipt.journal.bytes.as_slice()
                == state.paid_journal(IMAGE.into(), &self.payee, &self.audit),
            "wrong paid checkpoint journal"
        );
        let mut wire = Vec::from(*MAGIC);
        wire.extend_from_slice(&[0; 8]);
        wire.extend_from_slice(&receipt.journal.bytes);
        wire.extend_from_slice(&super::seal::encode(receipt.inner.succinct()?)?);
        ensure!(wire.len() <= MAX_PACKET_BYTES, "oversize ZeroSync proof");
        let length = u32::try_from(wire.len() - ENVELOPE)?;
        wire[8..12].copy_from_slice(&length.to_le_bytes());
        let (verified, _) = verify_packet(&wire)?;
        ensure!(
            verified.state == state,
            "ZeroSync guest disagreed with native replay"
        );
        Ok((wire, report))
    }
}

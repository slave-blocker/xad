//! A receipt ranks histories. Its SHA-256d work does not verify discarded
//! RandomX tickets. Only explicit ZeroSync on a fresh node opts into this.
use super::{Checkpoint, Network, Peer, RandomX};
use crate::ledger::Ledger;
use crate::node::{Fork, History};
use crate::protocol::{STRANDS, Strand};
use crate::{Error, Result};
use std::cmp::Reverse;

impl Network {
    fn settled_sources(&self, local: Peer) -> Result<Option<(Checkpoint, Vec<Peer>)>> {
        let mut best: Option<Checkpoint> = None;
        let mut sources = Vec::new();
        for peer in self.peers(local) {
            let sender = self.node(peer)?;
            if sender.ensure_running().is_err() {
                continue;
            }
            let Some(offer) = sender.settled_checkpoint() else {
                continue;
            };
            let Ok(proof) = Checkpoint::verify(offer.as_bytes()) else {
                continue;
            };
            if proof.checkpoints() == 1 {
                continue;
            }
            match &best {
                Some(old) if old.id() == proof.id() => (),
                Some(old) if !proof.preferred_to(old) => continue,
                _ => {
                    sources.clear();
                    best = Some(proof);
                }
            }
            sources.push(peer);
        }
        // Link observations order suppliers of the same proof only.
        let receiver = self.node(local)?;
        sources.sort_by_key(|&peer| {
            (
                Reverse(self.checkpoint_service(local, peer)),
                Reverse(receiver.reputation(peer).map(|r| r.basis_points)),
                peer,
            )
        });
        Ok(best.map(|proof| (proof, sources)))
    }

    fn stage_bootstrap(
        &self,
        local: Peer,
        peer: Peer,
        proof: &Checkpoint,
        engine: &mut RandomX,
        now: u64,
    ) -> Result<History> {
        let receiver = self.node(local)?;
        let sender = self.node(peer)?;
        let mut ledgers = Strand::all().map(Ledger::new);
        for strand in Strand::all() {
            ledgers[strand.index()] = sender.ledger(strand).stage_retained(
                receiver.ledger(strand).slave_window(),
                receiver.ledger(strand).zerosync_window(),
                |master| self.complete(local, master),
                engine,
                now,
            )?;
        }
        History::from_checkpoint(ledgers, proof)
    }

    pub(super) fn bootstrap(
        &mut self,
        local: Peer,
        engine: &mut RandomX,
        now: u64,
    ) -> Result<Option<Peer>> {
        if self.node(local)?.history.heights() != [0; STRANDS] {
            return Ok(None);
        }
        let Some((proof, sources)) = self.settled_sources(local)? else {
            return Ok(None);
        };
        let mut failure = Error("no available checkpoint source");
        for peer in sources {
            let next = match self.stage_bootstrap(local, peer, &proof, engine, now) {
                Ok(history) => history,
                Err(error) => {
                    failure = error;
                    continue;
                }
            };
            let fork = Fork {
                ancestors: [0; STRANDS],
                heights: next.heights(),
            };
            self.node_mut(local)?.install(fork, next)?;
            self.record_delivery(local, peer, *proof.chainwork());
            let _ = self.fetch_zerosync(local, peer);
            return Ok(Some(peer));
        }
        // Withholding or invalid data cannot silently downgrade the anchor.
        Err(failure)
    }
}

//! A fixed-size construction witness. The registry and the two seed
//! masters are already on this strand. No peer graph or notice is evidence
//! for consensus. The closing proof binds this witness to the current tip.
use super::*;
use crate::codec::{Decode, Reader};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FerryCertificate {
    pub seed_height: u64,
    pub plan: Hash,
    pub covered: u64,
    pub ferries: u64,
    pub partition: u8,
}

impl Encode for FerryCertificate {
    fn encode(&self, out: &mut Vec<u8>) {
        self.seed_height.encode(out);
        self.plan.encode(out);
        self.covered.encode(out);
        self.ferries.encode(out);
        self.partition.encode(out);
    }
}

impl Decode for FerryCertificate {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let result = Self {
            seed_height: u64::decode(r)?,
            plan: r.array()?,
            covered: u64::decode(r)?,
            ferries: u64::decode(r)?,
            partition: u8::decode(r)?,
        };
        require(
            result.seed_height <= crate::protocol::MAX_HEIGHT
                && seed_height(result.seed_height) == Some(result.seed_height)
                && usize::from(result.partition) < FERRY_CHOICES
                && result.covered >= BATCH_SIZE as u64
                && result.ferries >= result.covered.div_ceil(BATCH_SIZE as u64)
                && result.ferries <= result.covered,
            "invalid ferry certificate",
        )?;
        Ok(result)
    }
}

impl FerryRound {
    pub fn certificate(&self, partition: Hash) -> Option<FerryCertificate> {
        let index = self.partitions.iter().position(|p| p.id == partition)?;
        (self.covered != 0).then_some(FerryCertificate {
            seed_height: self.seed,
            plan: self.id,
            covered: self.covered as u64,
            ferries: self.minimum_ferries() as u64,
            partition: index as u8,
        })
    }
}

impl Ledger {
    pub(crate) fn certified_roster(
        &self,
        proof: FerryCertificate,
        seat: OutputId,
    ) -> Result<FerryRoster> {
        let seed = proof.seed_height;
        require(
            seed > previous_period(self.next_height())
                && seed <= self.height()
                && seed_height(seed) == Some(seed)
                && self
                    .seats
                    .get(&seat)
                    .is_some_and(|s| s.height < seed && s.redeemed.is_none()),
            "unavailable ferry snapshot",
        )?;
        // A missed block may carry fully signed rows into the next round.
        // Look up just the claimed snapshot on this branch. Never search
        // backwards trying to find a construction that fits a miner's list.
        let earlier;
        let round = if seed_height(self.height()) == Some(seed) {
            self.ferry_round()?.ok_or(Error("missing ferry round"))?
        } else {
            earlier = FerryRound::from_ledger(self, seed)?;
            &earlier
        };
        let part = round
            .partitions
            .get(usize::from(proof.partition))
            .ok_or(Error("invalid ferry partition"))?;
        require(
            round.certificate(part.id) == Some(proof),
            "incorrect ferry construction",
        )?;
        self.roster_at(round, seat, part.id)?
            .cloned()
            .ok_or(Error("unavailable certified ferry"))
    }
}

#[test]
fn ferry_certificate_rejects_malformed_or_impossible_counts() -> Result<()> {
    let proof = FerryCertificate {
        seed_height: RETAIN + 2,
        plan: [0; 32],
        covered: 65,
        ferries: 2,
        partition: 2,
    };
    let mut wire = proof.bytes();
    assert_eq!(wire.len(), 57);
    assert_eq!(FerryCertificate::from_bytes(&wire)?, proof);
    assert!(FerryCertificate::from_bytes(&wire[..56]).is_err());
    wire.push(0);
    assert!(FerryCertificate::from_bytes(&wire).is_err());
    for bad in [
        FerryCertificate {
            seed_height: 0,
            ..proof
        },
        FerryCertificate {
            seed_height: RETAIN + 3,
            ..proof
        },
        FerryCertificate {
            seed_height: u64::MAX,
            ..proof
        },
        FerryCertificate {
            partition: FERRY_CHOICES as u8,
            ..proof
        },
        FerryCertificate {
            covered: 63,
            ..proof
        },
        FerryCertificate {
            ferries: 1,
            ..proof
        },
        FerryCertificate {
            ferries: 66,
            ..proof
        },
        FerryCertificate {
            covered: u64::MAX,
            ..proof
        },
    ] {
        assert!(FerryCertificate::from_bytes(&bad.bytes()).is_err());
    }
    Ok(())
}

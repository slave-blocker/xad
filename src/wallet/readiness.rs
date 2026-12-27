//! Short-lived, off-chain availability for one confirmed ferry assignment.
//! A wallet can send the same message to several coordinators. It exposes
//! control of this seat and carries no payment or promise to sign later.
use super::Wallet;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{hash, relation::Proof};
use crate::ledger::Ledger;
use crate::output::Role;
use crate::protocol::{OutputId, Strand};
use crate::transaction::{RENEWAL_FEE, Spend, View};
use crate::{Error, Hash, Result, require};
use rand_core::OsRng;

pub const READINESS_TTL_MS: u64 = 120_000;

#[derive(Clone)]
pub struct FerryReadiness {
    notice: Notice,
    proof: Proof,
}

#[derive(Clone)]
struct Notice {
    strand: Strand,
    output: OutputId,
    partition: Hash,
    directory: Hash,
    tip: Hash,
    issued_ms: u64,
}

impl Notice {
    fn message(&self) -> Hash {
        hash(b"renewal/readiness/v1", &[&self.bytes()])
    }
}

impl Encode for Notice {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        self.output.encode(out);
        self.partition.encode(out);
        self.directory.encode(out);
        self.tip.encode(out);
        self.issued_ms.encode(out);
    }
}

impl Encode for FerryReadiness {
    fn encode(&self, out: &mut Vec<u8>) {
        self.notice.encode(out);
        self.proof.encode(out);
    }
}

impl Decode for FerryReadiness {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            notice: Notice {
                strand: Strand::decode(r)?,
                output: OutputId::decode(r)?,
                partition: r.array()?,
                directory: r.array()?,
                tip: r.array()?,
                issued_ms: u64::decode(r)?,
            },
            proof: Proof::decode(r)?,
        })
    }
}

impl Wallet {
    /// Signal availability using only the output's one-time key.
    pub fn ferry_readiness(
        &self,
        chain: &Ledger,
        id: OutputId,
        partition: Hash,
        now_ms: u64,
    ) -> Result<FerryReadiness> {
        let spend = self.renewal_spend(chain, id, RENEWAL_FEE)?;
        FerryReadiness::for_spend(chain, &spend, partition, now_ms)
    }
}

impl FerryReadiness {
    pub(crate) fn for_spend(
        chain: &Ledger,
        spend: &Spend,
        partition: Hash,
        now_ms: u64,
    ) -> Result<Self> {
        require(
            spend.units(chain.next_scale())? > RENEWAL_FEE,
            "renewal does not cover fee",
        )?;
        let directory = chain
            .ferry_directory(spend.id, partition)?
            .ok_or(Error("waiting for a matched ferry"))?;
        let notice = Notice {
            strand: chain.strand(),
            output: spend.id,
            partition,
            directory,
            tip: chain.tip(),
            issued_ms: now_ms,
        };
        let proof = Proof::sign_readiness(&notice.message(), spend.opening.secret, &mut OsRng);
        Ok(Self { notice, proof })
    }

    /// Require the same live roster, parent and owner. Recheck at use
    /// time, including when a message was forwarded by another collector.
    pub fn verify(&self, chain: &Ledger, now_ms: u64) -> Result<()> {
        require(
            self.strand() == chain.strand() && self.tip() == chain.tip(),
            "wrong ferry readiness branch",
        )?;
        require(
            now_ms
                .checked_sub(self.issued_ms())
                .is_some_and(|age| age < READINESS_TTL_MS),
            "future or expired ferry readiness",
        )?;
        require(
            chain.ferry_directory(self.output(), self.partition())? == Some(self.directory()),
            "wrong ferry readiness assignment",
        )?;
        let key = chain
            .record(self.output())
            .ok_or(Error("missing ferry output"))?
            .public(Role::Ordinary)?;
        self.proof.verify_readiness(&self.notice.message(), key)
    }

    pub fn output(&self) -> OutputId {
        self.notice.output
    }

    pub fn partition(&self) -> Hash {
        self.notice.partition
    }

    pub fn directory(&self) -> Hash {
        self.notice.directory
    }

    pub fn strand(&self) -> Strand {
        self.notice.strand
    }

    pub fn tip(&self) -> Hash {
        self.notice.tip
    }

    pub fn issued_ms(&self) -> u64 {
        self.notice.issued_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::curve::{G, random};

    #[test]
    fn ferry_readiness_binds_every_field_and_only_one_output_key() -> Result<()> {
        let strand = Strand::new(0)?;
        let chain = Ledger::new(strand);
        let notice = Notice {
            strand,
            output: OutputId {
                height: 1,
                index: 0,
            },
            partition: [1; 32],
            directory: [2; 32],
            tip: chain.tip(),
            issued_ms: 10,
        };
        let secret = random(&mut OsRng);
        let key = G * secret;
        let message = notice.message();
        let proof = Proof::sign_readiness(&message, secret, &mut OsRng);
        let ready = FerryReadiness { notice, proof };
        let bytes = ready.bytes();
        assert_eq!(bytes.len(), 221);
        assert!(FerryReadiness::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        let copy = FerryReadiness::from_bytes(&bytes)?;
        assert_eq!(copy.bytes(), bytes);
        copy.proof.verify_readiness(&copy.notice.message(), key)?;
        // Even a valid signature cannot introduce an unregistered seat.
        assert_eq!(
            copy.verify(&chain, 10),
            Err(Error("wrong ferry readiness assignment"))
        );
        assert!(
            proof
                .verify_readiness(&message, G * random(&mut OsRng))
                .is_err()
        );
        assert!(proof.verify_reservation(&message, key).is_err());
        let reservation = Proof::reserve(&message, secret, &mut OsRng);
        assert!(reservation.verify_readiness(&message, key).is_err());

        let changes: [fn(&mut Notice); 6] = [
            |n| n.strand = Strand::new(1).unwrap(),
            |n| n.output.index += 1,
            |n| n.partition[0] ^= 1,
            |n| n.directory[0] ^= 1,
            |n| n.tip[0] ^= 1,
            |n| n.issued_ms += 1,
        ];
        for change in changes {
            let mut altered = copy.notice.clone();
            change(&mut altered);
            assert!(proof.verify_readiness(&altered.message(), key).is_err());
        }
        Ok(())
    }
}

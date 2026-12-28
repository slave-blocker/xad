//! Short-lived, off-chain availability for a set of confirmed ferry assignments.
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
    round: Hash,
    choices: u128,
    tip: Hash,
    issued_ms: u64,
}

impl Notice {
    fn message(&self) -> Hash {
        hash(b"renewal/readiness/v2", &[&self.bytes()])
    }
}

impl Encode for Notice {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        self.output.encode(out);
        self.round.encode(out);
        self.choices.encode(out);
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
                round: r.array()?,
                choices: u128::decode(r)?,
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
        self.ferry_readiness_for(chain, id, &[partition], now_ms)
    }

    /// One proof covers exactly this set of assignments. It cannot be
    /// widened by a collector, and never authorizes a payment.
    pub fn ferry_readiness_for(
        &self,
        chain: &Ledger,
        id: OutputId,
        partitions: &[Hash],
        now_ms: u64,
    ) -> Result<FerryReadiness> {
        let spend = self.renewal_spend(chain, id, RENEWAL_FEE)?;
        FerryReadiness::for_choices(chain, &spend, partitions, now_ms)
    }
}

impl FerryReadiness {
    #[cfg(test)]
    pub(crate) fn for_spend(
        chain: &Ledger,
        spend: &Spend,
        partition: Hash,
        now_ms: u64,
    ) -> Result<Self> {
        Self::for_choices(chain, spend, &[partition], now_ms)
    }

    pub(crate) fn for_choices(
        chain: &Ledger,
        spend: &Spend,
        partitions: &[Hash],
        now_ms: u64,
    ) -> Result<Self> {
        require(
            spend.units(chain.next_scale())? > RENEWAL_FEE,
            "renewal does not cover fee",
        )?;
        let round = chain
            .ferry_round()?
            .ok_or(Error("waiting for a matched ferry"))?;
        let mut choices = 0;
        for &partition in partitions {
            let bit = round
                .bit(partition)
                .ok_or(Error("unknown ferry partition"))?;
            require(
                choices & bit == 0 && chain.ferry_directory(spend.id, partition)?.is_some(),
                "invalid or repeated ferry choice",
            )?;
            choices |= bit;
        }
        require(choices != 0, "empty ferry readiness")?;
        let notice = Notice {
            strand: chain.strand(),
            output: spend.id,
            round: round.id(),
            choices,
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
        let round = chain
            .ferry_round()?
            .ok_or(Error("wrong ferry readiness assignment"))?;
        require(
            self.notice.round == round.id() && self.notice.choices != 0,
            "wrong ferry readiness assignment",
        )?;
        let key = chain
            .record(self.output())
            .ok_or(Error("missing ferry output"))?
            .public(Role::Ordinary)?;
        self.proof.verify_readiness(&self.notice.message(), key)?;
        let mut unchecked = self.notice.choices;
        for (partition, _) in round.choices(self.output()) {
            let bit = round.bit(partition).expect("known partition");
            if unchecked & bit != 0 && chain.ferry_directory(self.output(), partition)?.is_some() {
                unchecked &= !bit;
            }
        }
        require(unchecked == 0, "unavailable ferry readiness choice")
    }

    pub fn output(&self) -> OutputId {
        self.notice.output
    }

    pub fn choice_count(&self) -> u32 {
        self.notice.choices.count_ones()
    }

    /// Membership query on an already verified notice. Every partition
    /// assigns this seat at most once on the current tip.
    pub fn includes(&self, round: &crate::ledger::FerryRound, partition: Hash) -> bool {
        self.notice.round == round.id()
            && round
                .bit(partition)
                .is_some_and(|bit| self.notice.choices & bit != 0)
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
            round: [1; 32],
            choices: 3,
            tip: chain.tip(),
            issued_ms: 10,
        };
        let secret = random(&mut OsRng);
        let key = G * secret;
        let message = notice.message();
        let proof = Proof::sign_readiness(&message, secret, &mut OsRng);
        let ready = FerryReadiness { notice, proof };
        let bytes = ready.bytes();
        assert_eq!(bytes.len(), 205);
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
            |n| n.round[0] ^= 1,
            |n| n.choices ^= 1,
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

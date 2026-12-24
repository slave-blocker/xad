//! Rudberg tickets. The work hash chooses one strand before the block is
//! assembled. A signature binds the completed block to the ticket holder.
pub mod monero;

use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{G, Point, Scalar, random},
    relation::Proof,
};
use crate::protocol::{STRANDS, Strand};
pub use crate::randomx::RandomX;
use crate::{Hash, Result, require};
use rand_core::CryptoRngCore;
use zeroize::Zeroizing;

pub type Tips = [Hash; STRANDS];
pub type Difficulties = [u64; STRANDS];

pub(crate) trait VerifyWork {
    fn digest(&mut self, seed: Option<Hash>, bytes: &[u8]) -> Hash;
}

impl VerifyWork for RandomX {
    fn digest(&mut self, seed: Option<Hash>, bytes: &[u8]) -> Hash {
        self.work(seed, bytes)
    }
}

/// Big-endian integer hash times difficulty must fit in 256 bits.
fn meets_target(digest: Hash, difficulty: u64) -> bool {
    if difficulty == 0 {
        return false;
    }
    let mut carry = 0u128;
    for byte in digest.into_iter().rev() {
        carry = (u128::from(byte) * u128::from(difficulty) + carry) >> 8;
    }
    carry == 0
}

fn selected(digest: Hash) -> Strand {
    Strand::new(digest[31] & 7).expect("three-bit strand")
}

#[derive(Clone)]
pub(crate) struct Ticket {
    tips: Tips,
    owner: Point,
    nonce: u64,
}

impl Encode for Ticket {
    fn encode(&self, out: &mut Vec<u8>) {
        for tip in self.tips {
            tip.encode(out);
        }
        self.owner.encode(out);
        self.nonce.encode(out);
    }
}

impl Decode for Ticket {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let mut tips = [[0; 32]; STRANDS];
        for tip in &mut tips {
            *tip = input.array()?;
        }
        Ok(Self {
            tips,
            owner: Point::decode(input)?,
            nonce: u64::decode(input)?,
        })
    }
}

impl Ticket {
    pub fn parent(&self, strand: Strand) -> Hash {
        self.tips[strand.index()]
    }

    pub fn verify(
        &self,
        strand: Strand,
        parent: Hash,
        difficulty: u64,
        merged: Option<&monero::ParentProof>,
        engine: &mut impl VerifyWork,
    ) -> Result<()> {
        require(self.parent(strand) == parent, "wrong ticket parent")?;
        let digest = match merged {
            None => engine.digest(None, &self.bytes()),
            Some(parent) => parent.verify_work(self, engine)?,
        };
        require(selected(digest) == strand, "ticket selects another strand")?;
        require(meets_target(digest, difficulty), "insufficient ticket work")
    }

    pub fn verify_signature(&self, message: &Hash, proof: &Proof) -> Result<()> {
        proof.verify_ticket(message, self.owner)
    }
}

/// Only a caller supplying an explicit nonce can request a work attempt.
/// There is no miner thread, implicit search or automatic start.
pub struct Candidate {
    ticket: Box<Ticket>,
    secret: Zeroizing<Scalar>,
}

impl Candidate {
    pub fn new(tips: Tips, rng: &mut impl CryptoRngCore) -> Self {
        let secret = Zeroizing::new(random(rng));
        let ticket = Ticket {
            tips,
            owner: G * *secret,
            nonce: 0,
        };
        Self {
            ticket: Box::new(ticket),
            secret,
        }
    }

    pub fn attempt(
        mut self,
        nonce: u64,
        difficulty: &Difficulties,
        engine: &mut RandomX,
    ) -> std::result::Result<Solution, Self> {
        self.ticket.nonce = nonce;
        let digest = engine.digest(&self.ticket.bytes());
        let strand = selected(digest);
        if meets_target(digest, difficulty[strand.index()]) {
            Ok(Solution {
                candidate: self,
                strand,
                merged: None,
            })
        } else {
            Err(self)
        }
    }
}

pub struct Solution {
    candidate: Candidate,
    pub(crate) merged: Option<Box<monero::ParentProof>>,
    strand: Strand,
}

impl Solution {
    pub fn strand(&self) -> Strand {
        self.strand
    }
    pub(crate) fn extra_bytes(&self) -> usize {
        self.merged.as_ref().map_or(0, |proof| proof.bytes().len())
    }
    pub(crate) fn ticket(&self) -> &Ticket {
        &self.candidate.ticket
    }
    pub(crate) fn sign(self, message: &Hash, rng: &mut impl CryptoRngCore) -> Proof {
        Proof::sign_ticket(message, *self.candidate.secret, rng)
    }
}

#[cfg(test)]
pub(crate) fn test_solution(tips: Tips) -> Solution {
    test_solution_for(tips, selected([0; 32]))
}

#[cfg(test)]
pub(crate) fn test_solution_for(tips: Tips, strand: Strand) -> Solution {
    let mut candidate = Candidate::new(tips, &mut rand_core::OsRng);
    candidate.ticket.nonce = strand.index() as u64;
    Solution {
        candidate,
        strand,
        merged: None,
    }
}

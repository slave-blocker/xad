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

pub(crate) const MAX_RENEWALS: usize = 512;

pub(crate) fn renewal_bytes(ids: &[Hash]) -> usize {
    if ids.is_empty() {
        0
    } else {
        4 + std::mem::size_of_val(ids)
    }
}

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
    renewals: Vec<Hash>,
}

impl Encode for Ticket {
    fn encode(&self, out: &mut Vec<u8>) {
        for tip in self.tips {
            tip.encode(out);
        }
        self.owner.encode(out);
        self.nonce.encode(out);
        if !self.renewals.is_empty() {
            crate::codec::put_list(&self.renewals, out);
        }
    }
}

impl Ticket {
    // The enclosing master or opening request supplies the presence bit.
    pub(crate) fn read(input: &mut Reader<'_>, bound: bool) -> Result<Self> {
        let mut tips = [[0; 32]; STRANDS];
        for tip in &mut tips {
            *tip = input.array()?;
        }
        Ok(Self {
            tips,
            owner: Point::decode(input)?,
            nonce: u64::decode(input)?,
            renewals: if bound {
                let ids = input.list(MAX_RENEWALS)?;
                require(
                    !ids.is_empty() && ids.windows(2).all(|p| p[0] < p[1]),
                    "invalid ticket renewals",
                )?;
                ids
            } else {
                Vec::new()
            },
        })
    }

    pub(crate) fn renewals(&self) -> &[Hash] {
        &self.renewals
    }

    pub(crate) fn extra_bytes(&self) -> usize {
        renewal_bytes(&self.renewals)
    }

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
            renewals: Vec::new(),
        };
        Self {
            ticket: Box::new(ticket),
            secret,
        }
    }

    /// Call before searching. A ticket may cover batches on several strands.
    pub fn bind_renewals(&mut self, mut ids: Vec<Hash>) -> Result<()> {
        ids.sort_unstable();
        require(
            (1..=MAX_RENEWALS).contains(&ids.len()) && ids.windows(2).all(|p| p[0] != p[1]),
            "invalid ticket renewals",
        )?;
        self.ticket.renewals = ids;
        Ok(())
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
        self.ticket().extra_bytes() + self.merged.as_ref().map_or(0, |proof| proof.bytes().len())
    }
    pub(crate) fn ticket(&self) -> &Ticket {
        &self.candidate.ticket
    }
    pub(crate) fn sign(self, message: &Hash, rng: &mut impl CryptoRngCore) -> Proof {
        Proof::sign_ticket(message, *self.candidate.secret, rng)
    }
}

#[cfg(test)]
pub(crate) fn test_bound_solution(tips: Tips, id: Hash) -> Solution {
    let mut solution = test_solution(tips);
    solution.candidate.bind_renewals(vec![id]).unwrap();
    solution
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

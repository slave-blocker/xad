//! Optional Monero v16 parent work. Only a miner needs an XMR template.
//! Validators need neither an RPC connection nor a Monero chain.
mod blob;

use super::{
    Candidate, Difficulties, RandomX, Solution, Ticket, Tips, VerifyWork, meets_target, selected,
};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::hash;
use crate::{Error, Hash, Result, require};
use crypto_bigint::{CheckedMul, U256};
use rand_core::CryptoRngCore;

const VERSION: u8 = 16;

fn commitment(seed: &Hash, ticket: &Ticket) -> Hash {
    hash(b"merge/monero/v16", &[seed, &ticket.bytes()])
}

#[derive(Clone)]
pub(crate) struct ParentProof {
    seed: Hash,
    prefix: Vec<u8>,
    count: u32,
    siblings: Vec<Hash>,
}

impl Encode for ParentProof {
    fn encode(&self, out: &mut Vec<u8>) {
        self.seed.encode(out);
        (self.prefix.len() as u32).encode(out);
        out.extend(&self.prefix);
        self.count.encode(out);
        for sibling in &self.siblings {
            sibling.encode(out);
        }
    }
}

impl Decode for ParentProof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let seed = input.array()?;
        let size = u32::decode(input)? as usize;
        require(size <= blob::MAX_PREFIX, "oversized Monero proof prefix")?;
        let prefix = input.take(size)?.to_vec();
        let count = u32::decode(input)?;
        require(
            (1..=blob::MAX_COUNT).contains(&count),
            "invalid Monero transaction count",
        )?;
        let siblings = (0..count.ilog2())
            .map(|_| input.array())
            .collect::<Result<_>>()?;
        Ok(Self {
            seed,
            prefix,
            count,
            siblings,
        })
    }
}

impl ParentProof {
    pub(super) fn verify_work(
        &self,
        ticket: &Ticket,
        engine: &mut impl VerifyWork,
    ) -> Result<Hash> {
        let parts = blob::parse(&self.prefix, VERSION)?;
        require(parts.tail.remaining() == 0, "trailing Monero proof data")?;
        require(
            parts.commitment == Some(commitment(&self.seed, ticket)),
            "wrong Monero commitment",
        )?;
        let blob = parts.hashing_blob(self.count, &self.siblings);
        Ok(xad_digest(engine.digest(Some(self.seed), &blob)))
    }
}

// Monero interprets RandomX output as a little-endian integer. Normalize
// once so that both targets compare the same number, including its low bits.
fn xad_digest(mut raw: Hash) -> Hash {
    raw.reverse();
    raw
}

fn monero_target(raw: Hash, difficulty: u128) -> bool {
    difficulty != 0
        && bool::from(
            U256::from_le_slice(&raw)
                .checked_mul(&U256::from_u128(difficulty))
                .is_some(),
        )
}

/// Keep this request local. Send only the chain ID and commitment to add_aux_pow.
pub struct MergeRequest {
    candidate: Candidate,
    seed: Hash,
}

impl MergeRequest {
    pub fn new(tips: Tips, seed: Hash, rng: &mut impl CryptoRngCore) -> Self {
        Self {
            candidate: Candidate::new(tips, rng),
            seed,
        }
    }

    #[cfg(feature = "paid-checkpoints")]
    pub fn bind_checkpoint(&mut self, node: &crate::node::Node) -> Result<()> {
        self.candidate.bind_checkpoint(node)
    }

    pub fn bind_renewals(&mut self, ids: Vec<Hash>) -> Result<()> {
        self.candidate.bind_renewals(ids)
    }

    pub fn chain_id() -> Hash {
        hash(b"merge/monero/id", &[])
    }

    pub fn commitment(&self) -> Hash {
        commitment(&self.seed, &self.candidate.ticket)
    }

    /// Check the daemon's modified template and reproduce its PoW input.
    pub fn prepare(self, template: Vec<u8>, hashing: &[u8], difficulty: u128) -> Result<Job> {
        require(difficulty > 0, "zero Monero difficulty")?;
        let mut parts = blob::parse(&template, VERSION)?;
        require(
            parts.commitment == Some(self.commitment()),
            "wrong Monero commitment",
        )?;
        let (count, siblings) = parts.branch()?;
        let reproduced = parts.hashing_blob(count, &siblings);
        require(reproduced == hashing, "Monero hashing blob mismatch")?;
        let nonce_offset = parts.nonce;
        let proof = ParentProof {
            seed: self.seed,
            prefix: parts.prefix.to_vec(),
            count,
            siblings,
        };
        Ok(Job {
            candidate: Some(self.candidate),
            template,
            proof,
            hashing: reproduced,
            nonce_offset,
            difficulty,
        })
    }
}

pub struct Job {
    candidate: Option<Candidate>,
    template: Vec<u8>,
    proof: ParentProof,
    hashing: Vec<u8>,
    nonce_offset: usize,
    difficulty: u128,
}

pub struct Attempt {
    /// Raw RandomX bytes, in Monero RPC order.
    pub digest: Hash,
    pub xad: Option<Solution>,
    /// Complete solved blob suitable for submit_block.
    pub monero: Option<Vec<u8>>,
}

impl Job {
    /// One explicit parent nonce. A winning XAD ticket can sign only once.
    pub fn attempt(
        &mut self,
        nonce: u32,
        targets: &Difficulties,
        engine: &mut RandomX,
    ) -> Result<Attempt> {
        self.attempt_with(nonce, targets, engine)
    }

    fn attempt_with(
        &mut self,
        nonce: u32,
        targets: &Difficulties,
        engine: &mut impl VerifyWork,
    ) -> Result<Attempt> {
        require(self.candidate.is_some(), "XAD ticket already used")?;
        let range = self.nonce_offset..self.nonce_offset + 4;
        self.hashing[range.clone()].copy_from_slice(&nonce.to_le_bytes());
        let digest = engine.digest(Some(self.proof.seed), &self.hashing);
        let work = xad_digest(digest);
        let strand = selected(work);
        let xad = if meets_target(work, targets[strand.index()]) {
            self.proof.prefix[range.clone()].copy_from_slice(&nonce.to_le_bytes());
            Some(Solution {
                candidate: self
                    .candidate
                    .take()
                    .ok_or(Error("XAD ticket already used"))?,
                merged: Some(Box::new(self.proof.clone())),
                strand,
            })
        } else {
            None
        };
        let monero = monero_target(digest, self.difficulty).then(|| {
            self.template[range].copy_from_slice(&nonce.to_le_bytes());
            self.template.clone()
        });
        Ok(Attempt {
            digest,
            xad,
            monero,
        })
    }
}

#[test]
fn renewal_ticket_binds_native_and_merged_work() -> Result<()> {
    use crate::protocol::STRANDS;
    use rand_core::OsRng;

    let tips = [[7; 32]; STRANDS];
    let ids = vec![[2; 32], [1; 32]];
    let mut native = Candidate::new(tips, &mut OsRng);
    let unbound = native.ticket.bytes();
    assert!(native.bind_renewals(vec![[1; 32]; 2]).is_err());
    native.bind_renewals(ids.clone())?;
    let encoded = native.ticket.bytes();
    assert_eq!(encoded.len(), unbound.len() + 68);
    let mut reader = Reader::new(&encoded);
    let ticket = Ticket::read(&mut reader, true)?;
    assert_eq!(ticket.renewals(), &[[1; 32], [2; 32]]);
    assert_eq!(reader.remaining(), 0);
    let mut repeated = encoded.clone();
    repeated[encoded.len() - 32..].fill(1);
    assert!(Ticket::read(&mut Reader::new(&repeated), true).is_err());
    let mut engine = RandomX::new()?;
    let targets = [1; STRANDS];
    let solution = native
        .attempt(0, &targets, &mut engine)
        .map_err(|_| Error("difficulty one rejected native work"))?;
    ticket.verify(solution.strand(), tips[0], 1, None, &mut engine)?;
    assert_ne!(engine.digest(&unbound), engine.digest(&encoded));

    let mut request = MergeRequest::new(tips, [6; 32], &mut OsRng);
    let before = request.commitment();
    request.bind_renewals(ids)?;
    assert_ne!(before, request.commitment());
    // Isolated v16 envelope with a single miner transaction and no peers.
    let mut template = vec![VERSION, VERSION, 0];
    template.extend([0; 36]);
    template.extend([2, 61, 1, 255, 1, 1, 1, 3]);
    template.extend([0; 33]);
    template.extend([68, 1]);
    template.extend([1; 32]);
    template.extend([3, 33, 0]);
    template.extend(request.commitment());
    template.extend([0, 0]);
    let hashing = blob::parse(&template, VERSION)?.hashing_blob(1, &[]);
    let mut job = request.prepare(template, &hashing, 1)?;
    let win = job.attempt(0, &targets, &mut engine)?.xad.unwrap();
    let proof = win.merged.as_deref();
    win.ticket()
        .verify(win.strand(), tips[0], 1, proof, &mut engine)?;
    let mut altered = win.ticket().clone();
    altered.renewals[0][0] ^= 1;
    assert!(
        altered
            .verify(win.strand(), tips[0], 1, proof, &mut engine)
            .is_err()
    );
    Ok(())
}

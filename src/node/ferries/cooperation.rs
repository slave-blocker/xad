//! Work covers a proposal or a single directed delivery of that proposal.
//! Neither signature can authorize a payment.
use super::*;
use crate::ledger::Ledger;
use crate::transaction::FerryWork;

#[derive(Clone)]
pub struct FerryProposal {
    round: Hash,
    tip: Hash,
    roster: FerryRoster,
    work: SignedWork,
}

#[derive(Clone)]
struct SignedWork {
    nonce: u32,
    signature: Proof,
}

impl SignedWork {
    fn issue(node: &Node, puzzle: FerryWork, seed: Hash) -> Result<Self> {
        let (nonce, digest) = puzzle.solve(&seed)?;
        Ok(Self {
            nonce,
            signature: node.signer.sign_ferry(&digest),
        })
    }

    fn verify(&self, node: &Node, puzzle: FerryWork, seed: Hash) -> Result<()> {
        let digest = puzzle.check(&seed, self.nonce)?;
        self.signature.verify_ferry(&digest, node.template_key())
    }
}

impl Encode for SignedWork {
    fn encode(&self, out: &mut Vec<u8>) {
        self.nonce.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for SignedWork {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            nonce: u32::decode(r)?,
            signature: Proof::decode(r)?,
        })
    }
}

impl FerryProposal {
    pub fn strand(&self) -> Strand {
        self.roster.seats()[0].strand()
    }

    pub fn round(&self) -> Hash {
        self.round
    }

    pub fn tip(&self) -> Hash {
        self.tip
    }

    pub fn roster(&self) -> &FerryRoster {
        &self.roster
    }

    // Assignment identity deliberately excludes changing tips, nonces and
    // signatures. Reissuing the same list cannot earn points or equivocate.
    fn assignment(round: Hash, roster: &FerryRoster) -> Hash {
        hash(b"renewal/proposal/v1", &[&round, &roster.bytes()])
    }

    fn seed(peer: &Node, tip: Hash, assignment: Hash) -> Hash {
        hash(
            b"ferry/proposer/v1",
            &[&peer.template_key().compress(), &tip, &assignment],
        )
    }

    pub(super) fn sign(peer: &Node, round: Hash, roster: &FerryRoster) -> Result<Self> {
        let tip = peer.ledger(roster.seats()[0].strand()).tip();
        let seed = Self::seed(peer, tip, Self::assignment(round, roster));
        Ok(Self {
            round,
            tip,
            roster: roster.clone(),
            work: SignedWork::issue(peer, FerryWork::Proposal, seed)?,
        })
    }

    pub(super) fn authenticate(&self, peer: &Node) -> Result<Hash> {
        peer.ensure_running()?;
        require(
            self.tip == peer.ledger(self.strand()).tip(),
            "stale ferry proposal",
        )?;
        let assignment = Self::assignment(self.round, &self.roster);
        self.work.verify(
            peer,
            FerryWork::Proposal,
            Self::seed(peer, self.tip, assignment),
        )?;
        Ok(assignment)
    }

    pub(crate) fn check_view(&self, chain: &Ledger) -> Result<()> {
        require(
            self.strand() == chain.strand() && self.tip == chain.tip(),
            "stale ferry proposal",
        )?;
        check_roster(chain, self.round, &self.roster)
    }
}

fn check_roster(chain: &Ledger, partition: Hash, roster: &FerryRoster) -> Result<()> {
    let first = roster.seats()[0].output();
    let expected = chain
        .ferry_candidate(first, partition)?
        .ok_or(crate::Error("unavailable ferry assignment"))?;
    require(
        expected.seats() == roster.seats() && expected.directory() == roster.directory(),
        "incorrect ferry assignment",
    )
}

impl Encode for FerryProposal {
    fn encode(&self, out: &mut Vec<u8>) {
        self.round.encode(out);
        self.tip.encode(out);
        self.roster.encode(out);
        self.work.encode(out);
    }
}

impl Decode for FerryProposal {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            round: r.array()?,
            tip: r.array()?,
            roster: FerryRoster::decode(r)?,
            work: SignedWork::decode(r)?,
        })
    }
}

impl Node {
    pub fn propose_ferry(&self, round: Hash, roster: &FerryRoster) -> Result<FerryProposal> {
        self.ensure_running()?;
        check_roster(self.ledger(roster.seats()[0].strand()), round, roster)?;
        FerryProposal::sign(self, round, roster)
    }

    /// Authenticate even a conflicting list so it can be recorded as such.
    /// The wallet must separately check the assignment on its own branch.
    pub fn verify_ferry_proposal(&self, proposal: &FerryProposal) -> Result<()> {
        proposal.authenticate(self).map(|_| ())
    }
}

pub(crate) struct FerryReceipt(SignedWork);

impl FerryReceipt {
    fn seed(source: &Node, receiver: &Node, proposal: &FerryProposal) -> Result<Hash> {
        let from = source.template_key().compress();
        let to = receiver.template_key().compress();
        require(from != to, "self ferry receipt")?;
        Ok(hash(b"ferry/delivery/v1", &[&from, &to, &proposal.bytes()]))
    }

    pub(crate) fn issue(source: &Node, receiver: &Node, proposal: &FerryProposal) -> Result<Self> {
        receiver.ensure_running()?;
        source.verify_ferry_proposal(proposal)?;
        proposal.check_view(receiver.ledger(proposal.strand()))?;
        let seed = Self::seed(source, receiver, proposal)?;
        Ok(Self(SignedWork::issue(receiver, FerryWork::Receipt, seed)?))
    }

    pub(crate) fn verify(
        &self,
        source: &Node,
        receiver: &Node,
        proposal: &FerryProposal,
    ) -> Result<()> {
        receiver.ensure_running()?;
        require(
            receiver.ledger(proposal.strand()).tip() == proposal.tip,
            "stale ferry receipt",
        )?;
        self.0.verify(
            receiver,
            FerryWork::Receipt,
            Self::seed(source, receiver, proposal)?,
        )
    }
}

impl Encode for FerryReceipt {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
    }
}

impl Decode for FerryReceipt {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(SignedWork::decode(r)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn ferry_work_is_miner_bound_and_only_the_assignment_counts() -> Result<()> {
        let peer = Node::new();
        let other = Node::new();
        let roster = super::super::tests::roster(Strand::new(0)?, 0)?;
        let mut proposal = FerryProposal::sign(&peer, [9; 32], &roster)?;
        let assignment = proposal.authenticate(&peer)?;
        let seed = FerryProposal::seed(&peer, proposal.tip(), assignment);
        assert_ne!(
            seed,
            FerryProposal::seed(&other, proposal.tip(), assignment)
        );
        let bad = (0..=u32::MAX)
            .find(|&n| FerryWork::Proposal.check(&seed, n).is_err())
            .unwrap();
        let first = proposal.work.nonce;
        proposal.work.nonce = bad;
        assert_eq!(
            proposal.authenticate(&peer),
            Err(Error("invalid ferry proposal work"))
        );

        let (second, digest) = (first + 1..=u32::MAX)
            .find_map(|n| FerryWork::Proposal.check(&seed, n).ok().map(|d| (n, d)))
            .unwrap();
        proposal.work.nonce = second;
        assert!(proposal.authenticate(&peer).is_err());
        proposal.work.signature = peer.signer.sign_ferry(&digest);
        assert_eq!(proposal.authenticate(&peer)?, assignment);
        assert!(proposal.authenticate(&other).is_err());
        assert!(FerryReceipt::seed(&peer, &peer, &proposal).is_err());
        // A genuine signed solution with no matching ledger is insufficient.
        assert!(FerryReceipt::issue(&peer, &other, &proposal).is_err());
        Ok(())
    }
}

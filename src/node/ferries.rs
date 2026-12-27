//! Wallet observations about one coordinator on the isolated transport.
//! A proposal is independent of payment authorization and mining work.
//! Neither proposals nor scores enter the ledger or relay reputation.
mod service;
use super::Node;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{curve::Compressed, hash, relation::Proof};
use crate::protocol::{OutputId, Strand};
use crate::transaction::{BATCH_SIZE, FerryRoster, FerrySeat};
use crate::{Hash, Result, require};
pub use service::FerryService;
use std::collections::VecDeque;

#[derive(Clone)]
pub struct FerryProposal {
    round: Hash,
    roster: FerryRoster,
    signature: Proof,
}

impl FerryProposal {
    pub fn strand(&self) -> Strand {
        // Both roster constructors require 64 seats on a single strand.
        self.roster.seats()[0].strand()
    }

    pub fn round(&self) -> Hash {
        self.round
    }

    pub fn roster(&self) -> &FerryRoster {
        &self.roster
    }

    fn message(round: Hash, roster: &FerryRoster) -> Hash {
        // The entire ordered roster includes the strand and receipt of
        // every passenger. A peer cannot substitute seats behind the same ID.
        hash(b"renewal/proposal/v1", &[&round, &roster.bytes()])
    }

    fn sign(peer: &Node, round: Hash, roster: &FerryRoster) -> Self {
        Self {
            round,
            roster: roster.clone(),
            signature: peer.signer.sign_ferry(&Self::message(round, roster)),
        }
    }

    fn authenticate(&self, peer: &Node) -> Result<Hash> {
        let message = Self::message(self.round, &self.roster);
        self.signature.verify_ferry(&message, peer.template_key())?;
        Ok(message)
    }
}

impl Encode for FerryProposal {
    fn encode(&self, out: &mut Vec<u8>) {
        self.round.encode(out);
        self.roster.encode(out);
        self.signature.encode(out);
    }
}

impl Decode for FerryProposal {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            round: r.array()?,
            roster: FerryRoster::decode(r)?,
            signature: Proof::decode(r)?,
        })
    }
}

impl Node {
    pub fn propose_ferry(&self, round: Hash, roster: &FerryRoster) -> Result<FerryProposal> {
        self.ensure_running()?;
        let first = roster.seats()[0];
        let chain = self.ledger(first.strand());
        require(
            chain
                .ferry_round()?
                .is_some_and(|r| r.contains_partition(round)),
            "stale ferry round",
        )?;
        require(
            chain.check_assignment(first.output(), roster)? == round,
            "proposal uses the wrong shuffle",
        )?;
        roster.check(chain)?;
        Ok(FerryProposal::sign(self, round, roster))
    }

    /// The caller obtains this node from the authenticated transport link.
    /// A valid signature still needs the wallet's independent roster check.
    pub fn verify_ferry_proposal(&self, proposal: &FerryProposal) -> Result<()> {
        proposal.authenticate(self).map(|_| ())
    }
}

const HISTORY: usize = 128;
type Group = (Strand, Hash, Hash);

#[derive(PartialEq, Eq)]
enum Outcome {
    Closed,
    Abandoned,
}

#[derive(Default)]
struct Observation {
    first_match_timely: Option<bool>,
    missed: bool,
    invalid: bool,
    conflict: bool,
    outcome: Option<Outcome>,
    request: Option<Box<service::Request>>,
    // Until a conflict occurs, distinct signed assignments cover disjoint
    // subsets of the expected roster. At most 64 such digests can be stored.
    assignments: Vec<(Hash, u64)>,
}

impl Observation {
    fn record(&mut self, digest: Hash, proposed: &FerryRoster, expected: &FerryRoster) {
        const _: () = assert!(BATCH_SIZE == u64::BITS as usize);
        if self.conflict || self.assignments.iter().any(|&(id, _)| id == digest) {
            return;
        }
        let mut seats = 0u64;
        for seat in proposed.seats() {
            if let Ok(i) = expected
                .seats()
                .binary_search_by_key(&seat.output(), FerrySeat::output)
            {
                seats |= 1 << i;
            }
        }
        if self
            .assignments
            .iter()
            .any(|&(_, prior)| prior & seats != 0)
        {
            self.conflict = true;
            self.assignments.clear();
        } else {
            self.assignments.push((digest, seats));
        }
    }
}

/// One wallet's recent observations of one peer's session key. History
/// counts groups once even when the wallet owns several seats in a group.
#[derive(Default)]
pub struct FerryReputation {
    signer: Option<Compressed>,
    recent: VecDeque<(Group, Observation)>,
}

impl FerryReputation {
    fn track_peer(&mut self, peer: &Node) {
        let signer = peer.template_key().compress();
        if self.signer != Some(signer) {
            self.signer = Some(signer);
            self.recent.clear();
        }
    }

    fn observation(&mut self, group: Group) -> &mut Observation {
        if let Some(i) = self.recent.iter().position(|(key, _)| *key == group) {
            return &mut self.recent[i].1;
        }
        if self.recent.len() == HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back((group, Observation::default()));
        &mut self.recent.back_mut().expect("just inserted").1
    }

    /// The caller must establish that a selected coordinator had all
    /// 64 signals and missed its deadline on the same live tip.
    /// Returns true only for the first such miss in retained history.
    pub fn missed_opportunity(
        &mut self,
        peer: &Node,
        strand: Strand,
        partition: Hash,
        directory: Hash,
    ) -> bool {
        self.track_peer(peer);
        let row = self.observation((strand, partition, directory));
        if row.missed
            || row.first_match_timely.is_some()
            || row.invalid
            || row.conflict
            || row.outcome.is_some()
        {
            return false;
        }
        row.missed = true;
        true
    }

    /// Supply the wallet's own match, branch-bound round and timing verdict.
    /// Broadcasts for unrelated seats, stale rounds and unsigned claims
    /// provide no evidence against this peer and cannot change its score.
    pub fn observe(
        &mut self,
        peer: &Node,
        proposal: &FerryProposal,
        expected_round: Hash,
        expected: &FerryRoster,
        seat: OutputId,
        timely: bool,
    ) -> Result<()> {
        let digest = proposal.authenticate(peer)?;
        let strand = proposal.strand();
        require(
            expected_round == proposal.round() && expected.seats()[0].strand() == strand,
            "different ferry round or strand",
        )?;
        let proposed = proposal.roster();
        require(
            [expected, proposed].iter().all(|roster| {
                roster
                    .seats()
                    .binary_search_by_key(&seat, FerrySeat::output)
                    .is_ok()
            }),
            "unrelated ferry proposal",
        )?;

        self.track_peer(peer);
        let observation = self.observation((strand, expected_round, expected.directory()));
        observation.record(digest, proposed, expected);
        let matches =
            proposed.directory() == expected.directory() && proposed.seats() == expected.seats();
        if matches {
            observation
                .first_match_timely
                .get_or_insert(timely && !observation.missed);
            observation.request.get_or_insert_with(|| {
                Box::new(service::Request::new(
                    expected,
                    peer.ledger(strand).period_anchor(),
                ))
            });
        } else {
            observation.invalid = true;
        }
        require(!observation.conflict, "conflicting signed ferry proposals")?;
        require(matches, "incorrect ferry assignment")
    }

    fn finish(&mut self, key: Group, outcome: Outcome) {
        if let Some((_, observation)) = self.recent.iter_mut().find(|(k, _)| *k == key)
            && observation.first_match_timely.is_some()
        {
            observation.outcome.get_or_insert(outcome);
        }
    }

    pub fn closed(&mut self, strand: Strand, round: Hash, directory: Hash) {
        self.finish((strand, round, directory), Outcome::Closed);
    }

    /// For an observed failure after all submissions reached the collector.
    /// Missing passengers and unsuccessful mining are neutral.
    pub fn abandoned(&mut self, strand: Strand, round: Hash, directory: Hash) {
        self.finish((strand, round, directory), Outcome::Abandoned);
    }

    fn count(&self, predicate: impl Fn(&Observation) -> bool) -> u64 {
        self.recent.iter().filter(|(_, row)| predicate(row)).count() as u64
    }

    pub fn matched(&self) -> u64 {
        self.count(|o| o.first_match_timely.is_some())
    }

    pub fn timely(&self) -> u64 {
        self.count(|o| o.first_match_timely == Some(true))
    }

    pub fn closed_count(&self) -> u64 {
        self.count(|o| o.outcome == Some(Outcome::Closed))
    }

    pub fn abandoned_count(&self) -> u64 {
        self.count(|o| o.outcome == Some(Outcome::Abandoned))
    }

    pub fn missed_count(&self) -> u64 {
        self.count(|o| o.missed)
    }

    pub fn clean(&self) -> bool {
        self.recent.iter().all(|(_, row)| {
            !row.missed && !row.invalid && !row.conflict && row.outcome != Some(Outcome::Abandoned)
        })
    }

    pub fn invalid(&self) -> u64 {
        self.count(|o| o.invalid)
    }

    pub fn conflicts(&self) -> u64 {
        self.count(|o| o.conflict)
    }

    pub fn value(&self) -> i128 {
        i128::from(self.matched()) + i128::from(self.timely()) + 2 * i128::from(self.closed_count())
            - 2 * i128::from(self.missed_count())
            - 3 * i128::from(self.invalid())
            - 5 * i128::from(self.conflicts())
            - 4 * i128::from(self.abandoned_count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::BLOCKS_PER_MONTH;

    // Synthetic public rosters isolate transport authentication and scoring
    // from the ledger tests that create and verify paid registrations.
    fn roster(strand: Strand, first: u32) -> Result<FerryRoster> {
        let mut bytes = vec![42; 32];
        for i in 0..BATCH_SIZE as u32 {
            strand.encode(&mut bytes);
            OutputId {
                height: 1 + u64::from(i / 4) * BLOCKS_PER_MONTH,
                index: first + i % 4,
            }
            .encode(&mut bytes);
            [1u8; 32].encode(&mut bytes);
            [i as u8; 32].encode(&mut bytes);
        }
        FerryRoster::from_bytes(&bytes)
    }

    #[test]
    fn ferry_proposals_authenticate_the_peer_round_and_complete_roster() -> Result<()> {
        let peer = Node::new();
        let other = Node::new();
        let expected = roster(Strand::new(0)?, 0)?;
        let round = [4; 32];
        // Production signing also checks the collector's ledger.
        assert!(peer.propose_ferry(round, &expected).is_err());
        let signed = FerryProposal::sign(&peer, round, &expected);
        let wire = signed.bytes();
        assert_eq!(wire.len(), 5096);
        assert!(FerryProposal::from_bytes(&wire[1..]).is_err());
        let proposal = FerryProposal::from_bytes(&wire)?;
        peer.verify_ferry_proposal(&proposal)?;
        assert!(other.verify_ferry_proposal(&proposal).is_err());
        assert_eq!(proposal.bytes(), wire);

        let seat = expected.seats()[0].output();
        let mut score = FerryReputation::default();
        for index in [0, 32, wire.len() - 105] {
            let mut changed = wire.clone();
            changed[index] ^= 1;
            let altered = FerryProposal::from_bytes(&changed)?;
            assert!(peer.verify_ferry_proposal(&altered).is_err());
            assert!(
                score
                    .observe(&peer, &altered, round, &expected, seat, true)
                    .is_err()
            );
        }
        assert!(
            score
                .observe(&peer, &signed, [5; 32], &expected, seat, true)
                .is_err()
        );
        let foreign = FerryProposal::sign(&peer, round, &roster(Strand::new(1)?, 0)?);
        assert!(
            score
                .observe(&peer, &foreign, round, &expected, seat, true)
                .is_err()
        );
        let unrelated = FerryProposal::sign(&peer, round, &roster(Strand::new(0)?, 7)?);
        assert!(
            score
                .observe(&peer, &unrelated, round, &expected, seat, true)
                .is_err()
        );
        assert!(score.recent.is_empty());
        Ok(())
    }

    #[test]
    fn ferry_miss_counts_once_and_a_late_match_still_needs_a_proposal() -> Result<()> {
        let peer = Node::new();
        let strand = Strand::new(0)?;
        let round = [4; 32];
        let expected = roster(strand, 0)?;
        let directory = expected.directory();
        let mut score = FerryReputation::default();
        assert!(score.missed_opportunity(&peer, strand, round, directory));
        assert!(!score.missed_opportunity(&peer, strand, round, directory));
        score.closed(strand, round, directory);
        score.abandoned(strand, round, directory);
        assert_eq!((score.closed_count(), score.abandoned_count()), (0, 0));
        assert_eq!((score.matched(), score.timely()), (0, 0));
        assert_eq!((score.missed_count(), score.value()), (1, -2));
        assert!(!score.clean());

        let proposal = FerryProposal::sign(&peer, round, &expected);
        for seat in &expected.seats()[..2] {
            score.observe(&peer, &proposal, round, &expected, seat.output(), true)?;
        }
        assert_eq!((score.matched(), score.timely()), (1, 0));
        assert_eq!(score.service(peer.ledger(strand)).requests, BATCH_SIZE);
        score.closed(strand, round, directory);
        assert_eq!((score.missed_count(), score.value()), (1, 1));
        assert!(!score.clean());
        Ok(())
    }

    #[test]
    fn ferry_misses_are_scoped_to_the_group_signer_and_history_window() -> Result<()> {
        let peer = Node::new();
        let strand = Strand::new(0)?;
        let mut score = FerryReputation::default();
        assert!(score.missed_opportunity(&peer, strand, [0; 32], [1; 32]));
        assert!(score.missed_opportunity(&peer, strand, [0; 32], [2; 32]));
        assert!(score.missed_opportunity(&peer, Strand::new(1)?, [0; 32], [1; 32]));
        assert!(score.missed_opportunity(&peer, strand, [1; 32], [1; 32]));
        assert_eq!(score.missed_count(), 4);

        let replacement = Node::new();
        assert!(score.missed_opportunity(&replacement, strand, [0; 32], [1; 32]));
        assert_eq!((score.missed_count(), score.value()), (1, -2));
        for i in 1..=HISTORY {
            score
                .observation((strand, [i as u8; 32], [1; 32]))
                .first_match_timely = Some(true);
        }
        assert_eq!(score.missed_count(), 0);
        assert!(score.clean());
        Ok(())
    }

    #[test]
    fn ferry_scores_count_service_once_and_disregard_unrelated_timeouts() -> Result<()> {
        let peer = Node::new();
        let strand = Strand::new(0)?;
        let expected = roster(strand, 0)?;
        let directory = expected.directory();
        let round = [4; 32];
        let first = FerryProposal::sign(&peer, round, &expected);
        let second = FerryProposal::sign(&peer, round, &expected);
        let mut score = FerryReputation::default();
        let seat = expected.seats()[0].output();
        score.abandoned(strand, round, directory);
        score.observe(&peer, &first, round, &expected, seat, false)?;
        assert!(!score.missed_opportunity(&peer, strand, round, directory));
        score.observe(
            &peer,
            &second,
            round,
            &expected,
            expected.seats()[1].output(),
            true,
        )?;
        assert_eq!((score.matched(), score.timely(), score.value()), (1, 0, 1));
        score.closed(strand, round, directory);
        score.closed(strand, round, directory);
        score.abandoned(strand, round, directory);
        assert_eq!(
            (score.closed_count(), score.abandoned_count(), score.value()),
            (1, 0, 3)
        );

        let next = [5; 32];
        let retry = FerryProposal::sign(&peer, next, &expected);
        score.observe(&peer, &retry, next, &expected, seat, true)?;
        score.abandoned(strand, next, directory);
        score.abandoned(strand, next, directory);
        assert!(!score.missed_opportunity(&peer, strand, next, directory));
        assert!(!score.clean());
        score.closed(strand, next, directory);
        assert_eq!((score.matched(), score.timely(), score.value()), (2, 1, 1));
        assert_eq!((score.closed_count(), score.abandoned_count()), (1, 1));

        let replacement = Node::new();
        assert!(
            score
                .observe(&replacement, &retry, next, &expected, seat, true)
                .is_err()
        );
        assert_eq!(score.value(), 1);
        let fresh = FerryProposal::sign(&replacement, next, &expected);
        score.observe(&replacement, &fresh, next, &expected, seat, true)?;
        assert_eq!(
            (score.matched(), score.closed_count(), score.value()),
            (1, 0, 2)
        );
        Ok(())
    }

    #[test]
    fn overlapping_signed_ferry_assignments_conflict_even_with_the_same_directory_claim()
    -> Result<()> {
        let peer = Node::new();
        let strand = Strand::new(0)?;
        let expected = roster(strand, 0)?;
        let changed = roster(strand, 1)?;
        assert_eq!(expected.directory(), changed.directory());
        let round = [4; 32];
        let correct = FerryProposal::sign(&peer, round, &expected);
        let wrong = FerryProposal::sign(&peer, round, &changed);
        let mut score = FerryReputation::default();
        let seat = expected.seats()[1].output();
        for _ in 0..2 {
            assert!(
                score
                    .observe(&peer, &wrong, round, &expected, seat, true)
                    .is_err()
            );
        }
        assert_eq!(
            (score.invalid(), score.conflicts(), score.value()),
            (1, 0, -3)
        );
        assert!(!score.missed_opportunity(&peer, strand, round, expected.directory()));
        assert!(!score.clean());
        for _ in 0..2 {
            assert!(
                score
                    .observe(&peer, &correct, round, &expected, seat, true)
                    .is_err()
            );
        }
        assert_eq!(
            (score.invalid(), score.conflicts(), score.value()),
            (1, 1, -6)
        );
        assert!(!score.missed_opportunity(&peer, strand, round, expected.directory()));
        let next = [5; 32];
        let fresh = FerryProposal::sign(&peer, next, &expected);
        score.observe(&peer, &fresh, next, &expected, seat, true)?;
        assert_eq!(score.conflicts(), 1);
        Ok(())
    }

    #[test]
    fn ferry_scores_keep_only_recent_groups() -> Result<()> {
        let strand = Strand::new(0)?;
        let mut score = FerryReputation::default();
        for i in 0..=HISTORY {
            score
                .observation((strand, [i as u8; 32], [1; 32]))
                .first_match_timely = Some(true);
        }
        score.closed(strand, [0; 32], [1; 32]);
        assert_eq!(score.closed_count(), 0);
        assert_eq!(score.matched(), HISTORY as u64);
        Ok(())
    }
}

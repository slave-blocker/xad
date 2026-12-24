//! Dandelion++ routing and peer observations. Time is monotonic milliseconds
//! supplied by the local event loop. No route, timer or score enters a block.
use crate::codec::{Decode, Encode, Reader};
use crate::protocol::{STRANDS, Strand};
use crate::transaction::Transaction;
use crate::{Error, Hash, Result, require};
use rand::{Rng, seq::SliceRandom};
use rand_core::CryptoRngCore;
use rand_distr::{Distribution, Exp1};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub type Peer = u64;
pub const MAX_PEERS: usize = 64;
pub const MAX_INVENTORY: usize = 32_768;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Incoming,
    Outgoing,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Stem,
    Fluff,
}

#[derive(Clone)]
pub struct Packet {
    pub phase: Phase,
    pub transaction: Arc<Transaction>,
}

impl Encode for Packet {
    fn encode(&self, out: &mut Vec<u8>) {
        match self.phase {
            Phase::Stem => 0u8,
            Phase::Fluff => 1u8,
        }
        .encode(out);
        self.transaction.encode(out);
    }
}

impl Decode for Packet {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let phase = match u8::decode(input)? {
            0 => Phase::Stem,
            1 => Phase::Fluff,
            _ => return Err(Error("invalid relay phase")),
        };
        Ok(Self {
            phase,
            transaction: Arc::new(Transaction::decode(input)?),
        })
    }
}

pub struct Dispatch {
    pub to: Peer,
    pub packet: Packet,
}

#[derive(Clone)]
pub struct Inventory {
    pub strand: Strand,
    ids: BTreeSet<Hash>,
}

impl Inventory {
    pub(crate) fn new(strand: Strand, ids: impl Iterator<Item = Hash>) -> Self {
        Self {
            strand,
            ids: ids.collect(),
        }
    }

    pub fn ids(&self) -> &BTreeSet<Hash> {
        &self.ids
    }
}

impl Encode for Inventory {
    fn encode(&self, out: &mut Vec<u8>) {
        self.strand.encode(out);
        (self.ids.len() as u32).encode(out);
        for id in &self.ids {
            id.encode(out);
        }
    }
}

impl Decode for Inventory {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let strand = Strand::decode(input)?;
        let size = u32::decode(input)? as usize;
        require(size <= MAX_INVENTORY, "inventory too large")?;
        let mut ids = BTreeSet::new();
        for _ in 0..size {
            let item = input.array()?;
            require(
                ids.last().is_none_or(|last| last < &item),
                "unordered inventory",
            )?;
            ids.insert(item);
        }
        Ok(Self { strand, ids })
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reputation {
    pub observations: u64,
    pub basis_points: u16,
}

impl Reputation {
    fn observe(&mut self, local: &Inventory, remote: &Inventory) {
        let shared = local.ids.intersection(&remote.ids).count();
        let unique = local.ids.len() + remote.ids.len() - shared;
        if unique == 0 {
            return;
        }
        let score = (10_000 * shared / unique) as u16;
        self.basis_points = if self.observations == 0 {
            score
        } else {
            ((3 * u32::from(self.basis_points) + u32::from(score)) / 4) as u16
        };
        self.observations = self.observations.saturating_add(1);
    }
}

#[test]
fn peer_observations_keep_counting_past_65535() {
    let inventory = Inventory::new(Strand::all()[0], std::iter::once([1; 32]));
    let mut score = Reputation {
        observations: u64::from(u16::MAX),
        basis_points: 6000,
    };
    score.observe(&inventory, &inventory);
    assert_eq!(score.observations, 65_536);
    assert_eq!(score.basis_points, 7000);
    score.observations = u64::MAX;
    score.observe(&inventory, &inventory);
    assert_eq!(score.observations, u64::MAX);
}

struct Link {
    direction: Direction,
    score: Reputation,
    strands: [Reputation; STRANDS],
    // At most one deferred fluff announcement per transaction and link.
    queue: BTreeSet<(Strand, Hash)>,
    flush_at: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Router {
    links: BTreeMap<Peer, Link>,
    until: u64,
    diffuser: bool,
    outgoing: Vec<Peer>,
    routes: BTreeMap<Option<Peer>, Peer>,
}

pub(crate) enum Forward {
    Stem { to: Peer, embargo: u64 },
    Fluff,
}

fn after(now: u64, mean: f64, rng: &mut impl CryptoRngCore) -> u64 {
    let factor: f64 = Exp1.sample(rng);
    now.saturating_add((mean * factor).ceil() as u64)
}

impl Router {
    pub fn connect(&mut self, peer: Peer, direction: Direction) -> Result<()> {
        require(
            self.links.len() < MAX_PEERS && !self.links.contains_key(&peer),
            "invalid peer link",
        )?;
        self.links.insert(
            peer,
            Link {
                direction,
                score: Reputation::default(),
                strands: [Reputation::default(); STRANDS],
                queue: BTreeSet::new(),
                flush_at: None,
            },
        );
        if direction == Direction::Outgoing && self.outgoing.len() < 2 {
            self.until = 0;
        }
        Ok(())
    }

    pub fn disconnect(&mut self, peer: Peer) {
        self.links.remove(&peer);
        self.routes.remove(&Some(peer));
        if self.outgoing.contains(&peer) {
            self.until = 0;
        }
    }

    pub fn check(&self, peer: Peer) -> Result<()> {
        require(self.links.contains_key(&peer), "unknown peer")
    }

    pub fn reputation(&self, peer: Peer) -> Option<Reputation> {
        self.links.get(&peer).map(|link| link.score)
    }

    pub fn strand_reputation(&self, peer: Peer, strand: Strand) -> Reputation {
        self.links
            .get(&peer)
            .map(|link| link.strands[strand.index()])
            .unwrap_or_default()
    }

    pub fn observe(&mut self, peer: Peer, local: &Inventory, remote: &Inventory) -> Result<()> {
        require(local.strand == remote.strand, "different inventory strands")?;
        let link = self.links.get_mut(&peer).ok_or(Error("unknown peer"))?;
        link.score.observe(local, remote);
        link.strands[local.strand.index()].observe(local, remote);
        Ok(())
    }

    fn rotate(&mut self, now: u64, rng: &mut impl CryptoRngCore) {
        self.until = now.saturating_add(rng.gen_range(600_000..630_000));
        self.diffuser = rng.gen_bool(0.20);
        self.routes.clear();
        self.outgoing = self
            .links
            .iter()
            .filter_map(|(&p, link)| (link.direction == Direction::Outgoing).then_some(p))
            .collect();
        self.outgoing.shuffle(rng);
        self.outgoing.truncate(2);
    }

    pub fn forward(
        &mut self,
        from: Option<Peer>,
        now: u64,
        rng: &mut impl CryptoRngCore,
    ) -> Forward {
        if now >= self.until {
            self.rotate(now, rng);
        }
        if from.is_some() && self.diffuser {
            return Forward::Fluff;
        }
        if !self.routes.contains_key(&from) {
            let mut candidates: Vec<_> = self
                .outgoing
                .iter()
                .copied()
                .filter(|&p| Some(p) != from)
                .collect();
            candidates.shuffle(rng);
            let Some(to) = candidates
                .into_iter()
                .min_by_key(|peer| self.routes.values().filter(|&p| p == peer).count())
            else {
                return Forward::Fluff;
            };
            self.routes.insert(from, to);
        }
        Forward::Stem {
            to: self.routes[&from],
            embargo: after(now, 39_000.0, rng),
        }
    }

    pub fn diffuse(
        &mut self,
        strand: Strand,
        id: Hash,
        except: Option<Peer>,
        now: u64,
        rng: &mut impl CryptoRngCore,
    ) {
        for (&peer, link) in &mut self.links {
            if Some(peer) == except {
                continue;
            }
            link.queue.insert((strand, id));
            if link.flush_at.is_none() {
                let average = if link.direction == Direction::Outgoing {
                    2500.0
                } else {
                    5000.0
                };
                link.flush_at = Some(after(now, average, rng));
            }
        }
    }

    pub fn flush(&mut self, now: u64) -> Vec<(Peer, Strand, Hash)> {
        let mut result = Vec::new();
        for (&peer, link) in &mut self.links {
            if link.flush_at.is_some_and(|time| time <= now) {
                for (strand, id) in std::mem::take(&mut link.queue) {
                    result.push((peer, strand, id));
                }
                link.flush_at = None;
            }
        }
        result
    }

    pub fn retain(&mut self, strand: Strand, is_public: impl Fn(&Hash) -> bool) {
        for link in self.links.values_mut() {
            link.queue.retain(|(s, id)| *s != strand || is_public(id));
        }
    }
}

//! Route public withdrawals to earlier funding. Reverse an earlier choice
//! whenever another path is needed. A path is never evidence of ownership.
use crate::{Error, Result};
use std::collections::{BTreeMap, VecDeque};

/// A vertex can offer cash, routes to earlier sources, or both. The
/// graph must have no parallel arcs, self loops or opposing forward arcs.
pub(super) trait Network {
    type Key: Copy + Ord;
    fn cash(&self, at: Self::Key) -> u64;
    fn routes(&self, at: Self::Key, visit: impl FnMut(Self::Key, u64));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Balance<K> {
    drawn: u64,
    // Most endpoints use a single route. A sorted vector avoids
    // allocating a tree node for each end of each transfer.
    routes: Vec<Route<K>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route<K> {
    other: K,
    amount: u64,
    incoming: bool,
}

impl<K> Default for Balance<K> {
    fn default() -> Self {
        Self {
            drawn: 0,
            routes: Vec::new(),
        }
    }
}

impl<K: Copy + Ord> Balance<K> {
    fn sent(&self, other: K) -> u64 {
        let Ok(at) = self.routes.binary_search_by_key(&other, |r| r.other) else {
            return 0;
        };
        debug_assert!(!self.routes[at].incoming);
        self.routes[at].amount
    }

    fn set(&mut self, other: K, amount: u64, incoming: bool) {
        match self.routes.binary_search_by_key(&other, |r| r.other) {
            Ok(at) if amount == 0 => {
                self.routes.remove(at);
            }
            Ok(at) => {
                debug_assert_eq!(self.routes[at].incoming, incoming);
                self.routes[at].amount = amount;
            }
            Err(at) => {
                debug_assert!(amount > 0);
                if self.routes.capacity() == 0 {
                    self.routes.reserve_exact(1);
                }
                self.routes.insert(
                    at,
                    Route {
                        other,
                        amount,
                        incoming,
                    },
                );
            }
        }
    }
}

/// Keep only routes actually needed by the integer check. A transfer
/// with zero mandatory debit needs no edges until a later demand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Flow<K>(BTreeMap<K, Balance<K>>);

impl<K> Default for Flow<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

#[derive(Clone, Copy)]
struct Step<K> {
    parent: K,
    reverse: bool,
    room: u64,
}

struct Path<K> {
    end: K,
    draw: u64,
    steps: BTreeMap<K, Step<K>>,
}

impl<K: Copy + Ord> Flow<K> {
    pub fn merge(&mut self, changes: Self) {
        self.0.extend(changes.0);
    }

    /// The caller discards entire disjoint components at expiry.
    pub fn retain(&mut self, keep: impl Fn(K) -> bool) {
        self.0.retain(|&key, _| keep(key));
    }

    fn get<'a>(&'a self, base: &'a Self, key: K) -> Option<&'a Balance<K>> {
        self.0.get(&key).or_else(|| base.0.get(&key))
    }

    fn edit(&mut self, base: &Self, key: K) -> &mut Balance<K> {
        self.0
            .entry(key)
            .or_insert_with(|| base.0.get(&key).cloned().unwrap_or_default())
    }

    fn path(
        &self,
        base: &Self,
        network: &impl Network<Key = K>,
        start: K,
        amount: u64,
    ) -> Result<Path<K>> {
        let mut queue = VecDeque::from([start]);
        let mut seen = BTreeMap::from([(
            start,
            Step {
                parent: start,
                reverse: false,
                room: amount,
            },
        )]);
        loop {
            let key = queue
                .pop_front()
                .ok_or(Error("payment trail cannot fund public withdrawals"))?;
            let balance = self.get(base, key);
            let free = network.cash(key) - balance.map_or(0, |b| b.drawn);
            let room = seen[&key].room;
            if free > 0 {
                return Ok(Path {
                    end: key,
                    draw: free.min(room),
                    steps: seen,
                });
            }
            let mut visit = |next, remaining: u64, reverse| {
                if remaining > 0
                    && let std::collections::btree_map::Entry::Vacant(slot) = seen.entry(next)
                {
                    slot.insert(Step {
                        parent: key,
                        reverse,
                        room: room.min(remaining),
                    });
                    queue.push_back(next);
                }
            };
            network.routes(key, |next, limit| {
                let spent = balance.map_or(0, |b| b.sent(next));
                visit(next, limit - spent, false);
            });
            if let Some(balance) = balance {
                for route in balance.routes.iter().filter(|r| r.incoming) {
                    visit(route.other, route.amount, true);
                }
            }
        }
    }

    /// Changes are staged separately for the entire candidate master.
    /// Drop the staging map on any failure, including a later pool error.
    pub fn require(
        &mut self,
        base: &Self,
        network: &impl Network<Key = K>,
        start: K,
        mut amount: u64,
    ) -> Result<()> {
        while amount > 0 {
            let Path {
                end: mut at,
                draw,
                steps,
            } = self.path(base, network, start, amount)?;
            self.edit(base, at).drawn += draw;
            while at != start {
                let step = steps[&at];
                let (from, to) = if step.reverse {
                    (at, step.parent)
                } else {
                    (step.parent, at)
                };
                let before = self.get(base, from).map_or(0, |b| b.sent(to));
                let after = if step.reverse {
                    before - draw
                } else {
                    before + draw
                };
                self.edit(base, from).set(to, after, false);
                self.edit(base, to).set(from, after, true);
                at = step.parent;
            }
            amount -= draw;
        }
        Ok(())
    }
}

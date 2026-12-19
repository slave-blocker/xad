//! Each required input or amount rank must have a different source.
//! A matching is only a possible explanation. Never report its assignments.
use crate::protocol::OutputId;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

/// Several amount ranks can use different prefixes of one sorted list.
/// Store the alternatives once, even for a payment with 16 inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    ids: Rc<[OutputId]>,
    count: usize,
}

/// Each occupied output stores the alternatives of the requirement
/// provisionally assigned to it. Nothing survives the local scan.
#[derive(Default)]
pub(super) struct Funding {
    assigned: BTreeMap<OutputId, Choices>,
}

impl Funding {
    pub(super) fn include(&mut self, choices: Vec<OutputId>) -> bool {
        let count = choices.len();
        self.include_prefix(choices.into(), count)
    }

    /// Adding one input to an existing matching only needs one augmenting
    /// path. Search iteratively so a long chain of overlaps cannot recurse.
    pub(super) fn include_prefix(&mut self, ids: Rc<[OutputId]>, count: usize) -> bool {
        let Some(slot) = self.free_slot(&ids[..count]) else {
            return false;
        };
        // free_slot made one of the new input's candidates available.
        self.assigned.insert(slot, Choices { ids, count });
        true
    }

    fn free_slot(&mut self, choices: &[OutputId]) -> Option<OutputId> {
        if let Some(&free) = choices.iter().find(|id| !self.assigned.contains_key(id)) {
            return Some(free);
        }
        let mut queue: VecDeque<_> = choices.iter().copied().collect();
        let mut previous = BTreeMap::new();
        for &id in choices {
            previous.insert(id, None);
        }
        while let Some(slot) = queue.pop_front() {
            if let Some(alternatives) = self.assigned.get(&slot) {
                for &other in &alternatives.ids[..alternatives.count] {
                    if let Entry::Vacant(entry) = previous.entry(other) {
                        entry.insert(Some(slot));
                        queue.push_back(other);
                    }
                }
                continue;
            }
            // Move each earlier assignment forward into a free slot.
            let mut free = slot;
            while let Some(parent) = previous[&free] {
                let earlier = self.assigned.remove(&parent).expect("occupied path");
                self.assigned.insert(free, earlier);
                free = parent;
            }
            return Some(free);
        }
        None
    }
}

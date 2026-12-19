//! An injective choice of one output per requirement. An existing choice
//! can move along an augmenting path. The path is never a spend attribution.
use crate::protocol::OutputId;
use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

/// Return just the replacements. The caller changes nothing on failure.
pub(crate) fn augment<Row: Clone>(
    first: Row,
    owner: impl Fn(OutputId) -> Option<Row>,
    candidates: impl Fn(&Row, &mut dyn FnMut(OutputId)),
) -> Option<Vec<(OutputId, Row)>> {
    let mut previous = BTreeMap::new();
    let mut pending = VecDeque::from([(None, first)]);
    while let Some((parent, row)) = pending.pop_front() {
        let mut free = None;
        candidates(&row, &mut |id| {
            if free.is_some() {
                return;
            }
            if let Entry::Vacant(slot) = previous.entry(id) {
                if let Some(other) = owner(id) {
                    slot.insert((parent, row.clone()));
                    pending.push_back((Some(id), other));
                } else {
                    free = Some(id);
                }
            }
        });
        if let Some(slot) = free {
            let mut changes = vec![(slot, row)];
            let mut current = parent;
            while let Some(id) = current {
                let (prior, earlier) = previous.remove(&id).expect("visited matching step");
                changes.push((id, earlier));
                current = prior;
            }
            return Some(changes);
        }
    }
    None
}

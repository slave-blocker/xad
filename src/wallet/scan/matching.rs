//! Each required input or amount rank must have a different source.
//! A matching is only a possible explanation. Never report its assignments.
use crate::protocol::OutputId;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Several amount ranks can use different prefixes of one sorted list.
/// Store the alternatives once, including for a complete renewal batch.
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
        let path = crate::matching::augment(
            Choices { ids, count },
            |id| self.assigned.get(&id).cloned(),
            |row, visit| row.ids[..row.count].iter().copied().for_each(visit),
        );
        let Some(changes) = path else {
            return false;
        };
        self.assigned.extend(changes);
        true
    }
}

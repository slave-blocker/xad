//! Evidence available to a local observer. Only validated, public pool
//! entries can establish relay. A mining ticket alone cannot prove inclusion.
use super::Node;
use crate::Hash;
use crate::protocol::Strand;

impl Node {
    /// Return (transaction ID, closure commitment) for public batches.
    /// Record the strand's next height with each observation. The closing
    /// proof binds the parent, so only that height can confirm this ID.
    pub fn public_ferries(&self, strand: Strand) -> impl Iterator<Item = (Hash, Hash)> + '_ {
        self.pools[strand.index()]
            .entries
            .iter()
            .filter(|(_, pending)| pending.embargo.is_none())
            .filter_map(|(&id, pending)| Some((id, pending.tx.renewal_commitment()?)))
    }
}

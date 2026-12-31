// Test-only adapter loaded in an isolated source export. Reuse the
// checked closing totals. No authorization or validation rule is replaced.
#[cfg(test)]
impl Ledger {
    pub(crate) fn capacity_fixture(
        strand: Strand,
        height: u64,
        remaining: u64,
        expired: u64,
        witnesses: BTreeMap<OutputId, (RingRecord, u64)>,
    ) -> Result<Self> {
        let view = Self::test_parent_at_cut(strand, height, 0, witnesses)?;
        let mut boundary = view.pending.expect("test boundary");
        let pools = PoolLedger::test_snapshot(height, remaining, expired, 0, 0)?;
        std::sync::Arc::make_mut(&mut boundary).pools = pools;
        let parent = boundary.seal();
        let restored = Boundary::from_bytes(&boundary.bytes())?;
        Self::start_replay(strand, Some(restored.into()), parent, RETAIN as usize)
    }
}

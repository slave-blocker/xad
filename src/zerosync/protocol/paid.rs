//! One paid checkpoint per recursion. The beneficiary is inside the
//! proof of work as well as the public journal.
use super::*;

pub const ADDRESS: usize = 152;
pub const PAID_LEN: usize = JOURNAL_LEN + ADDRESS;

/// Minimum combined advance from a settled receipt to its paid successor.
pub const MIN_CHECKPOINT_MASTERS: u64 = 20;

// Use logical heights, including across native label rollover. Check each
// strand before summing so growth elsewhere cannot mask a decrease.
pub fn new_masters(
    previous: &[u64; STRANDS],
    current: &[u64; STRANDS],
) -> Result<u64, &'static str> {
    current
        .iter()
        .zip(previous)
        .try_fold(0u64, |sum, (&new, &old)| {
            let delta = new.checked_sub(old).ok_or("checkpoint height decreased")?;
            sum.checked_add(delta).ok_or("checkpoint coverage overflow")
        })
}

pub fn paid_coverage(
    previous: &[u64; STRANDS],
    current: &[u64; STRANDS],
) -> Result<u64, &'static str> {
    let covered = new_masters(previous, current)?;
    if covered < MIN_CHECKPOINT_MASTERS {
        return Err("paid checkpoint requires at least 20 new masters across all strands");
    }
    Ok(covered)
}

impl State {
    pub fn paid_template(&self, view: &View, time: u64, payee: &[u8; ADDRESS]) -> Result<Header> {
        let mut header = if self.count == 0 {
            ensure!(
                view == &self.last.view && time == 0,
                "expected genesis checkpoint"
            );
            let mut first = [0; 84];
            first[4..36].copy_from_slice(&self.network);
            first[76..80].copy_from_slice(&INITIAL_BITS.to_le_bytes());
            first
        } else {
            paid_coverage(&self.last.view.heights, &view.heights).map_err(anyhow::Error::msg)?;
            self.template(view, time)?
        };
        let mut data = [0; 32 + ADDRESS];
        data[..32].copy_from_slice(&view.fingerprint(&self.network));
        data[32..].copy_from_slice(payee);
        header[..4].copy_from_slice(b"XAD3");
        header[36..68].copy_from_slice(&sha256d(&data));
        Ok(header)
    }

    pub fn paid_append(&mut self, record: Record, payee: &[u8; ADDRESS]) -> Result<()> {
        let expected = self.paid_template(&record.view, record.timestamp(), payee)?;
        ensure!(
            record.header[..80] == expected[..80],
            "wrong paid checkpoint"
        );
        ensure!(
            meets_target(&sha256d(&record.header), record.bits()),
            "insufficient work"
        );
        let count = self
            .count
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("count overflow"))?;
        self.work = add_work(self.work, record.bits())?;
        if self.count.is_multiple_of(EPOCH) || self.count == 1 {
            // Genesis has no native timestamp. Start the first timed window
            // at the first non-genesis checkpoint.
            self.epoch_start = record.timestamp();
        }
        self.count = count;
        self.last = record;
        Ok(())
    }

    pub fn paid_journal(&self, image: Hash, payee: &[u8; ADDRESS]) -> [u8; PAID_LEN] {
        let mut out = [0; PAID_LEN];
        out[..JOURNAL_LEN].copy_from_slice(&self.journal(image));
        out[JOURNAL_LEN..].copy_from_slice(payee);
        out
    }
}

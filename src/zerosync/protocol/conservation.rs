//! An independent prover can complete the public replay before the SHA-256d
//! search. The paid guest consumes its receipt and the previous checkpoint.
use super::money::{self, Book, Row};
use super::paid::{ADDRESS, MIN_CHECKPOINT_MASTERS, new_masters};
use super::{Hash, PERIOD, STRANDS, label};
use anyhow::{Result, ensure};

pub type Heights = [u64; STRANDS];
pub const CURSORS: usize = 8 * STRANDS;
pub const AUDIT_LEN: usize = CURSORS + 8 + ADDRESS + 32;
pub const CLAIM_LEN: usize = 72 + CURSORS + AUDIT_LEN;
pub const PROVE_AUDIT: [u8; 4] = *b"pool";
pub const PROVE_CHECKPOINT: [u8; 4] = *b"sync";

fn positions(bytes: &[u8]) -> Heights {
    std::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

fn write_positions(heights: &Heights, bytes: &mut [u8]) {
    for (&height, slot) in heights.iter().zip(bytes.chunks_exact_mut(8)) {
        slot.copy_from_slice(&height.to_le_bytes());
    }
}

/// Rows discarded before the proposed view are never payable. The cursor
/// can remain behind a seal until the first new batch on that strand.
pub fn start(previous: &Heights, view: &Heights) -> Heights {
    std::array::from_fn(|i| {
        let floor = (view[i] / PERIOD).saturating_sub(1) * PERIOD;
        previous[i].max(floor)
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Audit {
    pub end: Heights,
    pub amount: u64,
    pub payee: [u8; ADDRESS],
    pub root: Hash,
}

impl Audit {
    pub fn empty(end: Heights) -> Self {
        Self {
            end,
            amount: 0,
            payee: [0; ADDRESS],
            root: [0; 32],
        }
    }

    pub fn bytes(&self) -> [u8; AUDIT_LEN] {
        let mut bytes = [0; AUDIT_LEN];
        write_positions(&self.end, &mut bytes);
        bytes[CURSORS..CURSORS + 8].copy_from_slice(&self.amount.to_le_bytes());
        bytes[CURSORS + 8..AUDIT_LEN - 32].copy_from_slice(&self.payee);
        bytes[AUDIT_LEN - 32..].copy_from_slice(&self.root);
        bytes
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == AUDIT_LEN, "wrong audit length");
        Ok(Self {
            end: positions(bytes),
            amount: u64::from_le_bytes(bytes[CURSORS..CURSORS + 8].try_into()?),
            payee: bytes[CURSORS + 8..AUDIT_LEN - 32].try_into()?,
            root: bytes[AUDIT_LEN - 32..].try_into()?,
        })
    }

    /// Enforce both clocks independently, including while catching up.
    pub fn check(&self, before: &Heights, view: &Heights, checkpoint: u64) -> Result<Heights> {
        let starts = start(before, view);
        ensure!(
            self.end.iter().zip(view).all(|(end, tip)| end <= tip),
            "audit ahead of checkpoint"
        );
        let amount = new_masters(&starts, &self.end).map_err(anyhow::Error::msg)?;
        ensure!(
            amount == self.amount
                && checkpoint <= money::MAX_BONUS
                && amount <= money::MAX_BONUS - checkpoint,
            "invalid audit reward"
        );
        if amount == 0 {
            ensure!(self == &Self::empty(starts), "noncanonical empty audit");
        } else {
            ensure!(
                checkpoint != 0 && amount >= MIN_CHECKPOINT_MASTERS,
                "audit below minimum"
            );
        }
        Ok(starts)
    }

    /// Separate journal domain and length prevent an audit from being used
    /// as a prior checkpoint or vice versa, even with the same guest image.
    pub fn claim(&self, image: Hash, parent: Hash, starts: &Heights) -> [u8; CLAIM_LEN] {
        let mut bytes = [0; CLAIM_LEN];
        bytes[..8].copy_from_slice(b"XADmon04");
        bytes[8..40].copy_from_slice(&image);
        bytes[40..72].copy_from_slice(&parent);
        write_positions(starts, &mut bytes[72..]);
        bytes[72 + CURSORS..].copy_from_slice(&self.bytes());
        bytes
    }

    pub fn read_claim(bytes: &[u8]) -> Result<(Hash, Hash, Heights, Self)> {
        ensure!(
            bytes.len() == CLAIM_LEN && &bytes[..8] == b"XADmon04",
            "invalid audit claim"
        );
        Ok((
            bytes[8..40].try_into()?,
            bytes[40..72].try_into()?,
            positions(&bytes[72..]),
            Self::read(&bytes[72 + CURSORS..])?,
        ))
    }
}

/// Unchanged strands use zero pairs. The checkpoint header also binds
/// the parent, both sets of positions and both public reward addresses.
#[derive(Default)]
pub struct Endpoints([[Hash; 2]; STRANDS]);

impl Endpoints {
    pub fn record(&mut self, strand: usize, first: Hash, last: Hash) {
        self.0[strand] = [first, last];
    }

    pub fn root(&self) -> Hash {
        money::digest(self.0.as_flattened().as_flattened())
    }
}

/// Stream one strand without allocating a list of master bodies.
pub struct Replay {
    book: Book,
    link: Hash,
    balance: Hash,
}

impl Replay {
    pub fn new(book: Book, link: Hash) -> Self {
        let balance = money::digest(&book.bytes());
        Self {
            book,
            link,
            balance,
        }
    }

    pub fn push(&mut self, strand: usize, logical: u64, row: &Row) -> Result<()> {
        self.book.advance(logical, row)?;
        let after = money::digest(&self.book.bytes());
        self.link = money::link(self.link, self.balance, after, strand, label(logical), row);
        self.balance = after;
        Ok(())
    }

    pub fn finish(self) -> Hash {
        self.link
    }
}

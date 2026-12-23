//! Standalone wallet state model. Input, roster and context IDs come
//! from an already authenticated payment request. No disk or key access.
use std::collections::BTreeMap;

type Id = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Input {
    strand: u8,
    image: [u8; 52],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Consent {
    roster: Id,
    payment: Id,
    // Use the roster context for early release or the verified solution
    // context for a reply. This conservative policy pins even the ticket.
    context: Id,
}

#[derive(Default, Clone, PartialEq, Eq, Debug)]
struct Wallet(BTreeMap<Input, Consent>);

const TAG: &[u8; 4] = b"XHC1";
const ENTRY: usize = 1 + 52 + 3 * 32;

impl Wallet {
    // Pure state transition. A caller must persist the proposed next
    // state atomically under exclusive access before emitting a response.
    fn reserve(&self, input: Input, consent: Consent) -> Option<Self> {
        if input.strand >= 8 || self.0.get(&input).is_some_and(|old| *old != consent) {
            return None;
        }
        let mut next = self.clone();
        next.0.insert(input, consent);
        Some(next)
    }

    fn snapshot(&self) -> Vec<u8> {
        let mut out = TAG.to_vec();
        out.extend_from_slice(&(self.0.len() as u64).to_le_bytes());
        for (input, consent) in &self.0 {
            out.push(input.strand);
            out.extend_from_slice(&input.image);
            for field in [consent.roster, consent.payment, consent.context] {
                out.extend_from_slice(&field);
            }
        }
        out
    }

    fn restore(bytes: &[u8]) -> Option<Self> {
        let data = bytes.strip_prefix(TAG)?;
        let count = u64::from_le_bytes(data.get(..8)?.try_into().ok()?);
        let rows = &data[8..];
        if rows.len() % ENTRY != 0 || count != (rows.len() / ENTRY) as u64 {
            return None;
        }
        let mut wallet = Self::default();
        for row in rows.chunks_exact(ENTRY) {
            let key = Input {
                strand: row[0],
                image: row[1..53].try_into().ok()?,
            };
            if key.strand >= 8 || wallet.0.last_key_value().is_some_and(|(k, _)| *k >= key) {
                return None;
            }
            let consent = Consent {
                roster: row[53..85].try_into().ok()?,
                payment: row[85..117].try_into().ok()?,
                context: row[117..].try_into().ok()?,
            };
            wallet.0.insert(key, consent);
        }
        Some(wallet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: Input = Input {
        strand: 2,
        image: [1; 52],
    };
    const FIRST: Consent = Consent {
        roster: [2; 32],
        payment: [3; 32],
        context: [4; 32],
    };

    #[test]
    fn withheld_or_orphaned_release_stays_pinned_after_restart() {
        let durable = Wallet::default().reserve(KEY, FIRST).unwrap().snapshot();
        let recovered = Wallet::restore(&durable).unwrap();
        assert_eq!(recovered.reserve(KEY, FIRST).unwrap().snapshot(), durable);
        // No "undo" event when the local best chain changes.
        for other in [
            Consent {
                roster: [9; 32],
                ..FIRST
            },
            Consent {
                payment: [9; 32],
                ..FIRST
            },
            Consent {
                context: [9; 32],
                ..FIRST
            },
        ] {
            assert!(recovered.reserve(KEY, other).is_none());
        }
        assert!(
            recovered
                .reserve(Input { strand: 3, ..KEY }, FIRST)
                .is_some()
        );
        assert!(
            recovered
                .reserve(Input { strand: 8, ..KEY }, FIRST)
                .is_none()
        );
        assert_eq!(durable.len(), 12 + ENTRY);
    }

    #[test]
    fn partial_snapshots_and_duplicate_entries_are_rejected() {
        let mut journal = Wallet::default();
        for s in 0..8 {
            journal = journal.reserve(Input { strand: s, ..KEY }, FIRST).unwrap();
        }
        let mut data = journal.snapshot();
        assert_eq!(Wallet::restore(&data), Some(journal));
        for n in 0..data.len() {
            assert!(Wallet::restore(&data[..n]).is_none());
        }
        data[12 + ENTRY] = 0;
        assert!(Wallet::restore(&data).is_none());
        data[12 + ENTRY] = 8;
        assert!(Wallet::restore(&data).is_none());
    }

    #[test]
    fn competing_requests_must_serialize_before_reply() {
        let requests = [
            FIRST,
            Consent {
                roster: [7; 32],
                ..FIRST
            },
            Consent {
                context: [8; 32],
                ..FIRST
            },
        ];
        for i in 0..3 {
            for j in 0..3 {
                let one = Wallet::default().reserve(KEY, requests[i]).unwrap();
                let restored = Wallet::restore(&one.snapshot()).unwrap();
                assert_eq!(restored.reserve(KEY, requests[j]).is_some(), i == j);
            }
        }
    }

    #[test]
    fn rolling_back_wallet_storage_is_outside_the_guarantee() {
        let old = Wallet::default().snapshot();
        let later = Wallet::restore(&old).unwrap().reserve(KEY, FIRST).unwrap();
        let other = Consent {
            roster: [8; 32],
            ..FIRST
        };
        assert!(later.reserve(KEY, other).is_none());
        assert!(Wallet::restore(&old).unwrap().reserve(KEY, other).is_some());
    }
}

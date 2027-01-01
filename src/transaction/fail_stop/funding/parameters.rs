//! Public v15 parameters. Both nodes use exactly these compressed points.
//! Enforce the budget on the complete tables, even before crediting the
//! 66,528 bytes of v14 parameters that this build omits.
pub(super) const SINGLE: &[u8; 26_352] = include_bytes!("compact/v15-single.bin");
pub(super) const SPLIT: &[u8; 74_016] = include_bytes!("compact/v15-split.bin");
pub(super) const SELECTOR: &[u8; 63_408] = include_bytes!("link/compact/v15-selector.bin");
const _: () = assert!(SINGLE.len() + SPLIT.len() + SELECTOR.len() <= 1_000_000);

#[cfg(all(test, xad_local_tests))]
include!("../../../../tests/unit/transaction/fail_stop/funding/parameters.rs");

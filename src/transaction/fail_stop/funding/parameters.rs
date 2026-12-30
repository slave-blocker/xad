//! Public v15 parameters. Both nodes use exactly these compressed points.
//! Enforce the budget on the complete tables, even before crediting the
//! 66,528 bytes of v14 parameters that this build omits.
pub(super) const SINGLE: &[u8; 26_352] = include_bytes!("compact/v15-single.bin");
pub(super) const SPLIT: &[u8; 74_016] = include_bytes!("compact/v15-split.bin");
pub(super) const SELECTOR: &[u8; 63_408] = include_bytes!("link/compact/v15-selector.bin");
const _: () = assert!(SINGLE.len() + SPLIT.len() + SELECTOR.len() <= 1_000_000);

#[test]
fn v15_public_parameter_fingerprints() {
    use sha2_09::{Digest, Sha256};
    for (table, expected) in [
        (
            SINGLE.as_slice(),
            "4e78b5d8786f93918d77353afab3714e30db63df791efd02c61fb71006a23e72",
        ),
        (
            SPLIT.as_slice(),
            "56ecea85123fbfa6f8c0207aba7ddad6905bc513cef56254a43eef438c54e4f6",
        ),
        (
            SELECTOR.as_slice(),
            "9795615baf9a8d96fb75974cde5751a6c91d4ff2280dd0a4079bec60cbfa8467",
        ),
    ] {
        assert_eq!(format!("{:x}", Sha256::digest(table)), expected);
    }
}

pub(crate) mod amounts;
pub(crate) mod clsag;
pub(crate) mod curve;
pub(crate) mod range;
pub(crate) mod relation;

use sha3::{
    Shake256,
    digest::{ExtendableOutput, Update, XofReader},
};

pub type Hash = [u8; 32];

/// Length prefixes separate fields even when a caller uses variable-length data.
pub(crate) fn stream(domain: &[u8], fields: &[&[u8]]) -> impl XofReader {
    let mut state = Shake256::default();
    state.update(b"XAD/dev/1");
    for part in std::iter::once(domain).chain(fields.iter().copied()) {
        state.update(&(part.len() as u64).to_le_bytes());
        state.update(part);
    }
    state.finalize_xof()
}

pub fn hash(domain: &[u8], fields: &[&[u8]]) -> Hash {
    let mut bytes = [0; 32];
    stream(domain, fields).read(&mut bytes);
    bytes
}

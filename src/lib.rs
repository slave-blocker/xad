//! XAD isolated development node and wallet.
#![deny(unsafe_code)]

#[cfg(not(target_pointer_width = "64"))]
compile_error!("XAD requires a 64-bit target");

pub mod amount;
pub mod block;
pub mod codec;
mod crypto;
mod difficulty;
pub mod ledger;
mod matching;
pub mod network;
pub mod node;
pub mod output;
pub mod pool;
pub mod protocol;
#[allow(unsafe_code)]
mod randomx;
pub mod relay;
mod safety;
pub use safety::SafetyProof;
mod select;
pub mod ticket;
pub mod transaction;
pub mod wallet;
#[cfg(feature = "zerosync")]
pub mod zerosync;
pub use ledger::Pins;

pub use crypto::Hash;
pub use crypto::clsag::RING_SIZE;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Error(pub &'static str);

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) fn require(condition: bool, message: &'static str) -> Result<()> {
    condition.then_some(()).ok_or(Error(message))
}

//! Funding checks for ordinary payments, renewals and swaps.
//! The node verifies compact credits and can also check a detached proof.
use super::*;
use crate::output::invoice::InvoiceOutput;
use algebra::{Bases, check, fixed, masks, nonzero, read_array, scalar, write};
use bls12_381::{G1Projective as G1, G2Projective as G2, Scalar as Fr};
use factors::Domain;
use range::PackedRange;
use selector::Selection;
use setup::RangeSetup;

mod algebra;
mod factors;
pub mod funding;
mod linear;
mod range;
mod selector;
mod setup;

pub use setup::Parameters;

#[cfg(all(test, xad_local_tests))]
include!("../../../tests/unit/transaction/fail_stop/mod.rs");

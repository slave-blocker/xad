//! One-Send master accounting. The wallet signs once. A miner packages
//! the public bounds and any attached proofs. Validators can update both
//! commitments without holding a key to the pools.
//!
//! The live node still uses v15. Compile this internal module separately
//! while its accounting rules are being evaluated.
#![cfg_attr(not(all(test, xad_local_tests)), allow(dead_code))]

use super::{Effects, Transaction, View};
use crate::amount::{CAPACITY, DecimalScale, RETAINED_LIMIT, mining_reserve};
use crate::block::Slave;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{G, H, Point, Scalar, challenge, scalar},
    hash,
    range::RangeProof,
    relation::Proof,
};
use crate::protocol::{
    MAX_HEIGHT, MIN_BLOCK_OUTPUTS, RETAIN, REWARD_AGE, SpendAges, Strand, distance, linear_height,
    next_height, previous_period, subsidy, valid_checkpoint_amount,
};
use crate::ticket::{Solution, Ticket};
use crate::{Error, Hash, Result, require};
use rand_core::CryptoRngCore;
use zeroize::Zeroizing;

mod accounting;
mod limits;
mod master_proof;
mod proposal;
mod splits;

use accounting::{Book, Calendar, Entry, Number};
use limits::{Bounds, LimitProof};
use master_proof::PublicState;
use proposal::{Prepared, Rewards};

#[cfg(all(test, xad_local_tests))]
include!("../../../tests/unit/transaction/master.rs");

//! Research-only master accounting. Linked as a test module of the pinned XAD crate.
use super::{Effects, Transaction, View};
use crate::amount::{CAPACITY, DecimalScale, RETAINED_LIMIT, mining_reserve};
use crate::block::Slave;
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{G, H, Point, Scalar, challenge, commitment, random, scalar},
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
use zeroize::{ZeroizeOnDrop, Zeroizing};

mod accounting;
mod delivery;
mod limits;
mod master_proof;
mod proposal;
mod splits;
mod tests;

use accounting::{Book, Calendar, Entry, Number, Secret};
use delivery::{Capsule, ProverKey};
use limits::{Bounds, LimitProof};
use master_proof::{Certificate, PublicState};
use proposal::{Award, Prepared, Rewards};

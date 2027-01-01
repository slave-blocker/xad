//! A ticket carries two counts, and the paying master carries two amounts.
//! At one atom per master they match exactly on the first settlement.
use super::{CONSERVATION_INDEX, MAX_PROVER_REWARD, PROVER_INDEX, valid_checkpoint_amount};
use crate::amount::DecimalScale;
use crate::codec::{Decode, Encode, Reader};
use crate::{Result, require};

const _: () = assert!(MAX_PROVER_REWARD <= u32::MAX as u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProofRewards {
    pub(crate) checkpoint: u64,
    pub(crate) conservation: u64,
}

impl ProofRewards {
    pub(crate) fn new(checkpoint: u64, conservation: u64) -> Result<Self> {
        let claims = Self {
            checkpoint,
            conservation,
        };
        require(claims.valid(), "invalid proof rewards")?;
        Ok(claims)
    }

    pub(crate) fn valid(self) -> bool {
        valid_checkpoint_amount(self.checkpoint)
            && valid_checkpoint_amount(self.conservation)
            && (self.conservation == 0 || self.checkpoint != 0)
            && self.total() <= MAX_PROVER_REWARD
    }

    pub fn checkpoint(self) -> u64 {
        self.checkpoint
    }

    pub fn conservation(self) -> u64 {
        self.conservation
    }

    pub fn total(self) -> u64 {
        self.checkpoint + self.conservation
    }

    pub(crate) fn outputs(self) -> usize {
        usize::from(self.checkpoint != 0) + usize::from(self.conservation != 0)
    }

    pub(crate) fn at(self, slot: u32) -> Option<u64> {
        match slot {
            PROVER_INDEX if self.checkpoint != 0 => Some(self.checkpoint),
            CONSERVATION_INDEX if self.conservation != 0 => Some(self.conservation),
            _ => None,
        }
    }

    /// The two outputs can have different owners. Each rounds down separately.
    pub(crate) fn value_at(self, height: u64, scale: DecimalScale) -> Result<u64> {
        let then = DecimalScale::at_height(height);
        Ok(then.value_at(self.checkpoint, scale)? + then.value_at(self.conservation, scale)?)
    }
}

impl Encode for ProofRewards {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.checkpoint as u32).encode(out);
        (self.conservation as u32).encode(out);
    }
}

impl Decode for ProofRewards {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Self::new(u32::decode(input)?.into(), u32::decode(input)?.into())
    }
}

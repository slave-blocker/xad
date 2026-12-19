//! The subset of Monero serialization used by a single-auxiliary v16
//! template. The compact witness ends immediately after the null RingCT tag.
use crate::codec::{Decode, Reader};
use crate::{Error, Hash, Result, require};
use sha3::{Digest, Keccak256};

pub(super) const MAX_PREFIX: usize = 4096;
pub(super) const MAX_COUNT: u32 = 1 << 20;

fn varint(input: &mut Reader<'_>) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = u8::decode(input)?;
        require(shift != 63 || byte <= 1, "Monero varint overflow")?;
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            require(shift == 0 || byte != 0, "noncanonical Monero varint")?;
            return Ok(value);
        }
    }
    Err(Error("unterminated Monero varint"))
}

fn auxiliary(extra: &[u8]) -> Result<Option<Hash>> {
    let mut input = Reader::new(extra);
    let mut public_key = false;
    let mut root = None;
    while input.remaining() > 0 {
        match u8::decode(&mut input)? {
            0 => {
                let padding = input.take(input.remaining())?;
                require(
                    padding.len() < 255 && padding.iter().all(|b| *b == 0),
                    "invalid padding",
                )?;
            }
            1 if !public_key => {
                public_key = true;
                input.take(32)?;
            }
            2 => {
                let size = varint(&mut input)?;
                require(size <= 255, "oversized Monero extra nonce")?;
                input.take(size as usize)?;
            }
            3 if root.is_none() => {
                require(
                    varint(&mut input)? == 33 && varint(&mut input)? == 0,
                    "expected XAD as sole auxiliary chain",
                )?;
                root = Some(input.array()?);
            }
            4 => {
                let count = varint(&mut input)?;
                require(
                    count <= (input.remaining() / 32) as u64,
                    "invalid extra key count",
                )?;
                input.take(count as usize * 32)?;
            }
            _ => return Err(Error("unexpected Monero extra field")),
        }
    }
    require(public_key, "missing Monero transaction key")?;
    Ok(root)
}

pub(super) struct Parts<'a> {
    pub nonce: usize,
    pub prefix: &'a [u8],
    pub tail: Reader<'a>,
    pub commitment: Option<Hash>,
}

pub(super) fn parse(bytes: &[u8], version: u8) -> Result<Parts<'_>> {
    let mut input = Reader::new(bytes);
    require(
        u8::decode(&mut input)? == version && u8::decode(&mut input)? == version,
        "unsupported Monero block version",
    )?;
    varint(&mut input)?; // timestamp
    input.take(32)?;
    let nonce = bytes.len() - input.remaining();
    input.take(4)?;
    require(
        varint(&mut input)? == 2,
        "expected Monero miner transaction v2",
    )?;
    let unlock = varint(&mut input)?;
    require(
        varint(&mut input)? == 1 && u8::decode(&mut input)? == 255,
        "invalid Monero generation input",
    )?;
    let height = varint(&mut input)?;
    require(
        height.checked_add(60) == Some(unlock),
        "invalid Monero miner unlock height",
    )?;
    require(varint(&mut input)? == 1, "expected one Monero miner output")?;
    varint(&mut input)?; // amount
    let tagged = version >= 15;
    require(
        u8::decode(&mut input)? == if tagged { 3 } else { 2 },
        "unexpected Monero miner output type",
    )?;
    input.take(32 + usize::from(tagged))?;
    let size = varint(&mut input)?;
    require(size <= MAX_PREFIX as u64, "oversized Monero extra")?;
    let commitment = auxiliary(input.take(size as usize)?)?;
    require(u8::decode(&mut input)? == 0, "expected null miner RingCT")?;
    let end = bytes.len() - input.remaining();
    require(end <= MAX_PREFIX, "oversized Monero proof prefix")?;
    Ok(Parts {
        nonce,
        prefix: &bytes[..end],
        tail: input,
        commitment,
    })
}

fn pair(left: Hash, right: Hash) -> Hash {
    Keccak256::new()
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}

impl Parts<'_> {
    // CryptoNote puts the initial unpaired leaves at the left of the
    // bottom layer. The coinbase is always first, even for an uneven tree.
    pub fn branch(&mut self) -> Result<(u32, Vec<Hash>)> {
        let others = varint(&mut self.tail)?;
        require(
            others < u64::from(MAX_COUNT) && others * 32 == self.tail.remaining() as u64,
            "invalid Monero transaction list",
        )?;
        let count = others as u32 + 1;
        let width = 1usize << count.ilog2();
        let unpaired = 2 * width - count as usize;
        // Omit index zero. It contains the miner transaction and is
        // reconstructed separately when verifying a proof.
        let mut layer = Vec::with_capacity(width - 1);
        for i in 1..width {
            let hash = self.tail.array()?;
            layer.push(if i < unpaired {
                hash
            } else {
                pair(hash, self.tail.array()?)
            });
        }
        let mut siblings = Vec::new();
        while let Some(first) = layer.first() {
            siblings.push(*first);
            let pairs = layer.len() / 2;
            for i in 0..pairs {
                layer[i] = pair(layer[2 * i + 1], layer[2 * i + 2]);
            }
            layer.truncate(pairs);
        }
        Ok((count, siblings))
    }

    pub fn hashing_blob(&self, mut count: u32, siblings: &[Hash]) -> Vec<u8> {
        let header_end = self.nonce + 4;
        let miner = &self.prefix[header_end..self.prefix.len() - 1];
        // v2 transaction ID = Keccak(prefix hash || RCT base hash || null).
        let mut root: Hash = Keccak256::new()
            .chain_update(Keccak256::digest(miner))
            .chain_update(Keccak256::digest([0]))
            .chain_update([0; 32])
            .finalize()
            .into();
        for sibling in siblings {
            root = pair(root, *sibling);
        }
        let mut blob = self.prefix[..header_end].to_vec();
        blob.extend(root);
        while count >= 128 {
            blob.push(count as u8 | 128);
            count >>= 7;
        }
        blob.push(count as u8);
        blob
    }
}

//! Lossless wire encoding for a single RISC Zero succinct receipt.
//! The verifier still receives the original vector of u32 words. The
//! journal, control proof and public claim are never inferred or omitted.
use crate::codec::{Decode, Encode, Reader};
use crate::{Error, Result, require};
use bincode::Options;
use risc0_zkvm::{ReceiptClaim, SuccinctReceipt};
use std::collections::HashMap;

type Seal = SuccinctReceipt<ReceiptClaim>;
const MIN_COPY: usize = 8;
const MAX_WORDS: usize = u16::MAX as usize;

pub(super) fn encode(inner: &Seal) -> Result<Vec<u8>> {
    let mut metadata = inner.clone();
    let words = std::mem::take(&mut metadata.seal);
    let mut out = compress(&words)?;
    bincode::options()
        .serialize_into(&mut out, &metadata)
        .map_err(|_| Error("cannot encode ZeroSync claim"))?;
    Ok(out)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Seal> {
    let mut input = Reader::new(bytes);
    let words = expand(&mut input)?;
    let metadata = input.take(input.remaining())?;
    let mut inner: Seal = bincode::options()
        .with_limit(metadata.len() as u64)
        .reject_trailing_bytes()
        .deserialize(metadata)
        .map_err(|_| Error("invalid ZeroSync claim"))?;
    require(inner.seal.is_empty(), "duplicate ZeroSync seal")?;
    inner.seal = words;
    require(encode(&inner)? == bytes, "noncanonical ZeroSync seal")?;
    Ok(inner)
}

// Each run of literals is followed by a copy from earlier words, unless
// the declared output length has been reached. Always try the last match
// for the first word. Only lookups are used, so map iteration cannot affect
// the wire. Comparing stops at the current position to forbid overlap.
fn compress(words: &[u32]) -> Result<Vec<u8>> {
    require((1..=MAX_WORDS).contains(&words.len()), "invalid seal size")?;
    let mut out = Vec::new();
    let width: u8 = if words.iter().any(|w| w >> 31 != 0) {
        32
    } else {
        31
    };
    (words.len() as u16).encode(&mut out);
    width.encode(&mut out);
    let mut seen = HashMap::with_capacity(words.len());
    let mut start = 0;
    let mut i = 0;
    while i < words.len() {
        let Some(from) = seen.insert(words[i], i) else {
            i += 1;
            continue;
        };
        let count = words[from..i]
            .iter()
            .zip(&words[i..])
            .take_while(|(a, b)| a == b)
            .count();
        if count < MIN_COPY {
            i += 1;
            continue;
        }
        literals(&mut out, &words[start..i], width);
        (from as u16).encode(&mut out);
        (count as u16).encode(&mut out);
        i += count;
        start = i;
    }
    if start < words.len() {
        literals(&mut out, &words[start..], width);
    }
    Ok(out)
}

fn literals(out: &mut Vec<u8>, words: &[u32], width: u8) {
    (words.len() as u16).encode(out);
    let (mut buffer, mut bits) = (0u64, 0u8);
    for &word in words {
        buffer |= u64::from(word) << bits;
        bits += width;
        while bits >= 8 {
            out.push(buffer as u8);
            buffer >>= 8;
            bits -= 8;
        }
    }
    if bits > 0 {
        out.push(buffer as u8);
    }
}

fn expand(input: &mut Reader<'_>) -> Result<Vec<u32>> {
    let length = usize::from(u16::decode(input)?);
    let width = u8::decode(input)?;
    require(
        length > 0 && matches!(width, 31 | 32),
        "invalid seal header",
    )?;
    let mut words = Vec::with_capacity(length);
    let mask = (1u64 << width) - 1;
    while words.len() < length {
        let run = usize::from(u16::decode(input)?);
        require(run <= length - words.len(), "oversize seal literals")?;
        let (mut buffer, mut bits) = (0u64, 0u8);
        for _ in 0..run {
            while bits < width {
                buffer |= u64::from(u8::decode(input)?) << bits;
                bits += 8;
            }
            words.push((buffer & mask) as u32);
            buffer >>= width;
            bits -= width;
        }
        require(buffer == 0, "nonzero seal padding")?;
        if words.len() < length {
            let from = usize::from(u16::decode(input)?);
            let count = usize::from(u16::decode(input)?);
            require(
                count >= MIN_COPY && count <= length - words.len() && from + count <= words.len(),
                "invalid seal copy",
            )?;
            words.extend_from_within(from..from + count);
        }
    }
    Ok(words)
}

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/zerosync/seal.rs");

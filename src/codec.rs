//! Canonical, little-endian wire values. Lengths are checked before allocation.
use crate::{Error, Result, require};

pub trait Encode {
    fn encode(&self, out: &mut Vec<u8>);

    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

pub trait Decode: Sized {
    fn decode(input: &mut Reader<'_>) -> Result<Self>;

    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut input = Reader::new(bytes);
        let value = Self::decode(&mut input)?;
        require(input.remaining() == 0, "trailing bytes")?;
        Ok(value)
    }
}

pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self(input)
    }

    pub fn remaining(&self) -> usize {
        self.0.len()
    }

    pub fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (part, rest) = self
            .0
            .split_at_checked(size)
            .ok_or(Error("truncated message"))?;
        self.0 = rest;
        Ok(part)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| Error("wrong array size"))
    }

    pub fn list<T: Decode>(&mut self, limit: usize) -> Result<Vec<T>> {
        let n = u32::decode(self)? as usize;
        require(n <= limit && n <= self.remaining(), "invalid item count")?;
        (0..n).map(|_| T::decode(self)).collect()
    }
}

/// Canonical unsigned LEB128 for renewal bids.
pub(crate) fn write_varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

pub(crate) fn read_varint(input: &mut Reader<'_>) -> Result<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let byte = u8::decode(input)?;
        require(shift != 63 || byte <= 1, "variable-length integer overflow")?;
        n |= u64::from(byte & 127) << shift;
        if byte < 128 {
            require(
                shift == 0 || byte != 0,
                "non-canonical variable-length integer",
            )?;
            return Ok(n);
        }
    }
    Err(Error("unterminated variable-length integer"))
}

#[test]
fn bounded_canonical_integers() {
    for value in [0, 127, 128, 16383, 16384, u32::MAX as u64, u64::MAX] {
        let mut wire = Vec::new();
        write_varint(value, &mut wire);
        assert_eq!(read_varint(&mut Reader::new(&wire)), Ok(value));
    }
    for bad in [&[128, 0][..], &[255; 10], &[128; 11], &[128]] {
        assert!(read_varint(&mut Reader::new(bad)).is_err());
    }
}

pub fn put_list<T: Encode>(items: &[T], out: &mut Vec<u8>) {
    u32::try_from(items.len())
        .expect("bounded list")
        .encode(out);
    for item in items {
        item.encode(out);
    }
}

macro_rules! integer {
    ($ty:ty) => {
        impl Encode for $ty {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
        impl Decode for $ty {
            fn decode(input: &mut Reader<'_>) -> Result<Self> {
                Ok(Self::from_le_bytes(input.array()?))
            }
        }
    };
}

integer!(u8);
integer!(u16);
integer!(u32);
integer!(u64);
integer!(u128);

impl<const N: usize> Encode for [u8; N] {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self);
    }
}

impl<const N: usize> Decode for [u8; N] {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        input.array()
    }
}

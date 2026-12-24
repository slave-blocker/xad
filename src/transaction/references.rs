//! Encode the sorted ring as height differences and output indices.
//! Canonical unsigned LEB128 keeps common references to two to five bytes.
use super::*;
use crate::codec::{read_varint, write_varint};

pub(super) fn encode(ids: &References, out: &mut Vec<u8>) {
    let mut last = 0;
    for id in ids {
        write_varint(id.height.wrapping_sub(last), out);
        write_varint(u64::from(id.index), out);
        last = id.height;
    }
}

pub(super) fn decode(input: &mut Reader<'_>) -> Result<References> {
    let mut ids = [OutputId {
        height: 0,
        index: 0,
    }; RING_SIZE];
    let mut last = 0u64;
    for id in &mut ids {
        last = last
            .checked_add(read_varint(input)?)
            .ok_or(Error("ring height overflow"))?;
        require(
            (1..=crate::protocol::MAX_HEIGHT).contains(&last),
            "invalid ring height",
        )?;
        *id = OutputId {
            height: last,
            index: u32::try_from(read_varint(input)?).map_err(|_| Error("ring index overflow"))?,
        };
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut wire = Vec::new();
        write_varint(u64::MAX, &mut wire);
        wire.extend([0, 1, 0]);
        assert!(decode(&mut Reader::new(&wire)).is_err());
    }
}

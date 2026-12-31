//! Lossless framing for the mandatory proof. Reconstruct the library's
//! compressed points before any of the existing point and pairing checks.
use super::*;

const ELEMENT: usize = 48;
const GROUP: usize = 19;
// A BLS12-381 field element starts with 00..1a. The first element of
// each point also has a sign flag or the single infinity marker.
const PLAIN: u8 = 27;
const FLAGGED: u8 = 2 * PLAIN + 1;
const _: () = assert!((FLAGGED as u128).checked_pow(GROUP as u32).is_some());

// Point kinds are public and fixed by the proof equations. A second
// field of G2 never carries a flag, so no type tags travel on the wire.
#[derive(Default)]
pub(super) struct Layout(Vec<u8>);

impl Layout {
    pub(super) fn g1(&mut self, n: usize) {
        self.0.extend(std::iter::repeat_n(FLAGGED, n));
    }

    pub(super) fn g2(&mut self, n: usize) {
        for _ in 0..n {
            self.0.extend([FLAGGED, PLAIN]);
        }
    }

    fn selector(&mut self, inputs: usize) {
        // Each ring follows the same shared header.
        self.g1(2);
        self.g2(2);
        for _ in 0..inputs {
            self.g1(4);
            self.g2(2);
            for _ in 1..RING_SIZE {
                self.g2(1);
                self.g1(1);
            }
            self.g1(1);
        }
        let rows = 2 * (inputs + 1);
        self.g2(rows);
        self.g1(rows);
    }

    pub(super) fn payment(inputs: usize, outputs: usize, reduction: Option<Ratio>) -> Result<Self> {
        let mut layout = Self::default();
        if let Some(ratio) = reduction {
            layout.g1(2);
            range_layout(&mut layout, 1, ratio.before - 1)?;
        }
        layout.selector(inputs);
        range_layout(&mut layout, outputs, CREDIT_MAX_OFFSET)?;
        Ok(layout)
    }

    pub(super) fn swap() -> Result<Self> {
        let mut layout = Self::default();
        range_layout(&mut layout, 1, CAPACITY)?;
        layout.g2(1);
        Ok(layout)
    }

    fn encoded_len(&self) -> usize {
        self.0.len() * (ELEMENT - 1) + self.0.chunks(GROUP).map(width).sum::<usize>()
    }

    pub(super) fn unpack(&self, proof: &FundingProof) -> Result<Vec<u8>> {
        let bytes = proof.as_bytes();
        require(
            bytes.len() == self.encoded_len(),
            "wrong packed proof length",
        )?;
        let mut input = Reader::new(bytes);
        let mut raw = Vec::with_capacity(self.0.len() * ELEMENT);
        for radices in self.0.chunks(GROUP) {
            let n = width(radices);
            let mut word = [0; 16];
            word[..n].copy_from_slice(input.take(n)?);
            let mut code = u128::from_le_bytes(word);
            for &radix in radices {
                let digit = (code % u128::from(radix)) as u8;
                code /= u128::from(radix);
                raw.push(match (radix, digit) {
                    (PLAIN, d) => d,
                    (FLAGGED, 54) => 0xc0,
                    (_, d) if d < PLAIN => 0x80 + d,
                    (_, d) => 0xa0 + (d - PLAIN),
                });
                raw.extend_from_slice(input.take(ELEMENT - 1)?);
            }
            require(code == 0, "non-canonical proof prefixes")?;
        }
        Ok(raw)
    }
}

fn width(radices: &[u8]) -> usize {
    let count = radices.iter().copied().map(u128::from).product::<u128>();
    ((u128::BITS - (count - 1).leading_zeros()) as usize).div_ceil(8)
}

fn digit(head: u8) -> Result<(u8, u8)> {
    Ok(match head {
        0..=0x1a => (PLAIN, head),
        0x80..=0x9a => (FLAGGED, head - 0x80),
        0xa0..=0xba => (FLAGGED, head - 0xa0 + PLAIN),
        0xc0 => (FLAGGED, 2 * PLAIN),
        _ => return Err(Error("invalid proof element prefix")),
    })
}

pub(in crate::transaction) fn pack(raw: &[u8]) -> Result<FundingProof> {
    require(raw.len().is_multiple_of(ELEMENT), "partial proof element")?;
    let mut out = Vec::with_capacity(raw.len());
    for group in raw.chunks(ELEMENT * GROUP) {
        let mut code = 0u128;
        let mut radices = [0; GROUP];
        for (i, element) in group.chunks_exact(ELEMENT).enumerate().rev() {
            let (radix, d) = digit(element[0])?;
            radices[i] = radix;
            code = code * u128::from(radix) + u128::from(d);
        }
        let n = width(&radices[..group.len() / ELEMENT]);
        out.extend_from_slice(&code.to_le_bytes()[..n]);
        for element in group.chunks_exact(ELEMENT) {
            out.extend_from_slice(&element[1..]);
        }
    }
    FundingProof::from_bytes(&out)
}

#[cfg(test)]
pub(in crate::transaction) fn unpack(tx: &Transaction) -> Result<Vec<u8>> {
    let layout = if tx.actions().any(|a| a.lock().is_some()) {
        Layout::swap()?
    } else {
        let reduction = tx.core.inputs[0]
            .conversion
            .as_ref()
            .map(|_| tx.scale().ratio());
        Layout::payment(tx.core.inputs.len(), tx.outputs().len(), reduction)?
    };
    layout.unpack(&tx.core.proof.funding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_renewal_layout_is_fixed_at_both_reduction_limits() -> Result<()> {
        use crate::amount::RETAINED_LIMIT;
        assert_eq!(Layout::payment(1, 1, None)?.encoded_len(), 7_918);
        for before in [RETAINED_LIMIT + 1, CAPACITY] {
            let ratio = Ratio {
                kept: RETAINED_LIMIT,
                before,
            };
            assert_eq!(Layout::payment(1, 1, Some(ratio))?.encoded_len(), 12_498);
        }
        Ok(())
    }

    #[test]
    fn mixed_prefixes_have_a_fixed_little_endian_encoding() -> Result<()> {
        let mut layout = Layout::default();
        layout.g1(3);
        layout.g2(8);
        layout.g1(1);
        let mut raw = vec![0; 20 * ELEMENT];
        let heads = [0x80, 0xba, 0xc0]
            .into_iter()
            .chain([0xa0, 0x1a].into_iter().cycle().take(16))
            .chain([0x9a]);
        for (i, head) in heads.enumerate() {
            raw[i * ELEMENT] = head;
            raw[i * ELEMENT + 1] = i as u8;
        }
        let proof = pack(&raw)?;
        let bytes = proof.as_bytes();
        assert_eq!(
            &bytes[..13],
            &[
                0x61, 0xf6, 0x8d, 0x1b, 0x4b, 0x82, 0x19, 0x93, 0x07, 0x6b, 0x0b, 0xc2, 0x30
            ]
        );
        assert_eq!(&bytes[906..908], &[26, 19]);
        assert_eq!(layout.unpack(&proof)?, raw);
        let mut bad = bytes.to_vec();
        bad[906] = FLAGGED;
        assert_eq!(
            layout.unpack(&FundingProof::from_bytes(&bad)?),
            Err(Error("non-canonical proof prefixes"))
        );
        Ok(())
    }

    #[test]
    fn every_encodable_prefix_round_trips_in_each_position() -> Result<()> {
        for head in 0..=u8::MAX {
            let valid = matches!(head, 0..=0x1a | 0x80..=0x9a | 0xa0..=0xba | 0xc0);
            assert_eq!(digit(head).is_ok(), valid);
            if valid {
                for position in 0..GROUP {
                    let mut raw = [0xc0; ELEMENT * GROUP];
                    raw[position * ELEMENT] = head;
                    let mut layout = Layout(vec![FLAGGED; GROUP]);
                    if head < 0x80 {
                        layout.0[position] = PLAIN;
                    }
                    let proof = pack(&raw)?;
                    assert_eq!(layout.unpack(&proof)?, raw);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn point_bytes_survive_group_boundaries_and_partial_groups() -> Result<()> {
        let mut raw = Vec::new();
        let mut layout = Layout::default();
        for _ in 0..GROUP {
            for point in [G1::generator(), -G1::generator(), G1::identity()] {
                point.encode(&mut raw);
            }
            layout.g1(3);
            for point in [G2::generator(), -G2::generator(), G2::identity()] {
                point.encode(&mut raw);
            }
            layout.g2(3);
            let proof = pack(&raw)?;
            assert_eq!(layout.unpack(&proof)?, raw);
            assert_eq!(pack(&layout.unpack(&proof)?)?.as_bytes(), proof.as_bytes());
        }
        Ok(())
    }

    #[test]
    fn rejects_spare_codes_and_incomplete_elements() -> Result<()> {
        for count in 1..=GROUP {
            let layout = Layout(vec![FLAGGED; count]);
            let raw = vec![0xc0; count * ELEMENT];
            let mut bytes = pack(&raw)?.as_bytes().to_vec();
            let n = width(&layout.0);
            let limit = u128::from(FLAGGED).pow(count as u32);
            bytes[..n].copy_from_slice(&limit.to_le_bytes()[..n]);
            assert_eq!(
                layout.unpack(&FundingProof::from_bytes(&bytes)?),
                Err(Error("non-canonical proof prefixes"))
            );
            bytes[..n].fill(0);
            bytes.pop();
            assert!(layout.unpack(&FundingProof::from_bytes(&bytes)?).is_err());
            bytes.extend([0, 0]);
            assert!(layout.unpack(&FundingProof::from_bytes(&bytes)?).is_err());
            assert!(pack(&raw[1..]).is_err());
        }
        Ok(())
    }
}

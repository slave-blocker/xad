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

    pub(super) fn payment(
        inputs: usize,
        outputs: usize,
        reduction: Option<Ratio>,
        max_offset: u64,
    ) -> Result<Self> {
        let mut layout = Self::default();
        if let Some(ratio) = reduction {
            layout.g1(2);
            range_layout(&mut layout, 1, ratio.before - 1)?;
        }
        layout.selector(inputs);
        range_layout(&mut layout, outputs, max_offset)?;
        Ok(layout)
    }

    pub(super) fn swap() -> Result<Self> {
        let mut layout = Self::default();
        range_layout(&mut layout, 1, CAPACITY)?;
        layout.g2(1);
        Ok(layout)
    }

    pub(super) fn encoded_len(&self) -> usize {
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

#[cfg(all(test, xad_local_tests))]
include!("../../../../../tests/unit/transaction/fail_stop/funding/compact/packed.rs");

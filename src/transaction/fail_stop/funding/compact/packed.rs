//! Lossless framing for the mandatory proof. Reconstruct the library's
//! compressed points before any of the existing point and pairing checks.
use super::*;

const ELEMENT: usize = 48;
// The field modulus starts with 0x1a01. Store
// its first two bytes in radix 0x1a02. The first coordinate also
// encodes a sign, with one additional code for infinity.
const PLAIN: u16 = 0x1a02;
const FLAGGED: u16 = 2 * PLAIN + 1;
const TAIL: usize = ELEMENT - 2;

// Point kinds are public and fixed by the proof equations. A second
// field of G2 never carries a flag, so no type tags travel on the wire.
#[derive(Default)]
pub(super) struct Layout(Vec<u16>);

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

    pub(super) fn encoded_len(&self) -> usize {
        self.0.len() * TAIL + width(&self.0)
    }

    pub(super) fn unpack(&self, proof: &FundingProof) -> Result<Vec<u8>> {
        let bytes = proof.as_bytes();
        let n = width(&self.0);
        require(
            bytes.len() == n + self.0.len() * TAIL,
            "wrong packed proof length",
        )?;
        let (prefix, tails) = bytes.split_at(n);
        let mut code = prefix.to_vec();
        let mut raw = Vec::with_capacity(self.0.len() * ELEMENT);
        for (&radix, tail) in self.0.iter().zip(tails.chunks_exact(TAIL)) {
            let digit = divide(&mut code, radix);
            let head = match (radix, digit) {
                (PLAIN, d) => d,
                (FLAGGED, d) if d == FLAGGED - 1 => 0xc000,
                (_, d) if d < PLAIN => 0x8000 + d,
                (_, d) => 0xa000 + (d - PLAIN),
            };
            raw.extend_from_slice(&head.to_be_bytes());
            raw.extend_from_slice(tail);
        }
        require(code.iter().all(|&b| b == 0), "non-canonical proof prefixes")?;
        Ok(raw)
    }
}

// One little-endian integer across the entire proof. A carry or
// remainder is below the radix, so each byte step fits in 24 bits.
fn append_digit(code: &mut Vec<u8>, radix: u16, digit: u16) {
    let mut carry = u32::from(digit);
    for byte in code.iter_mut() {
        carry += u32::from(*byte) * u32::from(radix);
        *byte = carry as u8;
        carry >>= 8;
    }
    while carry != 0 {
        code.push(carry as u8);
        carry >>= 8;
    }
}

fn divide(code: &mut [u8], radix: u16) -> u16 {
    let mut rem = 0u32;
    for byte in code.iter_mut().rev() {
        let word = (rem << 8) | u32::from(*byte);
        *byte = (word / u32::from(radix)) as u8;
        rem = word % u32::from(radix);
    }
    rem as u16
}

// The maximum code is the product of the radices minus one.
fn width(radices: &[u16]) -> usize {
    let mut max = Vec::new();
    for &radix in radices {
        append_digit(&mut max, radix, radix - 1);
    }
    max.len()
}

fn digit(head: u16) -> Result<(u16, u16)> {
    Ok(match head {
        0..=0x1a01 => (PLAIN, head),
        0x8000..=0x9a01 => (FLAGGED, head - 0x8000),
        0xa000..=0xba01 => (FLAGGED, head - 0xa000 + PLAIN),
        0xc000 => (FLAGGED, FLAGGED - 1),
        _ => return Err(Error("invalid proof element prefix")),
    })
}

pub(in crate::transaction) fn pack(raw: &[u8]) -> Result<FundingProof> {
    require(raw.len().is_multiple_of(ELEMENT), "partial proof element")?;
    let mut out = Vec::with_capacity(raw.len());
    let mut radices = Vec::with_capacity(raw.len() / ELEMENT);
    for element in raw.chunks_exact(ELEMENT).rev() {
        let (radix, d) = digit(u16::from_be_bytes([element[0], element[1]]))?;
        radices.push(radix);
        append_digit(&mut out, radix, d);
    }
    out.resize(width(&radices), 0);
    for element in raw.chunks_exact(ELEMENT) {
        out.extend_from_slice(&element[2..]);
    }
    FundingProof::from_bytes(&out)
}

#[cfg(all(test, xad_local_tests))]
include!("../../../../../tests/unit/transaction/fail_stop/funding/compact/packed.rs");

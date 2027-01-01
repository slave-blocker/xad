//! An integer range as a polynomial factorization. Each byte can be
//! written as 126 plus the sum of five entries of DIGITS. Eight scaled
//! copies give a monic degree-40 factor and its degree-48 complement.
use super::*;
use std::sync::LazyLock;
use subtle::{Choice, ConditionallySelectable};

// Either eight full digits, or at most seven digits and eight pairs.
pub(super) const LARGE: usize = 7 * 6 + 8;
pub(super) const SMALL: usize = 7 * 5 + 8;
const DIGITS: [i64; 11] = [-73, -35, -13, -4, -1, 0, 1, 2, 5, 13, 108];

fn codebook() -> [u16; 256] {
    let mut codes = [0; 256];
    for mask in 0u16..1 << DIGITS.len() {
        if mask.count_ones() != 5 {
            continue;
        }
        let mut value = 126;
        for (i, weight) in DIGITS.iter().enumerate() {
            if mask & (1 << i) != 0 {
                value += weight;
            }
        }
        codes[value as usize] = mask;
    }
    assert!(codes.iter().all(|&code| code != 0));
    codes
}

// Multiply by (X + w) if selected. Keep fixed memory access patterns
// for the secret amount. There is no constant-time audit of this lab.
fn append(poly: &mut [Fr], w: Fr, selected: Choice) {
    for j in (1..poly.len()).rev() {
        let product = poly[j] * w + poly[j - 1];
        poly[j] = Fr::conditional_select(&poly[j], &product, selected);
    }
    poly[0] = Fr::conditional_select(&poly[0], &(poly[0] * w), selected);
}

// For a publicly known maximum T, first cover [0, 2^m - 1] and then
// add a final binary weight T - (2^m - 1). The intervals touch or overlap.
// Only the initial rewards have a known common input amount in this lab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Domain {
    bytes: usize,
    bits: usize,
    extra: u64,
}

fn signed(value: i128) -> Fr {
    let magnitude = Fr::from(value.unsigned_abs() as u64);
    if value < 0 { -magnitude } else { magnitude }
}

impl Domain {
    pub fn new(limit: u64) -> Self {
        let n = (u128::from(limit) + 1).ilog2() as usize;
        let ordinary = ((1u128 << n) - 1) as u64;
        Self {
            bytes: n / 8,
            bits: n % 8,
            extra: limit - ordinary,
        }
    }

    fn has_extra(self) -> bool {
        self.extra > 0 || self.bytes + self.bits == 0
    }

    pub fn degrees(self) -> (usize, usize) {
        let pairs = self.bits + usize::from(self.has_extra());
        (6 * self.bytes + pairs, 5 * self.bytes + pairs)
    }

    pub fn offset(self) -> u64 {
        (0..self.bytes).map(|i| 126u64 << (8 * i)).sum()
    }

    fn weights(self) -> impl Iterator<Item = i128> {
        let digits =
            (0..self.bytes).flat_map(|i| DIGITS.into_iter().map(move |d| i128::from(d) << (8 * i)));
        let binary = (0..self.bits).map(move |i| 1i128 << (8 * self.bytes + i));
        let extra = self.has_extra().then_some(i128::from(self.extra));
        digits.chain(binary.chain(extra).flat_map(|w| [0, w]))
    }

    pub fn target(self, t: u64) -> Fr {
        self.weights().map(|w| Fr::from(t) + signed(w)).product()
    }

    fn choices(self, value: u64) -> Zeroizing<Vec<u16>> {
        static TABLE: LazyLock<[u16; 256]> = LazyLock::new(codebook);
        use subtle::ConstantTimeEq;
        let upper = (1u128 << (8 * self.bytes + self.bits)) - 1;
        let take = u16::from(u128::from(value) > upper);
        let ordinary = value - u64::from(take) * self.extra;
        let mut choices = Zeroizing::new(Vec::new());
        for byte in &ordinary.to_le_bytes()[..self.bytes] {
            let mut code = 0u16;
            for (i, item) in TABLE.iter().enumerate() {
                code.conditional_assign(item, byte.ct_eq(&(i as u8)));
            }
            choices.extend((0..DIGITS.len()).map(|j| (code >> j) & 1));
        }
        for i in 0..self.bits {
            let bit = ((ordinary >> (8 * self.bytes + i)) & 1) as u16;
            choices.extend([1 - bit, bit]);
        }
        if self.has_extra() {
            choices.extend([1 - take, take]);
        }
        choices
    }

    pub fn split(self, value: u64) -> (Zeroizing<Vec<Fr>>, Zeroizing<Vec<Fr>>) {
        let (large, small) = self.degrees();
        let mut left = Zeroizing::new(vec![Fr::zero(); large + 1]);
        let mut right = Zeroizing::new(vec![Fr::zero(); small + 1]);
        left[0] = Fr::one();
        right[0] = Fr::one();
        let choices = self.choices(value);
        for (weight, &bit) in self.weights().zip(choices.iter()) {
            let selected = Choice::from(bit as u8);
            append(&mut left, signed(weight), !selected);
            append(&mut right, signed(weight), selected);
        }
        (left, right)
    }
}

#[cfg(all(test, xad_local_tests))]
include!("../../../tests/unit/transaction/fail_stop/factors.rs");

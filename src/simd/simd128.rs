//! WebAssembly SIMD128 kernels.
//!
//! An engine without SIMD rejects the whole module that holds one SIMD
//! instruction, so there is no runtime detection: these are compiled in where
//! the target or the `wasm-simd` feature enables `simd128`.
//!
//! The SSSE3 algorithms, except that wasm has no shift per lane nor high
//! multiply: encode gives every symbol its own word, for `i16x8.mul` to shift
//! into the high byte. `swizzle` reads 0 for any index past 15.

use super::layout::{MERGE, by_encoding};
use super::{decode_steps, encode_steps, window, window_mut};
use crate::table::Table;

use core::arch::wasm32::{
    i8x16_swizzle, i16x8_mul, i16x8_shl, i32x4_dot_i16x8, u8x16_add, u8x16_bitmask, u8x16_shuffle,
    u8x16_splat, u8x16_sub, u16x8, u16x8_shr, u16x8_splat, u64x2, u64x2_extract_lane, v128,
    v128_and, v128_bitselect, v128_or, v128_xor,
};

#[cfg(test)]
mod tests;

/// Safe code has no `v128.load`; LLVM fuses the two lanes into one.
#[inline]
#[target_feature(enable = "simd128")]
fn load(src: &[u8; 16]) -> v128 {
    u64x2(
        u64::from_le_bytes(*window(src, 0)),
        u64::from_le_bytes(*window(src, 8)),
    )
}

/// As [`load`], for `v128.store`.
#[inline]
#[target_feature(enable = "simd128")]
fn store(dst: &mut [u8; 16], v: v128) {
    *window_mut(dst, 0) = u64x2_extract_lane::<0>(v).to_le_bytes();
    *window_mut(dst, 8) = u64x2_extract_lane::<1>(v).to_le_bytes();
}

struct Split {
    /// Byte shuffle giving each symbol of a group a word, holding it from at
    /// most bit 7.
    words: [u8; 16],
    /// Multiplier shifting it to bit 8.
    shifts: [u16; 8],
}

impl Split {
    #[allow(clippy::cast_possible_truncation)] // indices below 16
    const fn new(bit: usize, msb: bool) -> Self {
        let mut s = Self {
            words: [0x80; 16],
            shifts: [0; 8],
        };
        let mut i = 0;
        while i < 8 {
            let (byte, at) = ((i * bit / 8) as u8, i * bit % 8);
            let spans = at + bit > 8;
            let from = if !msb {
                at
            } else if spans {
                16 - at - bit
            } else {
                8 - at - bit
            };
            s.words[2 * i] = if msb && spans { byte + 1 } else { byte };
            if spans {
                s.words[2 * i + 1] = if msb { byte } else { byte + 1 };
            }
            s.shifts[i] = 1 << (8 - from);
            i += 1;
        }
        s
    }
}

static SPLIT: [[Split; 2]; 6] = by_encoding!(Split::new);

#[inline]
#[target_feature(enable = "simd128")]
fn words([a, b, c, d]: [u16; 4]) -> v128 {
    u16x8(a, b, c, d, a, b, c, d)
}

/// The encoder, looking symbols up in `ROWS` rows of 16.
#[inline]
#[target_feature(enable = "simd128")]
fn encode_rows<const ROWS: usize>(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    let split = &SPLIT[t.bit - 1][usize::from(t.msb)];
    let first = load(&split.words);
    // The second group's bytes; an index past 15 stays so.
    let second = u8x16_add(first, u8x16_splat(t.bit as u8));
    let [a, b, c, d, e, f, g, h] = split.shifts;
    let shifts = u16x8(a, b, c, d, e, f, g, h);
    let mask = u8x16_splat((1 << t.bit) - 1);
    let mut rows = [u8x16_splat(0); ROWS];
    for (i, row) in rows.iter_mut().enumerate() {
        *row = load(window(t.symbols, 16 * i));
    }

    encode_steps::<16, 16>(t.bit, input, output, |src, out| {
        let v = load(src);
        let high_bytes = u8x16_shuffle::<1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31>(
            i16x8_mul(i8x16_swizzle(v, first), shifts),
            i16x8_mul(i8x16_swizzle(v, second), shifts),
        );
        let mut values = v128_and(high_bytes, mask);
        // Each lookup reads 0 outside its row.
        let mut symbols = i8x16_swizzle(rows[0], values);
        for &row in &rows[1..] {
            values = u8x16_sub(values, u8x16_splat(16));
            symbols = v128_or(symbols, i8x16_swizzle(row, values));
        }
        store(out, symbols);
    });
}

/// As [`super::encode`].
#[target_feature(enable = "simd128")]
pub(super) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    match t.bit {
        6 => encode_rows::<4>(t, input, output),
        5 => encode_rows::<2>(t, input, output),
        _ => encode_rows::<1>(t, input, output),
    }
}

/// The decoder for symbols in `ROWS` rows.
#[inline]
#[target_feature(enable = "simd128")]
fn decode_rows<const ROWS: usize>(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    let merge = &MERGE[t.bit - 1][usize::from(t.msb)];
    let halves = words(merge.halves);
    let (pack, middle) = (load(&merge.pack), load(&merge.middle));
    let low_value = u16x8_splat((1 << t.bit) - 1);
    let pair_value = u16x8_splat((1 << (2 * t.bit)) - 1);
    let bit = t.bit as u32;
    // XOR-ing bit 7 leaves it set in values only.
    let valid = u8x16_splat(0x80);
    let mut rows = [(valid, valid); ROWS];
    let used = (0..8u8).filter(|h| t.kernels.rows >> h & 1 != 0);
    for (row, h) in rows.iter_mut().zip(used) {
        let values = load(window(t.values, 16 * usize::from(h)));
        *row = (u8x16_splat(h << 4), v128_xor(values, valid));
    }

    decode_steps::<16, 16>(t, input, output, |src, out| {
        let v = load(src);
        let mut found = u8x16_splat(0);
        for (key, row) in rows {
            found = v128_or(found, i8x16_swizzle(row, v128_xor(v, key)));
        }
        let values = v128_and(found, u8x16_splat(0x3F));
        let pairs = if t.msb {
            v128_bitselect(u16x8_shr(values, 8), i16x8_shl(values, bit), low_value)
        } else {
            v128_bitselect(values, u16x8_shr(values, 8 - bit), low_value)
        };
        let pairs = v128_and(pairs, pair_value);
        let halves = i32x4_dot_i16x8(pairs, halves);
        store(
            out,
            v128_or(i8x16_swizzle(halves, pack), i8x16_swizzle(halves, middle)),
        );
        u8x16_bitmask(found) == 0xFFFF
    })
}

/// As [`super::decode`].
#[target_feature(enable = "simd128")]
pub(super) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    match t.kernels.rows.count_ones() {
        1 => decode_rows::<1>(t, input, output),
        2 => decode_rows::<2>(t, input, output),
        3 => decode_rows::<3>(t, input, output),
        4 => decode_rows::<4>(t, input, output),
        5 => decode_rows::<5>(t, input, output),
        6 => decode_rows::<6>(t, input, output),
        7 => decode_rows::<7>(t, input, output),
        _ => decode_rows::<8>(t, input, output),
    }
}

//! SSSE3 kernels: the AVX2 algorithms on one lane, two groups a step.

use super::arch::{
    _mm_adds_epu8, _mm_and_si128, _mm_madd_epi16, _mm_maddubs_epi16, _mm_movemask_epi8,
    _mm_mulhi_epu16, _mm_mullo_epi16, _mm_or_si128, _mm_set1_epi8, _mm_set1_epi16, _mm_set1_epi64x,
    _mm_setzero_si128, _mm_shuffle_epi8, _mm_sub_epi8, _mm_xor_si128,
};
use super::layout::MERGE;
use super::layout::split::{SWAP, Split};
use super::{decode_steps, encode_steps, window};
use crate::table::Table;
use cpu_dispatch::{cast, kernel, load, store};

#[cfg(test)]
mod tests;

/// The encoder, looking symbols up in `ROWS` rows of 16. The width is a
/// constant so that LLVM sees the multipliers: it widens a high multiply by
/// unknown ones to 32-bit lanes.
#[inline]
#[target_feature(enable = "ssse3")]
fn encode_rows<const BIT: usize, const ROWS: usize, const MSB: bool>(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) {
    let split = const { Split::new(BIT, MSB) };
    let spread = load(&split.spread);
    let words = |w: [u16; 4]| _mm_set1_epi64x(cast(w));
    let (right_mask, right) = (words(split.right_mask), words(split.right));
    let (left_mask, left) = (words(split.left_mask), words(split.left));
    let swap = load(&SWAP);
    // Each row past the first is XOR-ed with the one before, whose lookup it
    // cancels: `pshufb` reads 0 while the index is still negative.
    let mut rows = [_mm_setzero_si128(); ROWS];
    for (i, row) in rows.iter_mut().enumerate() {
        *row = load(window(t.symbols, 16 * i));
        if i > 0 {
            *row = _mm_xor_si128(*row, load(window(t.symbols, 16 * (i - 1))));
        }
    }

    encode_steps::<16, 16>(BIT, input, output, |src, out| {
        let pairs = _mm_shuffle_epi8(load(src), spread);
        let mut values = _mm_or_si128(
            _mm_mulhi_epu16(_mm_and_si128(pairs, right_mask), right),
            _mm_mullo_epi16(_mm_and_si128(pairs, left_mask), left),
        );
        if !MSB {
            values = _mm_shuffle_epi8(values, swap);
        }
        let mut symbols = _mm_shuffle_epi8(rows[0], values);
        for &row in &rows[1..] {
            values = _mm_sub_epi8(values, _mm_set1_epi8(16));
            symbols = _mm_xor_si128(symbols, _mm_shuffle_epi8(row, values));
        }
        store(out, symbols);
    });
}

kernel! { "ssse3" =>
    /// As [`super::encode`].
    pub(super) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
        match (t.bit, t.msb) {
            (1, true) => encode_rows::<1, 1, true>(t, input, output),
            (2, true) => encode_rows::<2, 1, true>(t, input, output),
            (3, true) => encode_rows::<3, 1, true>(t, input, output),
            (4, true) => encode_rows::<4, 1, true>(t, input, output),
            (5, true) => encode_rows::<5, 2, true>(t, input, output),
            (_, true) => encode_rows::<6, 4, true>(t, input, output),
            (1, false) => encode_rows::<1, 1, false>(t, input, output),
            (2, false) => encode_rows::<2, 1, false>(t, input, output),
            (3, false) => encode_rows::<3, 1, false>(t, input, output),
            (4, false) => encode_rows::<4, 1, false>(t, input, output),
            (5, false) => encode_rows::<5, 2, false>(t, input, output),
            (_, false) => encode_rows::<6, 4, false>(t, input, output),
        }
    }
}

/// The decoder for symbols in `ROWS` rows.
#[inline]
#[target_feature(enable = "ssse3")]
fn decode_rows<const ROWS: usize>(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    let merge = &MERGE[t.bit - 1][usize::from(t.msb)];
    let pairs = _mm_set1_epi16(cast(merge.pairs));
    let halves = _mm_set1_epi64x(cast(merge.halves));
    let pack = load(&merge.pack);
    let middle = load(&merge.middle);
    // XOR-ing bit 7 leaves it set in values only.
    let valid = _mm_set1_epi8(-128);
    let mut rows = [(_mm_setzero_si128(), _mm_setzero_si128()); ROWS];
    let used = (0..8u8).filter(|h| t.kernels.rows >> h & 1 != 0);
    for (row, h) in rows.iter_mut().zip(used) {
        *row = (
            _mm_set1_epi8((h << 4).cast_signed()),
            _mm_xor_si128(load(window(t.values, 16 * usize::from(h))), valid),
        );
    }

    decode_steps::<16, 16>(t, input, output, |src, out| {
        let v = load(src);
        let mut found = _mm_setzero_si128();
        for (key, row) in rows {
            // Below 16 for this row's characters. The saturating add sets bit
            // 7 for all others, which read 0.
            let index = _mm_adds_epu8(_mm_xor_si128(v, key), _mm_set1_epi8(0x70));
            found = _mm_or_si128(found, _mm_shuffle_epi8(row, index));
        }
        let values = _mm_and_si128(found, _mm_set1_epi8(0x3F));
        let halves = _mm_madd_epi16(_mm_maddubs_epi16(values, pairs), halves);
        let bytes = _mm_or_si128(
            _mm_shuffle_epi8(halves, pack),
            _mm_shuffle_epi8(halves, middle),
        );
        store(out, bytes);
        _mm_movemask_epi8(found) == 0xFFFF
    })
}

kernel! { "ssse3" =>
    /// As [`super::decode`].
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
}

//! AVX2 kernels.
//!
//! Encode gives each pair of symbols a word by `vpshufb`, shifts one symbol
//! right by `vpmulhuw` and the other left by `vpmullw`, and looks the values
//! up 16 symbols at a time. Decode looks characters up in the rows of 16 that
//! hold any symbol, whose entries read 0 for every other character, then
//! merges values by `vpmaddubsw` and `vpmaddwd`.

use super::arch::{
    __m256i, _mm256_adds_epu8, _mm256_and_si256, _mm256_broadcastsi128_si256,
    _mm256_castsi256_si128, _mm256_extracti128_si256, _mm256_madd_epi16, _mm256_maddubs_epi16,
    _mm256_movemask_epi8, _mm256_mulhi_epu16, _mm256_mullo_epi16, _mm256_or_si256,
    _mm256_set_m128i, _mm256_set1_epi8, _mm256_set1_epi16, _mm256_set1_epi64x,
    _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_sub_epi8, _mm256_xor_si256,
};
use super::layout::MERGE;
use super::layout::split::{SWAP, Split};
use super::{decode_steps, encode_steps, window, window_mut};
use crate::table::Table;
use cpu_dispatch::{cast, kernel, load, store};

#[cfg(test)]
mod tests;

/// `s[at..at + 16]` in both lanes.
#[inline]
#[target_feature(enable = "avx2")]
fn broadcast(s: &[u8], at: usize) -> __m256i {
    _mm256_broadcastsi128_si256(load(window(s, at)))
}

/// The encoder, looking symbols up in `ROWS` rows of 16. The width is a
/// constant so that LLVM sees the multipliers: it widens a high multiply by
/// unknown ones to 32-bit lanes.
#[inline]
#[target_feature(enable = "avx2")]
fn encode_rows<const BIT: usize, const ROWS: usize, const MSB: bool>(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) {
    let split = const { Split::new(BIT, MSB) };
    let spread = broadcast(&split.spread, 0);
    let words = |w: [u16; 4]| _mm256_set1_epi64x(cast(w));
    let (right_mask, right) = (words(split.right_mask), words(split.right));
    let (left_mask, left) = (words(split.left_mask), words(split.left));
    let swap = broadcast(&SWAP, 0);
    // Each row past the first is XOR-ed with the one before, whose lookup it
    // cancels: `vpshufb` reads 0 while the index is still negative.
    let mut rows = [_mm256_setzero_si256(); ROWS];
    for (i, row) in rows.iter_mut().enumerate() {
        *row = broadcast(t.symbols, 16 * i);
        if i > 0 {
            *row = _mm256_xor_si256(*row, broadcast(t.symbols, 16 * (i - 1)));
        }
    }

    encode_steps::<32, 32>(BIT, input, output, |src, out| {
        // Two groups a lane.
        let v = _mm256_set_m128i(load(window(src, 2 * BIT)), load(window(src, 0)));
        let pairs = _mm256_shuffle_epi8(v, spread);
        let mut values = _mm256_or_si256(
            _mm256_mulhi_epu16(_mm256_and_si256(pairs, right_mask), right),
            _mm256_mullo_epi16(_mm256_and_si256(pairs, left_mask), left),
        );
        if !MSB {
            values = _mm256_shuffle_epi8(values, swap);
        }
        let mut symbols = _mm256_shuffle_epi8(rows[0], values);
        for &row in &rows[1..] {
            values = _mm256_sub_epi8(values, _mm256_set1_epi8(16));
            symbols = _mm256_xor_si256(symbols, _mm256_shuffle_epi8(row, values));
        }
        store(out, symbols);
    });
}

kernel! { "avx2" =>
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
#[target_feature(enable = "avx2")]
fn decode_rows<const ROWS: usize>(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    let merge = &MERGE[t.bit - 1][usize::from(t.msb)];
    let pairs = _mm256_set1_epi16(cast(merge.pairs));
    let halves = _mm256_set1_epi64x(cast(merge.halves));
    let pack = broadcast(&merge.pack, 0);
    let middle = broadcast(&merge.middle, 0);
    // XOR-ing bit 7 leaves it set in values only.
    let valid = _mm256_set1_epi8(-128);
    let mut rows = [(_mm256_setzero_si256(), _mm256_setzero_si256()); ROWS];
    let used = (0..8u8).filter(|h| t.kernels.rows >> h & 1 != 0);
    for (row, h) in rows.iter_mut().zip(used) {
        *row = (
            _mm256_set1_epi8((h << 4).cast_signed()),
            _mm256_xor_si256(broadcast(t.values, 16 * usize::from(h)), valid),
        );
    }

    decode_steps::<32, 28>(t, input, output, |src, out| {
        let v = load(src);
        let mut found = _mm256_setzero_si256();
        for (key, row) in rows {
            // Below 16 for this row's characters. The saturating add sets bit
            // 7 for all others, which read 0.
            let index = _mm256_adds_epu8(_mm256_xor_si256(v, key), _mm256_set1_epi8(0x70));
            found = _mm256_or_si256(found, _mm256_shuffle_epi8(row, index));
        }
        let values = _mm256_and_si256(found, _mm256_set1_epi8(0x3F));
        let halves = _mm256_madd_epi16(_mm256_maddubs_epi16(values, pairs), halves);
        let bytes = _mm256_or_si256(
            _mm256_shuffle_epi8(halves, pack),
            _mm256_shuffle_epi8(halves, middle),
        );
        store(window_mut(out, 0), _mm256_castsi256_si128(bytes));
        store(
            window_mut(out, 2 * t.bit),
            _mm256_extracti128_si256::<1>(bytes),
        );
        _mm256_movemask_epi8(found) == -1
    })
}

kernel! { "avx2" =>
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

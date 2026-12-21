//! AVX-512 VBMI kernels.
//!
//! Encode is three vector uops for 64 symbols: `vpermb` gathers each group's
//! bytes into a qword, `vpmultishiftqb` cuts out its symbols' bits, and
//! `vpermb` looks them up. Decode is one `vpermi2b` over the 128 characters,
//! giving values and validity at once, then the AVX2 merge.

use super::arch::{
    _mm512_madd_epi16, _mm512_maddubs_epi16, _mm512_maskz_permutexvar_epi8, _mm512_movepi8_mask,
    _mm512_multishift_epi64_epi8, _mm512_or_si512, _mm512_permutex2var_epi8,
    _mm512_permutexvar_epi8, _mm512_set1_epi16, _mm512_set1_epi64,
};
use super::layout::{MERGE, Merge, by_encoding};
use super::{decode_steps, encode_steps, window};
use crate::table::Table;
use cpu_dispatch::{cast, kernel, load, store};

#[cfg(test)]
mod tests;

struct Split {
    /// Each group's bytes, most significant last.
    gather: [u8; 64],
    /// The bit each symbol starts at. Those above it reach the lookup, which
    /// takes 6 bits; the table repeats the symbols of narrower ones.
    shifts: [u8; 64],
}

impl Split {
    #[allow(clippy::cast_possible_truncation)] // indices and shifts below 64
    const fn new(bit: usize, msb: bool) -> Self {
        let mut s = Self {
            gather: [0; 64],
            shifts: [0; 64],
        };
        let mut i = 0;
        while i < 64 {
            let (group, j) = (i / 8, i % 8);
            if j < bit {
                s.gather[i] = (group * bit + if msb { bit - 1 - j } else { j }) as u8;
            }
            s.shifts[i] = (bit * if msb { 7 - j } else { j }) as u8;
            i += 1;
        }
        s
    }
}

static SPLIT: [[Split; 2]; 6] = by_encoding!(Split::new);

/// [`Merge`]'s shuffles over 8 groups.
struct Pack {
    order: [u8; 64],
    middle: [u8; 64],
    /// The lanes `middle` sets.
    mask: u64,
}

impl Pack {
    #[allow(clippy::cast_possible_truncation)] // indices below 64
    const fn new(bit: usize, msb: bool) -> Self {
        let merge = Merge::new(bit, msb);
        let mut p = Self {
            order: [0; 64],
            middle: [0; 64],
            mask: 0,
        };
        let mut i = 0;
        while i < 8 * bit {
            let group = 8 * (i / bit) as u8;
            p.order[i] = group + merge.pack[i % bit];
            if merge.middle[i % bit] < 0x80 {
                p.middle[i] = group + merge.middle[i % bit];
                p.mask |= 1 << i;
            }
            i += 1;
        }
        p
    }
}

static PACK: [[Pack; 2]; 6] = by_encoding!(Pack::new);

kernel! { "avx512f", "avx512bw", "avx512vbmi" =>
    /// As [`super::encode`].
    pub(super) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
        let split = &SPLIT[t.bit - 1][usize::from(t.msb)];
        let (gather, shifts) = (load(&split.gather), load(&split.shifts));
        let symbols = load(window(t.symbols, 0));
        encode_steps::<64, 64>(t.bit, input, output, |src, out| {
            let groups = _mm512_permutexvar_epi8(gather, load(src));
            let values = _mm512_multishift_epi64_epi8(shifts, groups);
            store(out, _mm512_permutexvar_epi8(values, symbols));
        });
    }
}

kernel! { "avx512f", "avx512bw", "avx512vbmi" =>
    /// As [`super::decode`].
    pub(super) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
        let merge = &MERGE[t.bit - 1][usize::from(t.msb)];
        let pairs = _mm512_set1_epi16(cast(merge.pairs));
        let halves = _mm512_set1_epi64(cast(merge.halves));
        let layout = &PACK[t.bit - 1][usize::from(t.msb)];
        let (pack, middle) = (load(&layout.order), load(&layout.middle));
        let (low, high) = (load(window(t.values, 0)), load(window(t.values, 64)));
        decode_steps::<64, 64>(t, input, output, |src, out| {
            let v = load(src);
            let values = _mm512_permutex2var_epi8(low, v, high);
            let halves = _mm512_madd_epi16(_mm512_maddubs_epi16(values, pairs), halves);
            store(out, _mm512_or_si512(
                _mm512_permutexvar_epi8(pack, halves),
                _mm512_maskz_permutexvar_epi8(layout.mask, middle, halves),
            ));
            // Bit 7 is set in no value, and in every non-ASCII character.
            _mm512_movepi8_mask(_mm512_or_si512(values, v)) == 0
        })
    }
}

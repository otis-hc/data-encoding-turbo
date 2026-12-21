//! NEON kernels.
//!
//! Encode gives each pair of symbols a word by `tbl`, shifts both into place
//! by `ushl`, and looks the values up in one `tbl`. Decode looks characters up
//! by `tbl4` and `tbx4` over all of ASCII, then merges neighbouring values in
//! three rounds of `ushr` and `sli`, which keep only the bits below the
//! insert, so that flags above a value drop out.

use super::layout::by_encoding;
use super::layout::split::SPLIT;
use super::{decode_steps, encode_steps, window};
use crate::table::Table;
use cpu_dispatch::{kernel, load, store};

use core::arch::aarch64::{
    uint8x16_t, uint8x16x4_t, vandq_u8, vbslq_u16, vdupq_n_u8, vdupq_n_u16, veorq_u8, vminvq_u8,
    vqtbl1q_u8, vqtbl4q_u8, vqtbx4q_u8, vreinterpretq_u8_u16, vreinterpretq_u8_u64,
    vreinterpretq_u16_u8, vreinterpretq_u32_u16, vreinterpretq_u64_u32, vshlq_u16, vshrq_n_u16,
    vshrq_n_u32, vshrq_n_u64, vsliq_n_u16, vsliq_n_u32, vsliq_n_u64, vsubq_u8,
};

#[cfg(test)]
mod tests;

/// The encoder, `WIDE` for more than 16 symbols.
#[inline]
#[target_feature(enable = "neon")]
fn encode_symbols<const WIDE: bool>(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    let split = &SPLIT[t.bit - 1][usize::from(t.msb)];
    let spread = load(&split.spread);
    let (first, second) = (load(&split.first), load(&split.second));
    let mask = vdupq_n_u8((1 << t.bit) - 1);
    let symbols: uint8x16x4_t = load(window(t.symbols, 0));
    encode_steps::<16, 16>(t.bit, input, output, |src, out| {
        let pairs = vreinterpretq_u16_u8(vqtbl1q_u8(load(src), spread));
        let values = vbslq_u16(
            vdupq_n_u16(0x00FF),
            vshlq_u16(pairs, first),
            vshlq_u16(pairs, second),
        );
        let values = vandq_u8(vreinterpretq_u8_u16(values), mask);
        store(
            out,
            if WIDE {
                vqtbl4q_u8(symbols, values)
            } else {
                vqtbl1q_u8(symbols.0, values)
            },
        );
    });
}

kernel! { "neon" =>
    /// As [`super::encode`].
    pub(super) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
        if t.bit > 4 {
            encode_symbols::<true>(t, input, output);
        } else {
            encode_symbols::<false>(t, input, output);
        }
    }
}

/// Byte shuffle laying out two groups from the low bits of their qwords.
#[allow(clippy::cast_possible_truncation)] // indices below 16
const fn pack(bit: usize, msb: bool) -> [u8; 16] {
    let mut t = [0x80; 16];
    let mut i = 0;
    while i < 2 * bit {
        let (group, byte) = (i / bit, i % bit);
        t[i] = (8 * group + if msb { bit - 1 - byte } else { byte }) as u8;
        i += 1;
    }
    t
}

static PACK: [[[u8; 16]; 2]; 6] = by_encoding!(pack);

/// Merges 16 values into two groups, one a qword, `B1` being the width and
/// `B2` and `B4` twice and four times it.
#[inline]
#[target_feature(enable = "neon")]
fn merge<const B1: i32, const B2: i32, const B4: i32, const MSB: bool>(
    v: uint8x16_t,
) -> uint8x16_t {
    let v = vreinterpretq_u16_u8(v);
    let next = vshrq_n_u16::<8>(v);
    let v = vreinterpretq_u32_u16(if MSB {
        vsliq_n_u16::<B1>(next, v)
    } else {
        vsliq_n_u16::<B1>(v, next)
    });
    let next = vshrq_n_u32::<16>(v);
    let v = vreinterpretq_u64_u32(if MSB {
        vsliq_n_u32::<B2>(next, v)
    } else {
        vsliq_n_u32::<B2>(v, next)
    });
    let next = vshrq_n_u64::<32>(v);
    vreinterpretq_u8_u64(if MSB {
        vsliq_n_u64::<B4>(next, v)
    } else {
        vsliq_n_u64::<B4>(v, next)
    })
}

#[inline]
#[target_feature(enable = "neon")]
fn decode_bits<const B1: i32, const B2: i32, const B4: i32, const MSB: bool>(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) -> usize {
    let pack = load(&PACK[t.bit - 1][usize::from(MSB)]);
    // XOR-ing bit 7 leaves it set in values only.
    let table = |at| {
        let rows: uint8x16x4_t = load(window(t.values, at));
        let flip = vdupq_n_u8(0x80);
        uint8x16x4_t(
            veorq_u8(rows.0, flip),
            veorq_u8(rows.1, flip),
            veorq_u8(rows.2, flip),
            veorq_u8(rows.3, flip),
        )
    };
    let (low, high) = (table(0), table(64));
    decode_steps::<16, 16>(t, input, output, |src, out| {
        let v = load(src);
        // Characters outside a table read 0, then keep what they read.
        let found = vqtbx4q_u8(vqtbl4q_u8(low, v), high, vsubq_u8(v, vdupq_n_u8(64)));
        store(out, vqtbl1q_u8(merge::<B1, B2, B4, MSB>(found), pack));
        vminvq_u8(found) >= 0x80
    })
}

kernel! { "neon" =>
    /// As [`super::decode`].
    pub(super) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
        match (t.bit, t.msb) {
            (1, true) => decode_bits::<1, 2, 4, true>(t, input, output),
            (2, true) => decode_bits::<2, 4, 8, true>(t, input, output),
            (3, true) => decode_bits::<3, 6, 12, true>(t, input, output),
            (4, true) => decode_bits::<4, 8, 16, true>(t, input, output),
            (5, true) => decode_bits::<5, 10, 20, true>(t, input, output),
            (_, true) => decode_bits::<6, 12, 24, true>(t, input, output),
            (1, false) => decode_bits::<1, 2, 4, false>(t, input, output),
            (2, false) => decode_bits::<2, 4, 8, false>(t, input, output),
            (3, false) => decode_bits::<3, 6, 12, false>(t, input, output),
            (4, false) => decode_bits::<4, 8, 16, false>(t, input, output),
            (5, false) => decode_bits::<5, 10, 20, false>(t, input, output),
            (_, false) => decode_bits::<6, 12, 24, false>(t, input, output),
        }
    }
}

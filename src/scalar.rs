//! The portable codec, for any alphabet, width and bit order.
//!
//! It works on groups of 8 symbols, which are `BIT` bytes for every width.

use crate::table::Table;

macro_rules! dispatch {
    ($t:ident, $f:ident($($arg:expr),*)) => {
        match ($t.bit, $t.msb) {
            (1, true) => $f::<1, true>($($arg),*),
            (2, true) => $f::<2, true>($($arg),*),
            (3, true) => $f::<3, true>($($arg),*),
            (4, true) => $f::<4, true>($($arg),*),
            (5, true) => $f::<5, true>($($arg),*),
            (_, true) => $f::<6, true>($($arg),*),
            (1, false) => $f::<1, false>($($arg),*),
            (2, false) => $f::<2, false>($($arg),*),
            (3, false) => $f::<3, false>($($arg),*),
            (4, false) => $f::<4, false>($($arg),*),
            (5, false) => $f::<5, false>($($arg),*),
            (_, false) => $f::<6, false>($($arg),*),
        }
    };
}
pub(crate) use dispatch;

/// Encodes without padding; `output` has exactly the encoded length.
pub(crate) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    dispatch!(t, encode_bits(t.symbols, input, output));
}

/// Decodes symbols only; `output` has exactly the decoded length.
///
/// Fails with the position of the first other character, the blocks before it
/// decoded.
pub(crate) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<(), usize> {
    dispatch!(t, decode_bits(t.values, input, output))
}

/// How far symbol `i` of a group is from bit 0.
const fn symbol_shift<const BIT: usize, const MSB: bool>(i: usize) -> usize {
    BIT * if MSB { 7 - i } else { i }
}

/// As [`symbol_shift`], for byte `i`.
const fn byte_shift<const BIT: usize, const MSB: bool>(i: usize) -> usize {
    8 * if MSB { BIT - 1 - i } else { i }
}

const fn low_byte(group: u64) -> u8 {
    group.to_le_bytes()[0]
}

#[inline]
fn encode_group<const BIT: usize, const MSB: bool>(
    symbols: &[u8; 256],
    input: &[u8; BIT],
) -> [u8; 8] {
    let mut group = 0;
    for (i, &byte) in input.iter().enumerate() {
        group |= u64::from(byte) << byte_shift::<BIT, MSB>(i);
    }
    // The symbols repeat, so the bits above an index don't matter.
    core::array::from_fn(|i| symbols[usize::from(low_byte(group >> symbol_shift::<BIT, MSB>(i)))])
}

/// As [`encode`].
#[inline]
pub(crate) fn encode_bits<const BIT: usize, const MSB: bool>(
    symbols: &[u8; 256],
    input: &[u8],
    output: &mut [u8],
) {
    let (groups, rest) = input.as_chunks::<BIT>();
    let (outputs, last) = output.as_chunks_mut::<8>();
    for (group, output) in groups.iter().zip(outputs) {
        *output = encode_group::<BIT, MSB>(symbols, group);
    }
    // Byte by byte: a `memcpy` of a few bytes costs more than the rest.
    let mut group = 0;
    for (i, &byte) in rest.iter().enumerate() {
        group |= u64::from(byte) << byte_shift::<BIT, MSB>(i);
    }
    for (i, symbol) in last.iter_mut().enumerate() {
        *symbol = symbols[usize::from(low_byte(group >> symbol_shift::<BIT, MSB>(i)))];
    }
}

/// Merges up to 8 symbols' values. Also returns all of them OR-ed, 64 or more
/// if any is invalid; the bits before that one's are right either way.
#[inline]
fn merge<const BIT: usize, const MSB: bool>(values: &[u8; 256], symbols: &[u8]) -> (u64, u8) {
    let (mut group, mut all) = (0, 0);
    for (i, &c) in symbols.iter().enumerate() {
        let value = values[usize::from(c)];
        all |= value;
        group |= u64::from(value & 0x3F) << symbol_shift::<BIT, MSB>(i);
    }
    (group, all)
}

/// As [`decode`].
#[inline]
pub(crate) fn decode_bits<const BIT: usize, const MSB: bool>(
    values: &[u8; 256],
    input: &[u8],
    output: &mut [u8],
) -> Result<(), usize> {
    let first_invalid = |from: usize| {
        let valid = |&&c: &&u8| values[usize::from(c)] < 64;
        from + input[from..].iter().take_while(valid).count()
    };
    let (groups, rest) = input.as_chunks::<8>();
    let (outputs, last) = output.as_chunks_mut::<BIT>();
    for (i, (symbols, output)) in groups.iter().zip(outputs).enumerate() {
        let (group, all) = merge::<BIT, MSB>(values, symbols);
        *output = core::array::from_fn(|i| low_byte(group >> byte_shift::<BIT, MSB>(i)));
        if all >= 64 {
            return Err(first_invalid(8 * i));
        }
    }
    let (group, all) = merge::<BIT, MSB>(values, rest);
    for (i, byte) in last.iter_mut().enumerate() {
        *byte = low_byte(group >> byte_shift::<BIT, MSB>(i));
    }
    if all < 64 {
        Ok(())
    } else {
        Err(first_invalid(input.len() - rest.len()))
    }
}

//! One pass over an input too short for any other kernel to make up for its
//! setup, with the width and bit order constant all through.
//!
//! Anything off, such as an invalid character or a buffer of the wrong
//! length, is left to the general path to report.

use crate::codec::trailing_bits_ok;
use crate::scalar::{decode_bits, dispatch, encode_bits};
use crate::table::{PADDING, Table, block_symbols};

/// Encodes without wrapping, or returns `false`.
#[inline]
pub(crate) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> bool {
    // No encoding is shorter than its input.
    input.len() <= output.len()
        && output.len() < 32
        && dispatch!(t, encode_padded(t, input, output))
}

/// Decodes an input with nothing to ignore, returning the length written.
#[inline]
pub(crate) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Option<usize> {
    // `hex-turbo` is the quickest to set up.
    let hex = t.bit == 4 && t.kernels.decode.is_some();
    if input.len() >= if hex { 32 } else { 64 } {
        return None;
    }
    dispatch!(t, decode_padded(t, input, output))
}

fn encode_padded<const BIT: usize, const MSB: bool>(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) -> bool {
    let Some((symbols, padding)) = output.split_at_mut_checked((8 * input.len()).div_ceil(BIT))
    else {
        return false;
    };
    let len = symbols.len();
    let padded = t
        .padding
        .map_or(len, |_| len.next_multiple_of(block_symbols(BIT)));
    if padding.len() != padded - len {
        return false;
    }
    encode_bits::<BIT, MSB>(t.symbols, input, symbols);
    if let Some(character) = t.padding {
        for c in padding {
            *c = character;
        }
    }
    true
}

fn decode_padded<const BIT: usize, const MSB: bool>(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) -> Option<usize> {
    let unused = input.len() * BIT % 8;
    if output.len() != input.len() * BIT / 8 || unused >= if t.padding.is_some() { 1 } else { BIT }
    {
        return None;
    }
    let mut symbols = input;
    if t.padding.is_some() {
        // A block of nothing but padding keeps one, for decoding to reject.
        while let [rest @ .., last] = symbols
            && t.value(*last) == PADDING
            && input.len() - rest.len() < block_symbols(BIT)
        {
            symbols = rest;
        }
        if symbols.len() * BIT % 8 >= BIT {
            return None;
        }
    }
    let output = &mut output[..symbols.len() * BIT / 8];
    decode_bits::<BIT, MSB>(t.values, symbols, output).ok()?;
    trailing_bits_ok(t, symbols).then_some(output.len())
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use crate::{BASE32_DNSCURVE, BASE64, HEXLOWER};
    use rand::RngExt;
    use std::vec;

    #[test]
    fn declines_buffers_of_the_wrong_length() {
        for encoding in [BASE64, BASE32_DNSCURVE, HEXLOWER] {
            let t = encoding.table();
            for len in 0..=12 {
                let mut input = vec![0; len];
                rand::rng().fill(&mut input[..]);
                let text = encoding.encode(&input);
                let decoded = encoding.decode_len(text.len()).unwrap();
                for buffer in 0..32 {
                    let mut output = vec![0; buffer];
                    let encoded = super::encode(&t, &input, &mut output);
                    assert_eq!(encoded, buffer == text.len());
                    let written = super::decode(&t, text.as_bytes(), &mut output);
                    assert_eq!(written, (buffer == decoded).then_some(len));
                }
            }
        }
    }
}

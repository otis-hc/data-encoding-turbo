//! Padding, line wrapping and ignored characters, over kernels that only know
//! symbols.
//!
//! A block is the smallest group of symbols holding whole bytes.

use crate::error::{DecodeError, DecodeKind, DecodePartial};
use crate::table::{IGNORE, PADDING, Table, block_bytes, block_symbols, divide};
use crate::{scalar, short, simd};

/// Lines encoded at a time, few enough to stay in the L1 cache.
const WRAP_LINES: usize = 64;

/// Symbols gathered at a time from input with ignored characters.
const GATHER: usize = 1024;

/// The line length to expect of an encoding that doesn't wrap.
const LINE: usize = 64;

#[inline]
const fn unpadded_len(t: &Table<'_>, len: usize) -> usize {
    divide(8 * len + t.bit - 1, t.bit)
}

#[inline]
const fn unwrapped_len(t: &Table<'_>, len: usize) -> usize {
    if t.padding.is_some() {
        let block = block_bytes(t.bit);
        divide(len + block - 1, block) * block_symbols(t.bit)
    } else {
        unpadded_len(t, len)
    }
}

#[inline]
pub(crate) const fn encoded_len(t: &Table<'_>, len: usize) -> usize {
    let len = unwrapped_len(t, len);
    match t.wrap {
        Some((width, separator)) => {
            // One line needs no division, slower than all else in a short call.
            let lines = if len <= width {
                (len > 0) as usize
            } else {
                len.div_ceil(width)
            };
            len + lines * separator.len()
        }
        None => len,
    }
}

/// Encodes `input`; `output` has exactly the encoded length.
#[inline]
pub(crate) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    match t.wrap {
        Some((width, separator)) => encode_wrapped(t, width, separator, input, output),
        None => encode_unwrapped(t, input, output),
    }
}

fn encode_wrapped(t: &Table<'_>, width: usize, separator: &[u8], input: &[u8], output: &mut [u8]) {
    if output.len() <= width + separator.len() {
        if !input.is_empty() {
            let (line, end) = output.split_at_mut(output.len() - separator.len());
            if !short::encode(t, input, line) {
                encode_unwrapped(t, input, line);
            }
            end.copy_from_slice(separator);
        }
        return;
    }
    let bytes = WRAP_LINES * width * t.bit / 8;
    let characters = WRAP_LINES * (width + separator.len());
    for (input, output) in input.chunks(bytes).zip(output.chunks_mut(characters)) {
        // Encode to the end of `output`, then move each line up to its place:
        // no line overwrites one still to move.
        let mut from = output.len() - unwrapped_len(t, input.len());
        encode_unwrapped(t, input, &mut output[from..]);
        let mut to = 0;
        while from < output.len() {
            let len = width.min(output.len() - from);
            output.copy_within(from..from + len, to);
            from += len;
            to += len;
            output[to..to + separator.len()].copy_from_slice(separator);
            to += separator.len();
        }
    }
}

fn encode_unwrapped(t: &Table<'_>, input: &[u8], output: &mut [u8]) {
    let (symbols, padding) = output.split_at_mut(unpadded_len(t, input.len()));
    if let Some(standard) = t.kernels.encode {
        standard.encode(input, symbols);
    } else if !simd::encode(t, input, symbols) {
        scalar::encode(t, input, symbols);
    }
    if let Some(character) = t.padding {
        padding.fill(character);
    }
}

/// The longest valid length up to `len`, and what it decodes to, at most.
#[inline]
pub(crate) const fn decoded_len(t: &Table<'_>, len: usize) -> (usize, usize) {
    // Per 8 symbols, as `len * bit` could overflow.
    let unused = len % 8 * t.bit % 8;
    let valid = if t.padding.is_some() {
        len & !(block_symbols(t.bit) - 1)
    } else if unused < t.bit {
        len
    } else {
        len - divide(unused, t.bit)
    };
    (valid, valid / 8 * t.bit + valid % 8 * t.bit / 8)
}

/// Decodes `input`; `output` has exactly the length [`decoded_len`] gives, and
/// `input` one it accepts unless characters are ignored.
#[inline]
pub(crate) fn decode(
    t: &Table<'_>,
    input: &[u8],
    output: &mut [u8],
) -> Result<usize, DecodePartial> {
    if t.ignores {
        decode_ignoring(t, input, output)
    } else {
        decode_plain(t, input, output)
    }
}

#[inline]
fn decode_plain(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
    if t.padding.is_some() {
        decode_padded(t, input, output)
    } else {
        decode_unpadded(t, input, output)
    }
}

/// Decodes symbols only, failing with the position of the first other
/// character, the blocks before it decoded.
#[inline]
fn decode_symbols(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<(), usize> {
    if let Some(standard) = t.kernels.decode {
        // Whole groups only: `base64-turbo` wants spare output for a partial
        // one, and all three check its trailing bits.
        let groups = input.len() / 8;
        let (input, rest) = input.split_at(8 * groups);
        let (output, last) = output.split_at_mut(t.bit * groups);
        if standard.decode(input, output) {
            return scalar::decode(t, rest, last).map_err(|at| input.len() + at);
        }
    }
    locate_symbols(t, input, output)
}

/// As [`decode_symbols`], by the kernels that stop where they fail.
#[inline]
fn locate_symbols(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<(), usize> {
    let done = simd::decode(t, input, output);
    if done == input.len() {
        return Ok(());
    }
    // Vector steps are whole groups of 8 symbols.
    scalar::decode(t, &input[done..], &mut output[done / 8 * t.bit..]).map_err(|at| done + at)
}

/// Whether the bits of the last symbol past the last whole byte are fine.
#[inline]
pub(crate) fn trailing_bits_ok(t: &Table<'_>, symbols: &[u8]) -> bool {
    let unused = symbols.len() % 8 * t.bit % 8;
    let Some(&last) = symbols
        .last()
        .filter(|_| t.check_trailing_bits && unused != 0)
    else {
        return true;
    };
    let low = (1 << unused) - 1;
    let mask = if t.msb { low } else { low << (t.bit - unused) };
    t.value(last) & mask == 0
}

fn decode_unpadded(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
    let fail = |position, kind| {
        let blocks = divide(position, block_symbols(t.bit));
        DecodePartial {
            read: blocks * block_symbols(t.bit),
            written: blocks * block_bytes(t.bit),
            error: DecodeError { position, kind },
        }
    };
    decode_symbols(t, input, output).map_err(|at| fail(at, DecodeKind::Symbol))?;
    if !trailing_bits_ok(t, input) {
        return Err(fail(input.len() - 1, DecodeKind::Trailing));
    }
    Ok(output.len())
}

/// The symbols before a block's padding, if their number is valid; else how
/// many there are.
#[inline]
fn strip_padding<'a>(t: &Table<'_>, block: &'a [u8]) -> Result<&'a [u8], usize> {
    let is_padding = |&&c: &&u8| t.value(c) == PADDING;
    let len = block.len() - block.iter().rev().take_while(is_padding).count();
    if len > 0 && len * t.bit % 8 < t.bit {
        Ok(&block[..len])
    } else {
        Err(len)
    }
}

/// Decodes one block, the last one maybe partial. Fails with a position in it.
fn decode_block(
    t: &Table<'_>,
    block: &[u8],
    output: &mut [u8],
) -> Result<usize, (usize, DecodeKind)> {
    let (valid, _) = decoded_len(t, block.len());
    if valid != block.len() {
        return Err((valid, DecodeKind::Length));
    }
    let symbols = if t.padding.is_some() && !block.is_empty() {
        strip_padding(t, block).map_err(|at| (at, DecodeKind::Padding))?
    } else {
        block
    };
    let written = symbols.len() * t.bit / 8;
    scalar::decode(t, symbols, &mut output[..written]).map_err(|at| (at, DecodeKind::Symbol))?;
    if !trailing_bits_ok(t, symbols) {
        return Err((symbols.len() - 1, DecodeKind::Trailing));
    }
    Ok(written)
}

/// Decodes whole blocks, any of which may be padded: the input may be several
/// encodings, one after the other.
fn decode_padded(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
    let (block_symbols, block_bytes) = (block_symbols(t.bit), block_bytes(t.bit));
    let Some(last) = input.len().checked_sub(block_symbols) else {
        return Ok(0);
    };
    let (mut read, mut written) = (0, 0);
    if let Ok(symbols) = strip_padding(t, &input[last..]) {
        let symbols = &input[..last + symbols.len()];
        let len = symbols.len() / 8 * t.bit + symbols.len() % 8 * t.bit / 8;
        match decode_symbols(t, symbols, &mut output[..len]) {
            Ok(()) if trailing_bits_ok(t, symbols) => return Ok(len),
            Ok(()) => read = last,
            Err(at) => read = divide(at, block_symbols) * block_symbols,
        }
        written = divide(read, block_symbols) * block_bytes;
    }

    // Padding inside, or an error: a block at a time where symbols end.
    while read < input.len() {
        let block = &input[read..read + block_symbols];
        let len =
            decode_block(t, block, &mut output[written..]).map_err(|(at, kind)| DecodePartial {
                read,
                written,
                error: DecodeError {
                    position: read + at,
                    kind,
                },
            })?;
        read += block_symbols;
        written += len;

        let rest = &input[read..];
        let len = divide(rest.len(), block_symbols) * block_bytes;
        let blocks = match locate_symbols(t, rest, &mut output[written..written + len]) {
            Ok(()) => divide(rest.len(), block_symbols),
            Err(at) => divide(at, block_symbols),
        };
        read += blocks * block_symbols;
        written += blocks * block_bytes;
    }
    Ok(written)
}

/// Decodes past ignored characters: a single line in place, else by gathering
/// the others in a buffer.
fn decode_ignoring(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
    let ignored = |&&c: &&u8| t.value(c) == IGNORE;
    let end = input.len() - input.iter().rev().take_while(ignored).count();
    let line = t.wrap.map_or(LINE, |(width, _)| width);
    if end <= line {
        let (valid, decoded) = decoded_len(t, end);
        let (symbols, output) = (&input[..end], &mut output[..decoded]);
        if let Some(written) = short::decode(t, symbols, output) {
            return Ok(written);
        }
        if valid == end
            && let Ok(written) = decode_plain(t, symbols, output)
        {
            return Ok(written);
        }
    }
    decode_lines(t, input, end, line, output)
}

/// As [`decode_ignoring`], for lines of any number and length. All past `end`
/// is ignored.
fn decode_lines(
    t: &Table<'_>,
    input: &[u8],
    end: usize,
    mut line: usize,
    output: &mut [u8],
) -> Result<usize, DecodePartial> {
    let symbols = &input[..end];
    let mut buffer = [0; GATHER];
    let (mut read, mut written) = (0, 0);
    while read < end {
        let output_left = &mut output[written..];
        // The line length expected is wrong if any line is shorter.
        let (next, len) =
            match decode_gathered(t, symbols, read, output_left, &mut buffer, &mut line) {
                Some(done) => done,
                None => match decode_gathered(t, symbols, read, output_left, &mut buffer, &mut 0) {
                    Some(done) => done,
                    None => return decode_ignoring_blocks(t, input, read, output, written),
                },
            };
        read = next;
        written += len;
    }
    Ok(written)
}

/// Decodes up to [`GATHER`] symbols and padding from `input[read..]`. Returns
/// where the next ones start and the bytes written, or `None` on any error.
fn decode_gathered(
    t: &Table<'_>,
    input: &[u8],
    read: usize,
    output: &mut [u8],
    buffer: &mut [u8; GATHER],
    line: &mut usize,
) -> Option<(usize, usize)> {
    let (len, next) = gather(t, input, read, buffer, line);
    let (valid, decoded) = decoded_len(t, len);
    if valid != len {
        return None;
    }
    let written = decode_plain(t, &buffer[..len], &mut output[..decoded]).ok()?;
    Some((next, written))
}

/// Copies characters that aren't ignored from `input[read..]` until `buffer`
/// is full or the input ends. Returns how many, and where the rest starts.
///
/// A line is taken to be as long as `line`, that of an earlier one, if an
/// ignored character follows there or the input ends before. An ignored character inside it is copied
/// too, for decoding to reject.
fn gather(
    t: &Table<'_>,
    input: &[u8],
    mut read: usize,
    buffer: &mut [u8; GATHER],
    line: &mut usize,
) -> (usize, usize) {
    let ignored = |&c: &u8| t.value(c) == IGNORE;
    let mut len = 0;
    while read < input.len() && len < GATHER {
        let rest = &input[read..];
        let room = rest.len().min(GATHER - len);
        let take = if *line > 0 && rest.get(*line).is_none_or(ignored) {
            room.min(*line)
        } else {
            let end = rest[..room].iter().position(ignored);
            if let Some(end) = end
                && (read == 0 || ignored(&input[read - 1]))
            {
                *line = end;
            }
            end.unwrap_or(room)
        };
        buffer[len..len + take].copy_from_slice(&rest[..take]);
        len += take;
        read += take;
        if len < GATHER {
            read += input[read..].iter().take_while(|c| ignored(c)).count();
        }
    }
    (len, read)
}

/// Decodes from `input[read..]` a block at a time, for its exact error.
fn decode_ignoring_blocks(
    t: &Table<'_>,
    input: &[u8],
    mut read: usize,
    output: &mut [u8],
    mut written: usize,
) -> Result<usize, DecodePartial> {
    let skip_ignored = |at: usize| {
        let ignored = |&&c: &&u8| t.value(c) == IGNORE;
        at + input[at..].iter().take_while(ignored).count()
    };
    let block_symbols = block_symbols(t.bit);
    while read < input.len() {
        let rest = &input[read..];
        if rest.len() < block_symbols {
            // Less than a block with no character to ignore decodes up to its
            // longest valid length, and what follows is the error.
            let (valid, len) = decoded_len(t, rest.len());
            let last = &mut output[written..written + len];
            if decode_unpadded(t, &rest[..valid], last).is_ok() {
                read += valid;
                written += len;
                break;
            }
        }
        let mut block = [0; 8];
        let mut positions = [0; 8];
        let mut len = 0;
        let mut next = skip_ignored(read);
        while len < block_symbols && next < input.len() {
            block[len] = input[next];
            positions[len] = next;
            len += 1;
            next += 1;
            if len < block_symbols {
                next = skip_ignored(next);
            }
        }
        written +=
            decode_block(t, &block[..len], &mut output[written..]).map_err(|(at, kind)| {
                DecodePartial {
                    read,
                    written,
                    error: DecodeError {
                        position: positions[at],
                        kind,
                    },
                }
            })?;
        read = next;
    }
    read = skip_ignored(read);
    if read == input.len() {
        return Ok(written);
    }
    Err(DecodePartial {
        read,
        written,
        error: DecodeError {
            position: read,
            kind: DecodeKind::Length,
        },
    })
}

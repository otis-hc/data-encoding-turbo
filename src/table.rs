//! The byte form of an encoding, and the checks that build one.
//!
//! `data-encoding-macro` expands to these bytes, so the layout is
//! `data-encoding`'s:
//!
//! | Bytes | Content |
//! |-------|---------|
//! | 0..256 | the symbols, repeated |
//! | 256..512 | character -> value, or one of [`INVALID`], [`IGNORE`], [`PADDING`] |
//! | 512 | the padding character, or [`INVALID`] |
//! | 513 | bits per symbol, [`MSB`], [`CHECK_TRAILING_BITS`] |
//! | 514 | wrap width, 0 for none; present if any character is ignored |
//! | 515.. | wrap separator |

use crate::standard::Standard;

pub(crate) const INVALID: u8 = 128;
pub(crate) const IGNORE: u8 = 129;
pub(crate) const PADDING: u8 = 130;

const MSB: u8 = 0x08;
const CHECK_TRAILING_BITS: u8 = 0x10;

/// Bytes every table has.
pub(crate) const HEADER: usize = 514;

/// Why a [`Definition`] is rejected.
#[cfg_attr(not(feature = "alloc"), expect(dead_code, reason = "only displayed"))]
#[derive(Debug, Clone, Copy)]
pub(crate) enum DefinitionError {
    BadSize,
    NotAscii,
    Duplicate(u8),
    ExtraPadding,
    WrapLength,
    WrapWidth(usize),
    FromTo,
    Undefined(u8),
}

/// A `Specification` by reference, so that the constants need no allocator.
#[derive(Clone, Copy)]
pub(crate) struct Definition<'a> {
    pub symbols: &'a [u8],
    pub msb: bool,
    pub check_trailing_bits: bool,
    pub padding: Option<char>,
    pub ignore: &'a [u8],
    pub width: usize,
    pub separator: &'a [u8],
    pub from: &'a [u8],
    pub to: &'a [u8],
}

/// `n / by`, for a width or block: a multiplication or a shift, where a
/// division takes longer than all else in a short call.
#[inline]
pub(crate) const fn divide(n: usize, by: usize) -> usize {
    match by {
        1 => n,
        2 => n / 2,
        3 => n / 3,
        4 => n / 4,
        5 => n / 5,
        6 => n / 6,
        _ => n / 8,
    }
}

/// Symbols in the smallest group holding whole bytes.
pub(crate) const fn block_symbols(bit: usize) -> usize {
    match bit {
        2 | 6 => 4,
        4 => 2,
        _ => 8,
    }
}

/// Bytes in that group.
pub(crate) const fn block_bytes(bit: usize) -> usize {
    match bit {
        3 | 6 => 3,
        5 => 5,
        _ => 1,
    }
}

const fn define(values: &mut [u8; 256], character: u8, value: u8) -> Result<(), DefinitionError> {
    if !character.is_ascii() {
        return Err(DefinitionError::NotAscii);
    }
    let old = values[character as usize];
    if old != INVALID && old != value {
        return Err(DefinitionError::Duplicate(character));
    }
    values[character as usize] = value;
    Ok(())
}

const fn define_all(
    values: &mut [u8; 256],
    characters: &[u8],
    value: u8,
) -> Result<(), DefinitionError> {
    let mut i = 0;
    while i < characters.len() {
        if let Err(e) = define(values, characters[i], value) {
            return Err(e);
        }
        i += 1;
    }
    Ok(())
}

impl Definition<'_> {
    pub(crate) const fn wraps(&self) -> bool {
        self.width != 0 && !self.separator.is_empty()
    }

    /// Checks the definition and builds the first [`HEADER`] bytes.
    #[allow(clippy::cast_possible_truncation)] // values below 64, ASCII padding
    pub(crate) const fn header(&self) -> Result<[u8; HEADER], DefinitionError> {
        let bit = match self.symbols.len() {
            2 => 1,
            4 => 2,
            8 => 3,
            16 => 4,
            32 => 5,
            64 => 6,
            _ => return Err(DefinitionError::BadSize),
        };
        let mut values = [INVALID; 256];
        let mut i = 0;
        while i < self.symbols.len() {
            if let Err(e) = define(&mut values, self.symbols[i], i as u8) {
                return Err(e);
            }
            i += 1;
        }
        if let Some(padding) = self.padding {
            if 8 % bit == 0 {
                return Err(DefinitionError::ExtraPadding);
            }
            if !padding.is_ascii() {
                return Err(DefinitionError::NotAscii);
            }
            if let Err(e) = define(&mut values, padding as u8, PADDING) {
                return Err(e);
            }
        }
        if let Err(e) = define_all(&mut values, self.ignore, IGNORE) {
            return Err(e);
        }
        if self.wraps() {
            if self.width > 255 || self.separator.len() > 255 {
                return Err(DefinitionError::WrapLength);
            }
            if !self.width.is_multiple_of(block_symbols(bit)) {
                return Err(DefinitionError::WrapWidth(block_symbols(bit)));
            }
            if let Err(e) = define_all(&mut values, self.separator, IGNORE) {
                return Err(e);
            }
        }
        if self.from.len() != self.to.len() {
            return Err(DefinitionError::FromTo);
        }
        let mut i = 0;
        while i < self.from.len() {
            if !self.to[i].is_ascii() {
                return Err(DefinitionError::NotAscii);
            }
            let value = values[self.to[i] as usize];
            if value == INVALID {
                return Err(DefinitionError::Undefined(self.to[i]));
            }
            if let Err(e) = define(&mut values, self.from[i], value) {
                return Err(e);
            }
            i += 1;
        }

        let mut header = [0; HEADER];
        let mut i = 0;
        while i < 256 {
            header[i] = self.symbols[i % self.symbols.len()];
            header[256 + i] = values[i];
            i += 1;
        }
        header[512] = match self.padding {
            Some(padding) => padding as u8,
            None => INVALID,
        };
        header[513] = bit as u8
            | if self.msb { MSB } else { 0 }
            | if self.check_trailing_bits || 8 % bit == 0 {
                CHECK_TRAILING_BITS
            } else {
                0
            };
        Ok(header)
    }

    /// The whole table of a valid definition, `N` being its length.
    #[allow(clippy::cast_possible_truncation)] // checked by `header`
    pub(crate) const fn table<const N: usize>(&self) -> [u8; N] {
        let Ok(header) = self.header() else {
            unreachable!()
        };
        let mut table = [0; N];
        let mut i = 0;
        while i < N {
            table[i] = match i {
                0..HEADER => header[i],
                HEADER => self.width as u8,
                _ => self.separator[i - HEADER - 1],
            };
            i += 1;
        }
        table
    }
}

/// What picks an encoding's kernels, derived from its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kernels {
    /// Bit `h` is set if any symbol decodes from a character `h << 4 | _`.
    pub rows: u8,
    pub encode: Option<Standard>,
    pub decode: Option<Standard>,
}

impl Kernels {
    pub(crate) const fn new(table: &[u8]) -> Self {
        let mut rows = 0;
        let mut characters = 0;
        let mut c = 0;
        while c < 128 {
            if table[256 + c] < 64 {
                rows |= 1 << (c >> 4);
                characters += 1;
            }
            c += 1;
        }
        let standard = if table[513] & MSB == 0 {
            None
        } else {
            Standard::find(table, 1 << (table[513] & 7))
        };
        let decode = match standard {
            Some(s) if table[513] & CHECK_TRAILING_BITS != 0 => s.decoder(table, characters),
            _ => None,
        };
        Self {
            rows,
            encode: standard,
            decode,
        }
    }
}

/// A parsed table.
#[derive(Clone, Copy)]
pub(crate) struct Table<'a> {
    pub symbols: &'a [u8; 256],
    pub values: &'a [u8; 256],
    /// Bits per symbol, 1 to 6.
    pub bit: usize,
    pub msb: bool,
    pub check_trailing_bits: bool,
    pub padding: Option<u8>,
    /// Whether decoding ignores any character.
    pub ignores: bool,
    /// Line width and separator.
    pub wrap: Option<(usize, &'a [u8])>,
    pub kernels: Kernels,
}

impl<'a> Table<'a> {
    #[inline]
    pub(crate) fn new(bytes: &'a [u8], kernels: Kernels) -> Self {
        let Some((symbols, rest)) = bytes.split_first_chunk::<256>() else {
            unreachable!()
        };
        let Some((values, rest)) = rest.split_first_chunk::<256>() else {
            unreachable!()
        };
        let (padding, flags) = (rest[0], rest[1]);
        Self {
            symbols,
            values,
            bit: usize::from(flags & 7),
            msb: flags & MSB != 0,
            check_trailing_bits: flags & CHECK_TRAILING_BITS != 0,
            padding: padding.is_ascii().then_some(padding),
            ignores: rest.len() > 2,
            wrap: match &rest[2..] {
                [width, separator @ ..] if !separator.is_empty() => {
                    Some((usize::from(*width), separator))
                }
                _ => None,
            },
            kernels,
        }
    }

    pub(crate) const fn value(&self, character: u8) -> u8 {
        self.values[character as usize]
    }
}

//! [`Encoding`], the public face of the codec.

use crate::error::{DecodeError, DecodeKind, DecodePartial};
use crate::stream::Display;
#[cfg(feature = "alloc")]
use crate::stream::Encoder;
use crate::table::{IGNORE, INVALID, Kernels, PADDING, Table, block_bytes, block_symbols};
#[cfg(feature = "alloc")]
use crate::{BitOrder, Specification};
use crate::{codec, short};
#[cfg(feature = "alloc")]
use alloc::{borrow::Cow, string::String, vec, vec::Vec};
use core::fmt;

#[doc(hidden)]
#[cfg(feature = "alloc")]
pub type InternalEncoding = Cow<'static, [u8]>;

#[doc(hidden)]
#[cfg(not(feature = "alloc"))]
pub type InternalEncoding = &'static [u8];

/// What a character means to an [`Encoding`] when decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Character {
    /// A symbol.
    Symbol {
        /// Its value, below the encoding's base.
        value: usize,
    },
    /// Padding.
    Padding,
    /// Skipped.
    Ignored,
    /// Rejected.
    Invalid,
}

impl Character {
    /// The symbol's value, if it is one.
    #[must_use]
    pub const fn is_symbol(self) -> Option<usize> {
        match self {
            Self::Symbol { value } => Some(value),
            _ => None,
        }
    }

    /// Whether it is padding.
    #[must_use]
    pub const fn is_padding(self) -> bool {
        matches!(self, Self::Padding)
    }

    /// Whether it is ignored.
    #[must_use]
    pub const fn is_ignored(self) -> bool {
        matches!(self, Self::Ignored)
    }

    /// Whether it is invalid.
    #[must_use]
    pub const fn is_invalid(self) -> bool {
        matches!(self, Self::Invalid)
    }
}

/// An encoding in base 2, 4, 8, 16, 32 or 64.
///
/// Use a [predefined one](crate#constants), or build one from a
#[cfg_attr(feature = "alloc", doc = "[`Specification`].")]
#[cfg_attr(not(feature = "alloc"), doc = "`Specification`.")]
#[derive(Clone, PartialEq, Eq)]
pub struct Encoding {
    table: InternalEncoding,
    kernels: Kernels,
}

/// As `data-encoding` prints it.
impl fmt::Debug for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Encoding").field(&self.table).finish()
    }
}

/// Encoded output is ASCII.
#[inline]
pub(crate) fn as_str(output: &[u8]) -> &str {
    let Ok(output) = core::str::from_utf8(output) else {
        unreachable!()
    };
    output
}

#[inline]
fn encoded_len(t: &Table<'_>, len: usize) -> usize {
    assert!(len <= usize::MAX / 512, "input too long");
    codec::encoded_len(t, len)
}

#[inline]
fn decoded_len(t: &Table<'_>, len: usize) -> Result<usize, DecodeError> {
    assert!(len <= usize::MAX / 8, "input too long");
    let (valid, decoded) = codec::decoded_len(t, len);
    if valid != len && !t.ignores {
        return Err(DecodeError {
            position: valid,
            kind: DecodeKind::Length,
        });
    }
    Ok(decoded)
}

impl Encoding {
    #[inline]
    pub(crate) fn table(&self) -> Table<'_> {
        Table::new(self.internal_implementation(), self.kernels)
    }

    #[cfg(feature = "alloc")]
    pub(crate) fn from_table(table: InternalEncoding) -> Self {
        let kernels = Kernels::new(&table);
        Self { table, kernels }
    }

    /// The exact encoded length of `len` bytes.
    ///
    /// # Panics
    ///
    /// If `len` is over `usize::MAX / 512`.
    #[must_use]
    pub fn encode_len(&self, len: usize) -> usize {
        encoded_len(&self.table(), len)
    }

    /// How many bytes to split an input by, or multiples of it, so that the
    /// encoded parts concatenate to the encoded whole.
    ///
    /// ```
    /// use data_encoding_turbo::{BASE64, BASE64_MIME};
    /// assert_eq!(BASE64.encode_align(), 3);
    /// assert_eq!(BASE64_MIME.encode_align(), 57); // one line
    /// ```
    #[must_use]
    pub fn encode_align(&self) -> usize {
        let t = self.table();
        match t.wrap {
            Some((width, _)) => width * t.bit / 8,
            None => block_bytes(t.bit),
        }
    }

    /// Encodes `input` into `output`.
    ///
    /// ```
    /// use data_encoding_turbo::BASE64;
    ///
    /// let mut buffer = [0; 64];
    /// let output = &mut buffer[..BASE64.encode_len(5)];
    /// BASE64.encode_mut(b"Hello", output);
    /// assert_eq!(output, b"SGVsbG8=");
    /// ```
    ///
    /// # Panics
    ///
    /// Unless `output` is exactly [`encode_len`](Self::encode_len) long.
    pub fn encode_mut(&self, input: &[u8], output: &mut [u8]) {
        let t = self.table();
        if t.wrap.is_none() && short::encode(&t, input, output) {
            return;
        }
        assert_eq!(
            output.len(),
            encoded_len(&t, input.len()),
            "output length is not the encoded length"
        );
        codec::encode(&t, input, output);
    }

    /// [`encode_mut`](Self::encode_mut), returning `output` as a string.
    ///
    /// # Panics
    ///
    /// Unless `output` is exactly [`encode_len`](Self::encode_len) long.
    pub fn encode_mut_str<'a>(&self, input: &[u8], output: &'a mut [u8]) -> &'a str {
        self.encode_mut(input, output);
        as_str(output)
    }

    /// Appends the encoding of `input` to `output`.
    ///
    /// To encode one input in several calls, see
    /// [`new_encoder`](Self::new_encoder).
    #[cfg(feature = "alloc")]
    pub fn encode_append(&self, input: &[u8], output: &mut String) {
        output.reserve(self.encode_len(input.len()));
        // Writing to a string can't fail.
        let _ = self.encode_write(input, output);
    }

    /// An encoder appending to `output`, for an input in fragments.
    #[cfg(feature = "alloc")]
    pub const fn new_encoder<'a>(&'a self, output: &'a mut String) -> Encoder<'a> {
        Encoder::new(self, output)
    }

    /// Writes the encoding of `input` to `output`, through a buffer of 1024
    /// bytes on the stack.
    ///
    /// # Errors
    ///
    /// If writing to `output` fails.
    pub fn encode_write(&self, input: &[u8], output: &mut impl fmt::Write) -> fmt::Result {
        self.encode_write_buffer(input, output, &mut [0; 1024])
    }

    /// Writes the encoding of `input` to `output`, through `buffer`.
    ///
    /// # Errors
    ///
    /// If writing to `output` fails.
    ///
    /// # Panics
    ///
    /// If `buffer` is shorter than 510 bytes, the longest line and separator.
    pub fn encode_write_buffer(
        &self,
        input: &[u8],
        output: &mut impl fmt::Write,
        buffer: &mut [u8],
    ) -> fmt::Result {
        assert!(buffer.len() >= 510, "buffer shorter than 510 bytes");
        let t = self.table();
        let characters = match t.wrap {
            Some((width, separator)) => width + separator.len(),
            None => block_symbols(t.bit),
        };
        for input in input.chunks(buffer.len() / characters * self.encode_align()) {
            let len = self.encode_len(input.len());
            output.write_str(self.encode_mut_str(input, &mut buffer[..len]))?;
        }
        Ok(())
    }

    /// Displays the encoding of `input`, without allocating.
    ///
    /// ```
    /// use data_encoding_turbo::HEXLOWER;
    /// assert_eq!(format!("0x{}", HEXLOWER.encode_display(b"\x2a")), "0x2a");
    /// ```
    #[must_use]
    pub const fn encode_display<'a>(&'a self, input: &'a [u8]) -> Display<'a> {
        Display {
            encoding: self,
            input,
        }
    }

    /// Encodes `input` to a new string.
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn encode(&self, input: &[u8]) -> String {
        let t = self.table();
        let mut output = vec![0; encoded_len(&t, input.len())];
        if t.wrap.is_some() || !short::encode(&t, input, &mut output) {
            codec::encode(&t, input, &mut output);
        }
        let Ok(output) = String::from_utf8(output) else {
            unreachable!()
        };
        output
    }

    /// The decoded length of `len` characters: exact without padding or
    /// ignored characters, else the most it can be.
    ///
    /// # Errors
    ///
    /// If no encoding is `len` characters long; the position is the longest
    /// valid length below.
    ///
    /// # Panics
    ///
    /// If `len` is over `usize::MAX / 8`.
    pub fn decode_len(&self, len: usize) -> Result<usize, DecodeError> {
        decoded_len(&self.table(), len)
    }

    /// Decodes `input` into `output`, returning the length written.
    ///
    /// ```
    /// use data_encoding_turbo::BASE64;
    ///
    /// let mut buffer = [0; 64];
    /// let output = &mut buffer[..BASE64.decode_len(8).unwrap()];
    /// let len = BASE64.decode_mut(b"SGVsbG8=", output).unwrap();
    /// assert_eq!(&output[..len], b"Hello");
    /// ```
    ///
    /// # Errors
    ///
    /// If `input` is invalid. The error tells how much of it was decoded
    /// before; `output` past that is unspecified.
    ///
    /// # Panics
    ///
    /// Unless `output` is exactly [`decode_len`](Self::decode_len) long.
    pub fn decode_mut(&self, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
        let t = self.table();
        if !t.ignores
            && let Some(written) = short::decode(&t, input, output)
        {
            return Ok(written);
        }
        assert_eq!(
            Ok(output.len()),
            decoded_len(&t, input.len()),
            "output length is not the decoded length"
        );
        codec::decode(&t, input, output)
    }

    /// Decodes `input` to a new vector.
    ///
    /// # Errors
    ///
    /// If `input` is invalid.
    #[cfg(feature = "alloc")]
    pub fn decode(&self, input: &[u8]) -> Result<Vec<u8>, DecodeError> {
        let mut output = vec![0; self.decode_len(input.len())?];
        let len = self.decode_mut(input, &mut output).map_err(|e| e.error)?;
        output.truncate(len);
        Ok(output)
    }

    /// The bits per symbol, 1 to 6.
    #[must_use]
    pub fn bit_width(&self) -> usize {
        self.table().bit
    }

    /// What `byte` means when decoding.
    #[must_use]
    pub fn interpret_byte(&self, byte: u8) -> Character {
        match self.table().value(byte) {
            INVALID => Character::Invalid,
            IGNORE => Character::Ignored,
            PADDING => Character::Padding,
            value => Character::Symbol {
                value: usize::from(value),
            },
        }
    }

    /// Whether every input decodes from one string only.
    ///
    /// False if trailing bits aren't checked, or any character is translated,
    /// ignored or padding.
    #[must_use]
    pub fn is_canonical(&self) -> bool {
        let t = self.table();
        t.check_trailing_bits
            && (0..=u8::MAX).all(|c| match t.value(c) {
                INVALID => true,
                IGNORE | PADDING => false,
                value => t.symbols[usize::from(value)] == c,
            })
    }

    /// The specification this encoding can be built from again.
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn specification(&self) -> Specification {
        let t = self.table();
        let mut spec = Specification::new();
        spec.symbols
            .extend(t.symbols[..1 << t.bit].iter().map(|&c| char::from(c)));
        if !t.msb {
            spec.bit_order = BitOrder::LeastSignificantFirst;
        }
        spec.check_trailing_bits = t.check_trailing_bits;
        spec.padding = t.padding.map(char::from);
        if let Some((width, separator)) = t.wrap {
            spec.wrap.width = width;
            spec.wrap.separator.push_str(as_str(separator));
        }
        for c in 0..128 {
            let meaning = match t.value(c) {
                INVALID => continue,
                IGNORE => {
                    spec.ignore.push(char::from(c));
                    continue;
                }
                PADDING => t.padding.unwrap_or(c),
                value => t.symbols[usize::from(value)],
            };
            if meaning != c {
                spec.translate.from.push(char::from(c));
                spec.translate.to.push(char::from(meaning));
            }
        }
        spec
    }

    /// For `data-encoding-macro`.
    #[doc(hidden)]
    #[must_use]
    pub const fn internal_new(table: &'static [u8]) -> Self {
        Self {
            kernels: Kernels::new(table),
            #[cfg(feature = "alloc")]
            table: Cow::Borrowed(table),
            #[cfg(not(feature = "alloc"))]
            table,
        }
    }

    #[doc(hidden)]
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn internal_implementation(&self) -> &[u8] {
        &self.table
    }

    #[doc(hidden)]
    #[cfg(not(feature = "alloc"))]
    #[must_use]
    pub const fn internal_implementation(&self) -> &[u8] {
        self.table
    }
}

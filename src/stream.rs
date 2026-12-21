//! Encoding piecewise and on display.

use crate::Encoding;
#[cfg(feature = "alloc")]
use alloc::string::String;
use core::fmt;

/// Displays bytes encoded; see [`Encoding::encode_display`].
#[derive(Debug)]
pub struct Display<'a> {
    pub(crate) encoding: &'a Encoding,
    pub(crate) input: &'a [u8],
}

impl fmt::Display for Display<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.encoding.encode_write(self.input, f)
    }
}

/// Encodes an input given in fragments, as if they were one.
///
/// The last bytes are written when the encoder is dropped or finalized.
///
/// ```
/// // A `static`: the encoder borrows the encoding.
/// static BASE64: data_encoding_turbo::Encoding = data_encoding_turbo::BASE64;
///
/// let mut output = String::from("Result: ");
/// let mut encoder = BASE64.new_encoder(&mut output);
/// encoder.append(b"Hello");
/// encoder.append(b" world");
/// encoder.finalize();
/// assert_eq!(output, "Result: SGVsbG8gd29ybGQ=");
/// ```
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub struct Encoder<'a> {
    encoding: &'a Encoding,
    output: &'a mut String,
    /// Less than one [`Encoding::encode_align`], itself at most 191 bytes.
    pending: [u8; 192],
    len: usize,
}

#[cfg(feature = "alloc")]
impl<'a> Encoder<'a> {
    pub(crate) const fn new(encoding: &'a Encoding, output: &'a mut String) -> Self {
        Self {
            encoding,
            output,
            pending: [0; 192],
            len: 0,
        }
    }

    /// Encodes the next fragment.
    pub fn append(&mut self, mut input: &[u8]) {
        let align = self.encoding.encode_align();
        if self.len > 0 {
            let (head, rest) = input.split_at(input.len().min(align - self.len));
            self.pending[self.len..self.len + head.len()].copy_from_slice(head);
            self.len += head.len();
            input = rest;
            if self.len < align {
                return;
            }
            self.encoding
                .encode_append(&self.pending[..align], self.output);
        }
        let (whole, rest) = input.split_at(input.len() / align * align);
        self.encoding.encode_append(whole, self.output);
        self.pending[..rest.len()].copy_from_slice(rest);
        self.len = rest.len();
    }

    /// Writes the last bytes, as dropping the encoder does.
    pub fn finalize(self) {}
}

#[cfg(feature = "alloc")]
impl Drop for Encoder<'_> {
    fn drop(&mut self) {
        self.encoding
            .encode_append(&self.pending[..self.len], self.output);
    }
}

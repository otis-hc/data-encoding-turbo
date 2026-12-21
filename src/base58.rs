//! Base58, by [`base58-turbo`](https://docs.rs/base58-turbo). An addition:
//! `data-encoding` has none.
//!
//! Base58 converts the whole input as one number, so [`Base58`] isn't an
//! [`Encoding`](crate::Encoding): its encoded length depends on the bytes, and
//! an input can't be encoded in fragments. The functions the two share have the
//! same names and errors.
//!
//! ```
//! # #[cfg(feature = "std")] {
//! use data_encoding_turbo::DecodeKind;
//! use data_encoding_turbo::base58::BITCOIN;
//!
//! assert_eq!(BITCOIN.encode(b"Hello World"), "JxF12TrwUP45BMd");
//! assert_eq!(BITCOIN.decode(b"JxF12TrwUP45BMd").unwrap(), b"Hello World");
//!
//! let error = BITCOIN.decode(b"JxF1OTrw").unwrap_err();
//! assert_eq!((error.position, error.kind), (4, DecodeKind::Symbol));
//! # }
//! ```
//!
//! Owned outputs require `std`. The buffer methods work without an allocator.
//!
//! Time grows with the square of the length: limit that of untrusted input.

use crate::encoding::as_str;
use crate::error::{DecodeError, DecodeKind, DecodePartial};
#[cfg(feature = "std")]
use alloc::{string::String, vec::Vec};
use base58_turbo::Engine;

/// The most bytes [`Base58::encode_mut`] takes and [`Base58::decode_mut`]
/// writes.
pub const MAX_BYTES: usize = 1024;

/// A base58 encoding: [`BITCOIN`], [`RIPPLE`], [`FLICKR`], or one of your own.
///
/// It holds about 11 KiB of tables, so keep it in a `static`.
#[derive(Debug, Clone)]
pub struct Base58 {
    engine: Engine,
}

/// The Bitcoin alphabet, which IPFS and Solana also use.
pub static BITCOIN: Base58 = Base58 {
    engine: base58_turbo::BITCOIN,
};

/// The alphabet of the XRP Ledger.
pub static RIPPLE: Base58 = Base58 {
    engine: base58_turbo::RIPPLE,
};

/// The alphabet of Flickr's short links: Bitcoin's, lowercase before uppercase.
pub static FLICKR: Base58 = Base58 {
    engine: base58_turbo::FLICKR,
};

impl Base58 {
    /// The encoding with this alphabet, the symbol of value 0 first. `None`
    /// unless its characters are distinct and ASCII.
    ///
    /// ```
    /// use data_encoding_turbo::base58::Base58;
    ///
    /// static REVERSED: Base58 =
    ///     match Base58::new(b"zyxwvutsrqponmkjihgfedcbaZYXWVUTSRQPNMLKJHGFEDCBA987654321") {
    ///         Some(encoding) => encoding,
    ///         None => unreachable!(),
    ///     };
    ///
    /// let mut buffer = [0; 8];
    /// assert_eq!(REVERSED.encode_mut_str(&[0, 0, 57], &mut buffer), "zz1");
    /// ```
    #[must_use]
    pub const fn new(alphabet: &[u8; 58]) -> Option<Self> {
        match Engine::new(alphabet) {
            Ok(engine) => Some(Self { engine }),
            Err(_) => None,
        }
    }

    /// The most characters `len` bytes encode to.
    ///
    /// # Panics
    ///
    /// If `len` is over `usize::MAX / 512`.
    #[must_use]
    pub const fn encode_len(&self, len: usize) -> usize {
        assert!(len <= usize::MAX / 512, "input too long");
        self.engine.encoded_len(len)
    }

    /// Encodes `input` to the start of `output`, returning the length written.
    ///
    /// ```
    /// use data_encoding_turbo::base58::BITCOIN;
    ///
    /// let mut buffer = [0; 64];
    /// let len = BITCOIN.encode_mut(b"Hello World", &mut buffer);
    /// assert_eq!(&buffer[..len], b"JxF12TrwUP45BMd");
    /// ```
    ///
    /// # Panics
    ///
    /// If `input` is longer than [`MAX_BYTES`], or `output` shorter than
    /// [`encode_len`](Self::encode_len).
    pub fn encode_mut(&self, input: &[u8], output: &mut [u8]) -> usize {
        assert!(input.len() <= MAX_BYTES, "input too long");
        assert!(
            output.len() >= self.encode_len(input.len()),
            "output shorter than the encoded length"
        );
        let Ok(len) = self.engine.encode_into(input, output) else {
            unreachable!()
        };
        len
    }

    /// [`encode_mut`](Self::encode_mut), returning what it wrote as a string.
    ///
    /// # Panics
    ///
    /// As [`encode_mut`](Self::encode_mut).
    pub fn encode_mut_str<'a>(&self, input: &[u8], output: &'a mut [u8]) -> &'a str {
        let len = self.encode_mut(input, output);
        as_str(&output[..len])
    }

    /// Appends the encoding of `input` to `output`.
    ///
    /// # Panics
    ///
    /// If `input` is longer than `usize::MAX / 512`.
    #[cfg(feature = "std")]
    pub fn encode_append(&self, input: &[u8], output: &mut String) {
        output.push_str(&self.encode(input));
    }

    /// Encodes `input`, of any length, to a new string.
    ///
    /// # Panics
    ///
    /// If `input` is longer than `usize::MAX / 512`.
    #[cfg(feature = "std")]
    #[must_use]
    pub fn encode(&self, input: &[u8]) -> String {
        assert!(input.len() <= usize::MAX / 512, "input too long");
        let Ok(output) = self.engine.encode(input) else {
            unreachable!()
        };
        output
    }

    /// The most bytes `len` characters decode to.
    #[must_use]
    pub const fn decode_len(&self, len: usize) -> usize {
        self.engine.decoded_len(len)
    }

    /// Decodes `input` to the start of `output`, returning the length written.
    ///
    /// ```
    /// use data_encoding_turbo::base58::BITCOIN;
    ///
    /// let mut buffer = [0; 64];
    /// let len = BITCOIN.decode_mut(b"JxF12TrwUP45BMd", &mut buffer).unwrap();
    /// assert_eq!(&buffer[..len], b"Hello World");
    /// ```
    ///
    /// # Errors
    ///
    /// If a character isn't a symbol, or with [`DecodeKind::Length`] if `input`
    /// is over 2048 characters or decodes to more than [`MAX_BYTES`]. Nothing
    /// counts as decoded before an error, and `output` is unspecified.
    ///
    /// # Panics
    ///
    /// If `output` is shorter than [`decode_len`](Self::decode_len).
    pub fn decode_mut(&self, input: &[u8], output: &mut [u8]) -> Result<usize, DecodePartial> {
        assert!(
            output.len() >= self.decode_len(input.len()),
            "output shorter than the decoded length"
        );
        self.engine
            .decode_into(input, output)
            .map_err(|_| DecodePartial {
                read: 0,
                written: 0,
                error: self.error(input),
            })
    }

    /// Decodes `input`, of any length, to a new vector.
    ///
    /// # Errors
    ///
    /// If a character isn't a symbol.
    #[cfg(feature = "std")]
    pub fn decode(&self, input: &[u8]) -> Result<Vec<u8>, DecodeError> {
        self.engine.decode(input).map_err(|_| self.error(input))
    }

    /// Why `input` didn't decode: its first invalid character, else its length.
    #[cold]
    fn error(&self, input: &[u8]) -> DecodeError {
        let values = self.engine.config().decode_map();
        let invalid = input.iter().position(|&c| values[usize::from(c)] >= 58);
        DecodeError {
            // No character decodes to more than a byte: this many always fit.
            position: invalid.unwrap_or(MAX_BYTES),
            kind: invalid.map_or(DecodeKind::Length, |_| DecodeKind::Symbol),
        }
    }
}

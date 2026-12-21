//! Decoding errors.

use core::fmt;

/// What made an input undecodable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeKind {
    /// The input length is one no encoding produces.
    Length,
    /// A character is not a symbol of the encoding.
    Symbol,
    /// The unused bits of the last symbol are not zero.
    Trailing,
    /// A block has the wrong amount of padding.
    Padding,
}

impl fmt::Display for DecodeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Length => "invalid length",
            Self::Symbol => "invalid symbol",
            Self::Trailing => "non-zero trailing bits",
            Self::Padding => "invalid padding length",
        })
    }
}

/// The first error met while decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError {
    /// Where in the input it is.
    pub position: usize,
    /// What it is.
    pub kind: DecodeKind,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.kind, self.position)
    }
}

impl core::error::Error for DecodeError {}

/// A decoding error, and how much was decoded before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodePartial {
    /// Input bytes decoded, at most `error.position`.
    pub read: usize,
    /// Output bytes those decoded to.
    pub written: usize,
    /// The error.
    pub error: DecodeError,
}

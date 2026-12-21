//! [`Specification`] and its parts.

use crate::Encoding;
use crate::table::{Definition, DefinitionError, HEADER, IGNORE};
use alloc::string::String;
use core::fmt;

/// Which bit of a byte an encoding reads first.
///
/// ```
/// use data_encoding_turbo::{BitOrder, Specification};
///
/// let mut spec = Specification::new();
/// spec.symbols.push_str("01");
/// assert_eq!(spec.encoding().unwrap().encode(&[0b0101_0011]), "01010011");
/// spec.bit_order = BitOrder::LeastSignificantFirst;
/// assert_eq!(spec.encoding().unwrap().encode(&[0b0101_0011]), "11001010");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOrder {
    /// The most significant one, as in RFC 4648.
    MostSignificantFirst,
    /// The least significant one, as in `DNSCurve`'s Base32.
    LeastSignificantFirst,
}

/// Characters to decode as others: each of `from` as the one at its index in
/// `to`.
#[derive(Debug, Clone)]
pub struct Translate {
    /// Characters with no meaning of their own.
    pub from: String,
    /// The symbol, padding or ignored character each stands for.
    pub to: String,
}

/// How to split encoded output into lines.
///
/// An empty separator or a zero width means no wrapping.
#[derive(Debug, Clone)]
pub struct Wrap {
    /// Characters per line, a multiple of the encoding's block below 256: 8
    /// for bases 2, 8 and 32, 4 for 4 and 64, and 2 for 16.
    pub width: usize,
    /// What follows every line, the last included, in under 256 bytes. Its
    /// characters are ignored when decoding.
    pub separator: String,
}

/// The definition of an [`Encoding`].
///
/// All characters must be ASCII and have one meaning each.
///
/// ```
/// use data_encoding_turbo::Specification;
///
/// let mut spec = Specification::new();
/// spec.symbols.push_str("01234567");
/// spec.wrap.width = 8;
/// spec.wrap.separator.push('\n');
/// spec.translate.from.push('O');
/// spec.translate.to.push('0');
///
/// let octal = spec.encoding().unwrap();
/// assert_eq!(octal.encode(b"Hello!"), "22062554\n33067441\n");
/// assert!(octal.decode(b"22O62554 33067441").is_err());
/// assert_eq!(octal.decode(b"22O62554\n33067441").unwrap(), b"Hello!");
/// ```
#[derive(Debug, Clone)]
pub struct Specification {
    /// The 2, 4, 8, 16, 32 or 64 symbols, that of value 0 first.
    pub symbols: String,
    /// [`BitOrder::MostSignificantFirst`] by default.
    pub bit_order: BitOrder,
    /// Whether decoding rejects non-zero unused bits in the last symbol, as it
    /// does by default. Bases 2, 4 and 16 have none.
    pub check_trailing_bits: bool,
    /// What completes the last block, for bases 8, 32 and 64. None by default.
    pub padding: Option<char>,
    /// Characters that decoding skips.
    pub ignore: String,
    /// How encoding wraps its output.
    pub wrap: Wrap,
    /// Characters that decode as others, for example in the other case.
    pub translate: Translate,
}

impl Default for Specification {
    fn default() -> Self {
        Self::new()
    }
}

impl Specification {
    /// An empty specification, to add at least symbols to.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            symbols: String::new(),
            bit_order: BitOrder::MostSignificantFirst,
            check_trailing_bits: true,
            padding: None,
            ignore: String::new(),
            wrap: Wrap {
                width: 0,
                separator: String::new(),
            },
            translate: Translate {
                from: String::new(),
                to: String::new(),
            },
        }
    }

    /// Builds the encoding.
    ///
    /// # Errors
    ///
    /// If the number of symbols, the padding or the wrapping is invalid, a
    /// character isn't ASCII or has two meanings, or a translation has no
    /// target.
    pub fn encoding(&self) -> Result<Encoding, SpecificationError> {
        let definition = Definition {
            symbols: self.symbols.as_bytes(),
            msb: self.bit_order == BitOrder::MostSignificantFirst,
            check_trailing_bits: self.check_trailing_bits,
            padding: self.padding,
            ignore: self.ignore.as_bytes(),
            width: self.wrap.width,
            separator: self.wrap.separator.as_bytes(),
            from: self.translate.from.as_bytes(),
            to: self.translate.to.as_bytes(),
        };
        let mut table = definition.header().map_err(SpecificationError)?.to_vec();
        if definition.wraps() {
            table.extend(u8::try_from(definition.width));
            table.extend_from_slice(definition.separator);
        } else if table[256..HEADER].contains(&IGNORE) {
            table.push(0);
        }
        Ok(Encoding::from_table(table.into()))
    }
}

/// Why a [`Specification`] is invalid.
#[derive(Debug, Clone, Copy)]
pub struct SpecificationError(DefinitionError);

impl SpecificationError {
    const fn message(self) -> &'static str {
        match self.0 {
            DefinitionError::BadSize => "invalid number of symbols",
            DefinitionError::NotAscii => "non-ascii character",
            DefinitionError::Duplicate(_) => "conflicting definitions",
            DefinitionError::ExtraPadding => "unnecessary padding",
            DefinitionError::WrapLength => "invalid wrap width or separator length",
            DefinitionError::WrapWidth(_) => "wrap width not a multiple",
            DefinitionError::FromTo => "translate from/to length mismatch",
            DefinitionError::Undefined(_) => "undefined character",
        }
    }
}

impl fmt::Display for SpecificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            DefinitionError::Duplicate(c) => {
                write!(f, "{:?} has conflicting definitions", char::from(c))
            }
            DefinitionError::WrapWidth(n) => write!(f, "wrap width not a multiple of {n}"),
            DefinitionError::Undefined(c) => write!(f, "{:?} is undefined", char::from(c)),
            _ => f.write_str(self.message()),
        }
    }
}

impl core::error::Error for SpecificationError {
    fn description(&self) -> &str {
        self.message()
    }
}

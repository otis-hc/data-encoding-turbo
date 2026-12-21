//! The RFC 4648 alphabets, which the crate for each base handles faster than
//! the general kernels.

use base32_turbo as base32;
use base64_turbo as base64;
use hex_turbo as hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standard {
    HexLower,
    HexUpper,
    /// Hex decoded in either case; [`Standard::find`] never returns it.
    HexAnyCase,
    Base32,
    Base32Hex,
    Base64,
    Base64Url,
}

const ALL: [Standard; 6] = [
    Standard::HexLower,
    Standard::HexUpper,
    Standard::Base32,
    Standard::Base32Hex,
    Standard::Base64,
    Standard::Base64Url,
];

impl Standard {
    pub(crate) const fn symbols(self) -> &'static [u8] {
        match self {
            Self::HexLower | Self::HexAnyCase => b"0123456789abcdef",
            Self::HexUpper => b"0123456789ABCDEF",
            Self::Base32 => b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567",
            Self::Base32Hex => b"0123456789ABCDEFGHIJKLMNOPQRSTUV",
            Self::Base64 => b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/",
            Self::Base64Url => b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_",
        }
    }

    /// The alphabet of the `len` symbols that `table` starts with.
    pub(crate) const fn find(table: &[u8], len: usize) -> Option<Self> {
        let mut i = 0;
        while i < ALL.len() {
            let symbols = ALL[i].symbols();
            let mut matching = 0;
            while matching < len && symbols.len() == len && table[matching] == symbols[matching] {
                matching += 1;
            }
            if matching == len {
                return Some(ALL[i]);
            }
            i += 1;
        }
        None
    }

    /// What decodes exactly the `characters` that `table` gives a value: the
    /// symbols alone, or for hex also their other case.
    pub(crate) const fn decoder(self, table: &[u8], characters: usize) -> Option<Self> {
        if characters == self.symbols().len() {
            return Some(self);
        }
        if characters != 22 || !matches!(self, Self::HexLower | Self::HexUpper) {
            return None;
        }
        let mut digit = 10;
        while digit < 16 {
            if table[256 + (table[digit] ^ 0x20) as usize] as usize != digit {
                return None;
            }
            digit += 1;
        }
        Some(Self::HexAnyCase)
    }

    /// Encodes without padding; `output` has exactly the encoded length.
    #[inline]
    pub(crate) fn encode(self, input: &[u8], output: &mut [u8]) {
        let written = match self {
            Self::HexLower | Self::HexAnyCase => hex::LOWER_CASE.encode_slice(input, output).ok(),
            Self::HexUpper => hex::UPPER_CASE.encode_slice(input, output).ok(),
            Self::Base32 => base32::STANDARD_NO_PAD.encode_slice(input, output).ok(),
            Self::Base32Hex => base32::HEX_NO_PAD.encode_slice(input, output).ok(),
            Self::Base64 => base64::STANDARD_NO_PAD.encode_slice(input, output).ok(),
            Self::Base64Url => base64::URL_SAFE_NO_PAD.encode_slice(input, output).ok(),
        };
        debug_assert_eq!(written, Some(output.len()));
    }

    /// Decodes whole groups of 8 symbols; false if any character is invalid.
    #[inline]
    pub(crate) fn decode(self, input: &[u8], output: &mut [u8]) -> bool {
        match self {
            Self::HexLower => hex::LOWER_CASE_STRICT.decode_slice(input, output).is_ok(),
            Self::HexUpper => hex::UPPER_CASE_STRICT.decode_slice(input, output).is_ok(),
            Self::HexAnyCase => hex::LOWER_CASE.decode_slice(input, output).is_ok(),
            Self::Base32 => base32::STANDARD_NO_PAD.decode_slice(input, output).is_ok(),
            Self::Base32Hex => base32::HEX_NO_PAD.decode_slice(input, output).is_ok(),
            Self::Base64 => base64::STANDARD_NO_PAD.decode_slice(input, output).is_ok(),
            Self::Base64Url => base64::URL_SAFE_NO_PAD.decode_slice(input, output).is_ok(),
        }
    }
}

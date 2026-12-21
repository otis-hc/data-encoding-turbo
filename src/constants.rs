//! The predefined encodings.

use crate::Encoding;
use crate::standard::Standard;
use crate::table::{Definition, HEADER};

const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";

const fn standard(standard: Standard) -> Definition<'static> {
    Definition {
        symbols: standard.symbols(),
        msb: true,
        check_trailing_bits: true,
        padding: None,
        ignore: &[],
        width: 0,
        separator: &[],
        from: &[],
        to: &[],
    }
}

const fn padded(definition: Definition<'static>) -> Definition<'static> {
    Definition {
        padding: Some('='),
        ..definition
    }
}

const fn translated(
    definition: Definition<'static>,
    from: &'static [u8],
    to: &'static [u8],
) -> Definition<'static> {
    Definition {
        from,
        to,
        ..definition
    }
}

const MIME: Definition<'_> = Definition {
    width: 76,
    separator: b"\r\n",
    ..padded(standard(Standard::Base64))
};

macro_rules! encodings {
    ($($(#[$attr:meta])* $name:ident: $len:expr => $definition:expr;)+) => {$(
        $(#[$attr])*
        pub const $name: Encoding = Encoding::internal_new(&{
            const TABLE: [u8; $len] = $definition.table();
            TABLE
        });
    )+};
}

encodings! {
    /// Lowercase hexadecimal. Decodes lowercase only.
    ///
    /// ```
    /// # #[cfg(feature = "alloc")] {
    /// use data_encoding_turbo::HEXLOWER;
    /// assert_eq!(HEXLOWER.encode(b"\xde\xad"), "dead");
    /// assert!(HEXLOWER.decode(b"DEAD").is_err());
    /// # }
    /// ```
    HEXLOWER: HEADER => standard(Standard::HexLower);

    /// [`HEXLOWER`], decoding both cases.
    HEXLOWER_PERMISSIVE: HEADER => translated(standard(Standard::HexLower), b"ABCDEF", b"abcdef");

    /// Uppercase hexadecimal, RFC 4648's base16. Decodes uppercase only.
    HEXUPPER: HEADER => standard(Standard::HexUpper);

    /// [`HEXUPPER`], decoding both cases.
    HEXUPPER_PERMISSIVE: HEADER => translated(standard(Standard::HexUpper), b"abcdef", b"ABCDEF");

    /// RFC 4648 base32, padded.
    ///
    /// ```
    /// # #[cfg(feature = "alloc")] {
    /// use data_encoding_turbo::BASE32;
    /// assert_eq!(BASE32.encode(b"Hello"), "JBSWY3DP");
    /// # }
    /// ```
    BASE32: HEADER => padded(standard(Standard::Base32));

    /// [`BASE32`] without padding.
    BASE32_NOPAD: HEADER => standard(Standard::Base32);

    /// [`BASE32_NOPAD`], decoding both cases.
    BASE32_NOPAD_NOCASE: HEADER => translated(standard(Standard::Base32), LOWER, UPPER);

    /// [`BASE32_NOPAD`], decoding `0`, `1`, `8` and `l` as the letters they
    /// look like: `O`, `I`, `B` and `I`.
    BASE32_NOPAD_VISUAL: HEADER => translated(standard(Standard::Base32), b"01l8", b"OIIB");

    /// RFC 4648 base32hex, padded.
    BASE32HEX: HEADER => padded(standard(Standard::Base32Hex));

    /// [`BASE32HEX`] without padding.
    BASE32HEX_NOPAD: HEADER => standard(Standard::Base32Hex);

    /// Lowercase [`BASE32HEX_NOPAD`], decoding both cases, as DNSSEC uses it in
    /// NSEC3 records (RFC 5155).
    BASE32_DNSSEC: HEADER => translated(
        Definition { symbols: b"0123456789abcdefghijklmnopqrstuv", ..standard(Standard::Base32Hex) },
        b"ABCDEFGHIJKLMNOPQRSTUV",
        b"abcdefghijklmnopqrstuv",
    );

    /// `DNSCurve`'s base32: its own alphabet, least significant bit first,
    /// decoding both cases.
    ///
    /// ```
    /// # #[cfg(feature = "alloc")] {
    /// use data_encoding_turbo::BASE32_DNSCURVE;
    /// assert_eq!(BASE32_DNSCURVE.encode(&[0x64, 0x88]), "4321");
    /// # }
    /// ```
    BASE32_DNSCURVE: HEADER => translated(
        Definition {
            symbols: b"0123456789bcdfghjklmnpqrstuvwxyz",
            msb: false,
            ..standard(Standard::Base32)
        },
        b"BCDFGHJKLMNPQRSTUVWXYZ",
        b"bcdfghjklmnpqrstuvwxyz",
    );

    /// RFC 4648 base64, padded.
    ///
    /// ```
    /// # #[cfg(feature = "alloc")] {
    /// use data_encoding_turbo::BASE64;
    /// assert_eq!(BASE64.encode(b"Hello world"), "SGVsbG8gd29ybGQ=");
    /// // Encodings may follow one another.
    /// assert_eq!(BASE64.decode(b"SGVsbG8=IHdvcmxk").unwrap(), b"Hello world");
    /// # }
    /// ```
    BASE64: HEADER => padded(standard(Standard::Base64));

    /// [`BASE64`] without padding.
    BASE64_NOPAD: HEADER => standard(Standard::Base64);

    /// MIME's base64 (RFC 2045): [`BASE64`] in lines of 76 characters, each
    /// ended by CRLF. Decoding ignores both characters anywhere.
    BASE64_MIME: HEADER + 3 => MIME;

    /// [`BASE64_MIME`], decoding whatever the trailing bits.
    BASE64_MIME_PERMISSIVE: HEADER + 3 => Definition { check_trailing_bits: false, ..MIME };

    /// RFC 4648 base64url, padded.
    BASE64URL: HEADER => padded(standard(Standard::Base64Url));

    /// [`BASE64URL`] without padding.
    BASE64URL_NOPAD: HEADER => standard(Standard::Base64Url);
}

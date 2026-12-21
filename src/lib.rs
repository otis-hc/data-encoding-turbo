//! A SIMD drop-in replacement for
//! [`data-encoding`](https://docs.rs/data-encoding/2.11), with no `unsafe` of
//! its own.
//!
//! - Bases 2, 4, 8, 16, 32 and 64, with any ASCII alphabet, in either bit order.
//! - Same names, results, errors and error positions as `data-encoding` 2.11.
//! - `no_std`, and usable without an allocator.
//!
//! # Quick start
//!
//! ```toml
//! [dependencies]
//! data-encoding = { package = "data-encoding-turbo", version = "0.1" }
//! ```
//!
//! This keeps the `data_encoding` import path. See [compatibility limits](#differences-from-data-encoding)
//! if your dependencies expose encoding types. Under its own name:
//!
//! ```
//! # #[cfg(feature = "alloc")] {
//! use data_encoding_turbo::{BASE64, DecodeKind};
//!
//! assert_eq!(BASE64.encode(b"Hello world"), "SGVsbG8gd29ybGQ=");
//! assert_eq!(BASE64.decode(b"SGVsbG8gd29ybGQ=").unwrap(), b"Hello world");
//!
//! let error = BASE64.decode(b"SGVs*G8=").unwrap_err();
//! assert_eq!((error.position, error.kind), (4, DecodeKind::Symbol));
//! # }
//! ```
//!
//! Into a buffer, without an allocator:
//!
//! ```
//! use data_encoding_turbo::HEXLOWER;
//!
//! let mut text = [0; 8];
//! HEXLOWER.encode_mut(&[0xde, 0xad, 0xbe, 0xef], &mut text);
//! assert_eq!(&text, b"deadbeef");
//!
//! let mut bytes = [0; 4];
//! assert_eq!(HEXLOWER.decode_mut(&text, &mut bytes), Ok(4));
//! assert_eq!(bytes, [0xde, 0xad, 0xbe, 0xef]);
//! ```
//!
//! With an alphabet of your own, here that of `crypt(3)`:
//!
//! ```
//! # #[cfg(feature = "alloc")] {
//! use data_encoding_turbo::Specification;
//!
//! let mut spec = Specification::new();
//! spec.symbols.push_str("./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
//! let crypt = spec.encoding().unwrap();
//! assert_eq!(crypt.decode(crypt.encode(b"Hello").as_bytes()).unwrap(), b"Hello");
//! # }
//! ```
//!
//! # Items by task
//!
//! | Task | Item |
//! |------|------|
//! | Use a predefined encoding | [the constants](#predefined-encodings) |
#![cfg_attr(
    feature = "alloc",
    doc = "| Define an encoding at runtime | [`Specification`] |"
)]
//! | Define one at compile time | [`data-encoding-macro`](https://docs.rs/data-encoding-macro), with this crate under the name `data_encoding` |
#![cfg_attr(
    feature = "alloc",
    doc = "| Encode or decode to a new `String` or `Vec` | [`Encoding::encode`], [`Encoding::decode`] |"
)]
//! | Encode or decode without allocating | [`Encoding::encode_mut`], [`Encoding::decode_mut`] |
//! | Size a buffer for these | [`Encoding::encode_len`], [`Encoding::decode_len`] |
#![cfg_attr(
    feature = "alloc",
    doc = "| Encode to the end of a `String` | [`Encoding::encode_append`] |"
)]
#![cfg_attr(
    feature = "alloc",
    doc = "| Encode an input in fragments | [`Encoding::new_encoder`] |"
)]
//! | Encode in a format string | [`Encoding::encode_display`] |
//! | Encode or decode base58 | the `base58` module, with the feature |
//! | Keep what was decoded before an error | [`DecodePartial`] |
//!
//! # Predefined encodings
//!
//! | Constant | Standard | Padding | Decodes |
//! |----------|----------|---------|---------|
//! | [`HEXLOWER`] | | | lowercase |
//! | [`HEXUPPER`] | RFC 4648 base16 | | uppercase |
//! | [`HEXLOWER_PERMISSIVE`], [`HEXUPPER_PERMISSIVE`] | | | both cases |
//! | [`BASE32`] | RFC 4648 base32 | `=` | uppercase |
//! | [`BASE32_NOPAD`] | RFC 4648 base32 | | uppercase |
//! | [`BASE32_NOPAD_NOCASE`] | | | both cases |
//! | [`BASE32_NOPAD_VISUAL`] | | | uppercase, and `0`, `1`, `l`, `8` as `O`, `I`, `I`, `B` |
//! | [`BASE32HEX`] | RFC 4648 base32hex | `=` | uppercase |
//! | [`BASE32HEX_NOPAD`] | RFC 4648 base32hex | | uppercase |
//! | [`BASE32_DNSSEC`] | RFC 5155 | | both cases |
//! | [`BASE32_DNSCURVE`] | `DNSCurve` | | both cases |
//! | [`BASE64`] | RFC 4648 base64 | `=` | |
//! | [`BASE64_NOPAD`] | RFC 4648 base64 | | |
//! | [`BASE64URL`] | RFC 4648 base64url | `=` | |
//! | [`BASE64URL_NOPAD`] | RFC 4648 base64url | | |
//! | [`BASE64_MIME`] | RFC 2045 | `=` | CR and LF anywhere, ignored |
//! | [`BASE64_MIME_PERMISSIVE`] | | `=` | as `BASE64_MIME`, with any trailing bits |
//!
//! An encoding with padding requires it when decoding; one without rejects it.
//! All but `BASE64_MIME_PERMISSIVE` reject non-zero trailing bits.
//!
//! # Kernels
//!
//! The best kernel for the CPU is picked on every call.
//!
//! | Target | Kernels | Picked |
//! |--------|---------|--------|
//! | x86 with SSE2 | AVX-512 VBMI, AVX2, SSSE3 | at runtime |
//! | `AArch64` with NEON | NEON | at runtime |
//! | `wasm32` | SIMD128 | at build time: `wasm-simd` feature or `simd128` target feature |
//! | All others | scalar | |
//!
//! | Encoding | Handled by |
//! |----------|------------|
//! | Any, encoding to under 32 characters or decoding under 64 (32 for hex) | a scalar pass in this crate |
//! | RFC 4648 base64 and base64url | [`base64-turbo`](https://docs.rs/base64-turbo) |
//! | RFC 4648 base32 and base32hex | [`base32-turbo`](https://docs.rs/base32-turbo) |
//! | Hex, decoding one case or both | [`hex-turbo`](https://docs.rs/hex-turbo) |
//! | All else | the general kernels in this crate |
//!
//! Padding, wrapping and ignored characters are handled in this crate for all
//! of them.
//!
//! # Feature flags
//!
//! | Feature | Default | Effect |
//! |---------|---------|--------|
//! | `std` | Yes | Enables `alloc`, and runtime detection on `AArch64` Windows, Apple and BSD |
//! | `alloc` | Yes | Owned outputs, runtime specifications and streaming encoders for power-of-two bases |
//! | `base58` | No | The `base58` module (owned outputs require `std`) |
//! | `wasm-simd` | No | SIMD128 kernels on `wasm32`; the module then loads only on engines with SIMD |
//!
//! # Limits
//!
//! | What | Limit |
//! |------|-------|
//! | Input to encode | `usize::MAX / 512` bytes |
//! | Input to decode | `usize::MAX / 8` characters |
//! | Output buffer of [`encode_mut`](Encoding::encode_mut), [`decode_mut`](Encoding::decode_mut) | exactly [`encode_len`](Encoding::encode_len), [`decode_len`](Encoding::decode_len) long |
//!
//! Past any of them, a call panics.
//!
//! <div class="warning">
//!
//! Not constant-time: like `data-encoding`, it looks secrets up in tables, which
//! can leak them through the cache.
//!
//! </div>
//!
//! # Differences from `data-encoding`
//!
//! | What | Here | `data-encoding` 2.11 |
//! |------|------|------|
//! | Minimum Rust version | 1.95 | 1.48 |
//! | License | 0BSD or Apache-2.0 | MIT |
//! | `unsafe` code | none; in dependencies only | yes |
//! | `Encoding`, `DecodeError`, … | distinct types | not interchangeable with these |
//! | 64 KiB, on AVX-512 VBMI | 5 to 29 times as fast | |
//! | 64 KiB, on AVX2 | 3 to 15 times as fast | |
//! | 32 bytes or less, on AVX2 | usually within 5 ns a call, at worst about 15 ns more | |
//!
//! - Encoding a short input to a new `String` is where the original keeps a
//!   lead, of 4 to 8 ns. Part of it is the check that the output is UTF-8,
//!   which `data-encoding` skips by `unsafe`.
//! - The hidden tuple field of `data-encoding`’s `Encoding` is private here.
//!   Use the predefined constants, a specification or `data-encoding-macro`.
//! - Your dependencies keep using `data-encoding`: `[patch.crates-io]` only takes
//!   a package of the same name.

#![no_std]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(elided_lifetimes_in_paths, unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(any(feature = "std", test))]
extern crate std;

#[cfg(all(doctest, feature = "std", feature = "base58"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(feature = "base58")]
pub mod base58;
mod codec;
mod constants;
mod encoding;
mod error;
mod scalar;
mod short;
#[cfg(feature = "alloc")]
mod specification;
mod standard;
mod stream;
mod table;

// Soft-float targets (`x86_64-unknown-none`, `*-uefi`, `aarch64-unknown-none-softfloat`)
// can't enable SSE or NEON in a kernel (rust-lang/rust#117938, #134375).
#[cfg(any(
    target_feature = "sse2",
    all(target_arch = "aarch64", target_feature = "neon"),
    all(
        target_arch = "wasm32",
        any(target_feature = "simd128", feature = "wasm-simd")
    )
))]
mod simd;

/// No vector kernels on this target: every call runs scalar.
#[cfg(not(any(
    target_feature = "sse2",
    all(target_arch = "aarch64", target_feature = "neon"),
    all(
        target_arch = "wasm32",
        any(target_feature = "simd128", feature = "wasm-simd")
    )
)))]
mod simd {
    use crate::table::Table;

    pub(crate) const fn encode(_: &Table<'_>, _: &[u8], _: &mut [u8]) -> bool {
        false
    }

    pub(crate) const fn decode(_: &Table<'_>, _: &[u8], _: &mut [u8]) -> usize {
        0
    }
}

pub use constants::*;
#[doc(hidden)]
pub use encoding::InternalEncoding;
pub use encoding::{Character, Encoding};
pub use error::{DecodeError, DecodeKind, DecodePartial};
#[cfg(feature = "alloc")]
pub use specification::{BitOrder, Specification, SpecificationError, Translate, Wrap};
pub use stream::Display;
#[cfg(feature = "alloc")]
pub use stream::Encoder;

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/)
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Pre-1.0, a minor bump (`0.x`) is where breaking changes land; patch releases stay
compatible.

## [0.1.0] - 2026-12-21

### Added

- The API of `data-encoding` 2.11, with the same results, errors, error
  positions and partial results: `Encoding`, `Specification`, `Encoder`,
  `Display`, `Character` and the 18 predefined encodings. `data-encoding-macro`
  works with it.
- General kernels for bases 2, 4, 8, 16, 32 and 64, any ASCII alphabet and
  both bit orders: AVX-512 VBMI, AVX2, SSSE3 and NEON, selected at runtime via
  `cpu-dispatch`, SIMD128 on WebAssembly, and scalar.
- RFC 4648 base64, base64url, base32 and base32hex, and hex decoding one case or
  both, run on `base64-turbo`, `base32-turbo` and `hex-turbo`.
- A scalar path for short inputs, up to 31 characters encoded or 63 decoded, on
  par with `data-encoding`.
- `base58` feature: the `base58` module, base58 by `base58-turbo` with the
  Bitcoin, Ripple, Flickr or a custom alphabet, and `DecodeError`s that have a
  position.
- `scripts/api-compat.sh`, which compares the public API with `data-encoding`'s,
  item by item, in each feature set.
- `no_std` support, with the `alloc` feature or without an allocator.

### Changed

- Raised the minimum supported Rust version from 1.93 to 1.95.
- Use the published `base58-turbo` 0.4.3 so builds work without a sibling
  checkout. Base58's owned outputs require `std`. Buffer methods still work
  without an allocator.

### Fixed

- Matched `data-encoding` 2.11.1's legacy `Error::description` messages for
  invalid specifications.
- Fixed rustdoc links without `alloc` and enabled the macro compatibility
  test in that configuration.

[0.1.0]: https://crates.io/crates/data-encoding-turbo/0.1.0

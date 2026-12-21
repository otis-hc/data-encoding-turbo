# data-encoding-turbo

[![crates.io](https://img.shields.io/crates/v/data-encoding-turbo)](https://crates.io/crates/data-encoding-turbo)
[![docs.rs](https://img.shields.io/docsrs/data-encoding-turbo)](https://docs.rs/data-encoding-turbo)
[![MSRV](https://img.shields.io/crates/msrv/data-encoding-turbo)](https://crates.io/crates/data-encoding-turbo)
[![License](https://img.shields.io/crates/l/data-encoding-turbo)](https://crates.io/crates/data-encoding-turbo)

**The API of [`data-encoding`](https://crates.io/crates/data-encoding),
3 to 29 times as fast on large inputs, without a line of `unsafe` of its own.**

Hex, base32, base64 or an alphabet of your own: change one line in `Cargo.toml`
and the code you have runs on SIMD.

## Features

* **Drop-in.** Same names, results, errors and error positions as
  `data-encoding` 2.11. `data-encoding-macro` works too.
* **SIMD for every encoding**, custom ones included: AVX-512 VBMI, AVX2, SSSE3
  and NEON, picked at runtime, and SIMD128 on WebAssembly.
* **Any base from 2 to 64** that is a power of two, with any ASCII alphabet, in
  either bit order.
* **The details of real formats:** padding, line wrapping, ignored characters,
  look-alike characters, trailing bit checks.
* **Safe.** `#![forbid(unsafe_code)]`. Vector moves and CPU detection come from
  [`cpu-dispatch`](https://crates.io/crates/cpu-dispatch).
* **`no_std`**, with or without an allocator.
* **Base58 too**, with the `base58` feature: the Bitcoin, Ripple and Flickr
  alphabets or your own, by [`base58-turbo`](https://crates.io/crates/base58-turbo).

## Install

As a replacement, under the name your code already uses:

```toml
[dependencies]
data-encoding = { package = "data-encoding-turbo", version = "0.1" }
```

Or under its own name:

```toml
[dependencies]
data-encoding-turbo = "0.1"
```

Requires Rust 1.95. The alias keeps your imports intact. Dependencies that use
`data-encoding` keep their own distinct types. The upstream hidden tuple field
of `Encoding` is private here.

## Examples

### Encode and decode

18 encodings are predefined, from `HEXLOWER` to `BASE64_MIME`:

```rust
use data_encoding_turbo::{BASE64, HEXLOWER};

let text = BASE64.encode(b"Hello world");
assert_eq!(text, "SGVsbG8gd29ybGQ=");
assert_eq!(BASE64.decode(text.as_bytes()).unwrap(), b"Hello world");

assert_eq!(HEXLOWER.encode(&[0xde, 0xad]), "dead");
```

### Find the mistake

An error tells what is wrong, and where:

```rust
use data_encoding_turbo::{BASE64, DecodeKind};

let error = BASE64.decode(b"SGVs*G8=").unwrap_err();
assert_eq!(error.position, 4);
assert_eq!(error.kind, DecodeKind::Symbol);
assert_eq!(error.to_string(), "invalid symbol at 4");
```

### Without allocating

```rust
use data_encoding_turbo::BASE32;

let mut buffer = [0; 64];
let output = &mut buffer[..BASE32.encode_len(5)];
BASE32.encode_mut(b"Hello", output);
assert_eq!(output, b"JBSWY3DP");
```

### Your own encoding

Octal, in groups of 8 digits, reading the letter `O` as a zero:

```rust
use data_encoding_turbo::Specification;

let mut spec = Specification::new();
spec.symbols.push_str("01234567");
spec.wrap.width = 8;
spec.wrap.separator.push(' ');
spec.translate.from.push('O');
spec.translate.to.push('0');
let octal = spec.encoding().unwrap();

assert_eq!(octal.encode(b"Hello!"), "22062554 33067441 ");
assert_eq!(octal.decode(b"22O62554 33O67441").unwrap(), b"Hello!");
```

### Base58

Enable `base58` for the buffer APIs and keep `std` enabled for owned outputs.

```rust
use data_encoding_turbo::base58::BITCOIN;

assert_eq!(BITCOIN.encode(b"Hello World"), "JxF12TrwUP45BMd");
assert_eq!(BITCOIN.decode(b"JxF12TrwUP45BMd").unwrap(), b"Hello World");
```

## Performance

GiB/s of bytes encoded and of characters decoded, for 64 KiB of bytes, and how
many times `data-encoding` 2.11's:

| Encoding | Encode | Decode |
|:---------|-------:|-------:|
| `HEXLOWER` | 63.8 (23.4×) | 125.4 (29.5×) |
| `BASE32` | 73.0 (24.9×) | 99.6 (25.3×) |
| `BASE32_DNSCURVE` | 55.5 (18.8×) | 60.5 (14.9×) |
| `BASE64` | 78.7 (21.5×) | 106.4 (28.4×) |
| `BASE64_MIME` | 16.2 (5.4×) | 13.3 (5.9×) |
| Custom base64 | 67.4 (18.4×) | 52.8 (14.1×) |

<sub>AWS c8a.large, one thread of an AMD EPYC 9R45 (Zen 5, AVX-512 VBMI), Rust 1.100.0,
`cargo bench`, the lower of two runs.</sub>

* **On AVX2 only**, an Intel Core i7-8750H: 3 to 15 times as fast.
* **Short inputs**, of 32 bytes or less, take about as long as with
  `data-encoding`: usually within 5 ns a call, at worst 7 ns more on the EPYC and about
  15 ns on the i7.
* **The gain starts** between 32 and 64 bytes for most encodings.

## Docs

* [Which item for which task](https://docs.rs/data-encoding-turbo/#items-by-task)
* [Predefined encodings](https://docs.rs/data-encoding-turbo/#predefined-encodings)
* [Which kernel runs](https://docs.rs/data-encoding-turbo/#kernels)
* [Differences from `data-encoding`](https://docs.rs/data-encoding-turbo/#differences-from-data-encoding)

## License

Licensed under either [0BSD](https://opensource.org/license/0bsd) or
[Apache-2.0](https://opensource.org/license/apache-2-0), at your option. Unless you
explicitly state otherwise, any contribution intentionally submitted for inclusion in this
crate shall be licensed as above, without any additional terms or conditions.

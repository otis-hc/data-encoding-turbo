//! Vector kernels for any alphabet, width and bit order, and the per-call
//! choice between them.
//!
//! A group of 8 symbols is as many bytes as a symbol has bits, so one
//! algorithm serves every width: [`layout`] holds the few constants that
//! differ. Kernels index their buffers like any safe code; `cpu_dispatch`,
//! which holds every `unsafe`, moves arrays in and out of registers.

use crate::table::Table;

#[cfg(target_arch = "aarch64")]
use cpu_dispatch::tier::Neon;
#[cfg(target_feature = "sse2")]
use cpu_dispatch::tier::{Avx2, Ssse3};

#[cfg(target_arch = "x86")]
use core::arch::x86 as arch;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64 as arch;

#[cfg(target_feature = "sse2")]
mod avx2;
#[cfg(target_feature = "sse2")]
mod avx512_vbmi;
mod layout;
#[cfg(target_arch = "aarch64")]
mod neon;
#[cfg(target_arch = "wasm32")]
mod simd128;
#[cfg(target_feature = "sse2")]
mod ssse3;

#[cfg(test)]
mod testutil;

/// AVX-512 F, BW and VBMI.
#[cfg(target_feature = "sse2")]
type Avx512Vbmi =
    cpu_dispatch::Cpu<{ cpu_dispatch::features!("avx512f", "avx512bw", "avx512vbmi") }>;

// A step is 32 symbols for AVX2, 64 for VBMI, 16 for all others; below 16,
// scalar is best.

/// Encodes without padding with the best kernel for this CPU, `output` having
/// exactly the encoded length, or returns `false` where scalar is best.
#[inline]
pub(crate) fn encode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> bool {
    output.len() >= 16 && encode_vectors(t, input, output)
}

/// Decodes symbols, `output` having exactly the decoded length. Returns how
/// many were decoded: all, or a multiple of 8 with an invalid character soon
/// after, or none where scalar is best.
#[inline]
pub(crate) fn decode(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    if input.len() < 16 {
        return 0;
    }
    decode_vectors(t, input, output)
}

#[cfg(target_feature = "sse2")]
#[inline]
fn encode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> bool {
    if let Some(vbmi) = Avx512Vbmi::get() {
        avx512_vbmi::encode(vbmi, t, input, output);
    } else if output.len() >= 32
        && let Some(avx2) = Avx2::get()
    {
        avx2::encode(avx2, t, input, output);
    } else if let Some(ssse3) = Ssse3::get() {
        ssse3::encode(ssse3, t, input, output);
    } else {
        return false;
    }
    true
}

#[cfg(target_feature = "sse2")]
#[inline]
fn decode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    if let Some(vbmi) = Avx512Vbmi::get() {
        avx512_vbmi::decode(vbmi, t, input, output)
    } else if input.len() >= 32
        && let Some(avx2) = Avx2::get()
    {
        avx2::decode(avx2, t, input, output)
    } else if let Some(ssse3) = Ssse3::get() {
        ssse3::decode(ssse3, t, input, output)
    } else {
        0
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn encode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> bool {
    Neon::get().is_some_and(|neon| {
        neon::encode(neon, t, input, output);
        true
    })
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn decode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    Neon::get().map_or(0, |neon| neon::decode(neon, t, input, output))
}

#[cfg(target_arch = "wasm32")]
#[inline]
fn encode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> bool {
    simd128::encode(t, input, output);
    true
}

#[cfg(target_arch = "wasm32")]
#[inline]
fn decode_vectors(t: &Table<'_>, input: &[u8], output: &mut [u8]) -> usize {
    simd128::decode(t, input, output)
}

/// `s[at..at + N]`, as an array; panics past the end, like indexing.
#[inline]
fn window<const N: usize>(s: &[u8], at: usize) -> &[u8; N] {
    let Some(w) = s[at..].first_chunk() else {
        unreachable!()
    };
    w
}

/// As [`window`], mutably.
#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn window_mut<const N: usize>(s: &mut [u8], at: usize) -> &mut [u8; N] {
    let Some(w) = s[at..].first_chunk_mut() else {
        unreachable!()
    };
    w
}

/// Runs `step` over all of `input`, `OUT` symbols at a time. A step is given
/// `LOAD` bytes and uses the first `OUT / 8 * bit`.
#[inline]
fn encode_steps<const LOAD: usize, const OUT: usize>(
    bit: usize,
    mut input: &[u8],
    mut output: &mut [u8],
    mut step: impl FnMut(&[u8; LOAD], &mut [u8; OUT]),
) {
    let stride = OUT / 8 * bit;
    while let Some(src) = input.first_chunk()
        && let Some(out) = output.first_chunk_mut()
    {
        step(src, out);
        input = &input[stride..];
        output = &mut output[OUT..];
    }

    // Zeros past the end complete the last symbol.
    let mut padded = [[0; LOAD]; 2];
    let padded = padded.as_flattened_mut();
    padded[..input.len()].copy_from_slice(input);
    for (i, out) in output.chunks_mut(OUT).enumerate() {
        let src = window(padded, i * stride);
        if let Some(out) = out.first_chunk_mut() {
            step(src, out);
        } else {
            let mut last = [0; OUT];
            step(src, &mut last);
            out.copy_from_slice(&last[..out.len()]);
        }
    }
}

/// Runs `step` over `input`, `IN` characters at a time, until one returns
/// `false` for an invalid character. Returns the characters before that step.
/// A step may write `STORE` bytes; the first `IN / 8 * bit` are its output.
#[inline]
fn decode_steps<const IN: usize, const STORE: usize>(
    t: &Table<'_>,
    input: &[u8],
    mut output: &mut [u8],
    mut step: impl FnMut(&[u8; IN], &mut [u8; STORE]) -> bool,
) -> usize {
    let stride = IN / 8 * t.bit;
    let mut left = input;
    while let Some((src, rest)) = left.split_first_chunk()
        && let Some(out) = output.first_chunk_mut()
    {
        if !step(src, out) {
            return input.len() - left.len();
        }
        left = rest;
        output = &mut output[stride..];
    }

    for chunk in left.chunks(IN) {
        let mut src = [t.symbols[0]; IN];
        src[..chunk.len()].copy_from_slice(chunk);
        let mut out = [0; STORE];
        if !step(&src, &mut out) {
            return input.len() - left.len();
        }
        let len = stride.min(output.len());
        let (head, rest) = output.split_at_mut(len);
        head.copy_from_slice(&out[..len]);
        output = rest;
        left = &left[chunk.len()..];
    }
    input.len()
}

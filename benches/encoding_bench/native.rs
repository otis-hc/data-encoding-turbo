//! Throughput against `data-encoding`, in both directions, into buffers
//! allocated once.
//!
//! `BENCH_TARGET` picks the libraries: `turbo` (default), `data-encoding` or
//! `all`.

#![allow(clippy::unwrap_used, missing_docs)]

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group};
use data_encoding as reference;
use data_encoding_turbo as turbo;
use rand::RngExt;
use std::env;
use std::hint::black_box;
use std::time::Duration;

fn runs(target: &str) -> bool {
    env::var("BENCH_TARGET").map_or(target == "turbo", |targets| {
        targets.split(',').any(|t| t == target || t == "all")
    })
}

/// An encoding defined alike in both crates.
fn custom(symbols: &str) -> (turbo::Encoding, reference::Encoding) {
    let mut ours = turbo::Specification::new();
    ours.symbols.push_str(symbols);
    let mut theirs = reference::Specification::new();
    theirs.symbols.push_str(symbols);
    (ours.encoding().unwrap(), theirs.encoding().unwrap())
}

fn bench_comparison(c: &mut Criterion) {
    let (base2, base4, base8) = (custom("01"), custom("0123"), custom("01234567"));
    let crypt = custom("./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
    let encodings = [
        ("base2", base2),
        ("base4", base4),
        ("base8", base8),
        ("hexlower", (turbo::HEXLOWER, reference::HEXLOWER)),
        ("base32", (turbo::BASE32, reference::BASE32)),
        ("dnssec", (turbo::BASE32_DNSSEC, reference::BASE32_DNSSEC)),
        (
            "dnscurve",
            (turbo::BASE32_DNSCURVE, reference::BASE32_DNSCURVE),
        ),
        ("base64", (turbo::BASE64, reference::BASE64)),
        ("crypt64", crypt),
        ("mime", (turbo::BASE64_MIME, reference::BASE64_MIME)),
    ];

    let mut group = c.benchmark_group("Encoding_Performances");
    group.measurement_time(Duration::from_secs(1));
    group.warm_up_time(Duration::from_millis(300));
    group.sample_size(20);

    for (name, (ours, theirs)) in &encodings {
        for size in [8, 32, 1024, 64 * 1024] {
            let mut input = vec![0; size];
            rand::rng().fill(&mut input[..]);
            let text = theirs.encode(&input).into_bytes();
            let mut encoded = vec![0; text.len()];
            let mut decoded = vec![0; theirs.decode_len(text.len()).unwrap()];

            group.throughput(Throughput::Bytes(size as u64));
            if runs("turbo") {
                group.bench_function(
                    BenchmarkId::new(format!("{name}/encode/turbo"), size),
                    |b| {
                        b.iter(|| ours.encode_mut(black_box(&input), black_box(&mut encoded)));
                    },
                );
            }
            if runs("data-encoding") {
                let id = BenchmarkId::new(format!("{name}/encode/data-encoding"), size);
                group.bench_function(id, |b| {
                    b.iter(|| theirs.encode_mut(black_box(&input), black_box(&mut encoded)));
                });
            }
            group.throughput(Throughput::Bytes(text.len() as u64));
            if runs("turbo") {
                group.bench_function(
                    BenchmarkId::new(format!("{name}/decode/turbo"), size),
                    |b| {
                        b.iter(|| ours.decode_mut(black_box(&text), black_box(&mut decoded)));
                    },
                );
            }
            if runs("data-encoding") {
                let id = BenchmarkId::new(format!("{name}/decode/data-encoding"), size);
                group.bench_function(id, |b| {
                    b.iter(|| theirs.decode_mut(black_box(&text), black_box(&mut decoded)));
                });
            }
        }
    }
    group.finish();
}

criterion_group!(benches, bench_comparison);

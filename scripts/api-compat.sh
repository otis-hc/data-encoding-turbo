#!/usr/bin/env bash
# Drop-in API check (nightly rustdoc JSON): this crate against the locked
# data-encoding, in each feature set. Arguments go to `tools/api_compat.py`.
set -euo pipefail
cd "$(dirname "$0")/.."

version="$(rg -A1 '^name = "data-encoding"$' Cargo.lock | rg -o '^version = "\K[^"]+' -P)"
target="$(cargo metadata --format-version 1 --no-deps | rg -o '"target_directory":"\K[^"]+' -P)/api-compat"
ref="$target/ref"
mkdir -p "$ref/src"
: >"$ref/src/lib.rs"

# Hidden items too: `data-encoding-macro` expands to them.
export RUSTDOCFLAGS="-Z unstable-options --output-format json --document-hidden-items"
export CARGO_TARGET_DIR="$target"

status=0
for features in "" alloc std; do
    # Cargo cannot document dev-dependencies, so a stub crate depends on it.
    cat >"$ref/Cargo.toml" <<TOML
[package]
name = "api-compat-ref"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies.data-encoding]
version = "=$version"
default-features = false
features = [${features:+\"$features\"}]

[workspace]
TOML
    cargo +nightly doc -q --lib --no-deps --no-default-features --features "$features"
    cargo +nightly doc -q --no-deps --manifest-path "$ref/Cargo.toml" -p data-encoding
    echo "== features: ${features:-none}"
    python3 -I tools/api_compat.py --allow tools/api-compat.allow "$@" \
        "$target/doc/data_encoding_turbo.json" "$target/doc/data_encoding.json" || status=1
done
exit "$status"

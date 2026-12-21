//! The checks every kernel's tests run, on random alphabets of each width and
//! bit order, against `data-encoding`.

use crate::table::{Definition, HEADER, Kernels, Table};
use rand::RngExt;
use rand::seq::SliceRandom;
use std::vec::Vec;
use std::{format, vec};

pub(super) fn bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    rand::rng().fill(&mut bytes[..]);
    bytes
}

struct Case {
    header: [u8; HEADER],
    kernels: Kernels,
    reference: data_encoding::Encoding,
    name: std::string::String,
}

impl Case {
    /// Symbols drawn from `rows` rows of ASCII, and a translation for some of
    /// the characters left in them.
    fn new(bit: usize, msb: bool, rows: usize) -> Self {
        let mut all: Vec<u8> = (0..8).collect();
        all.shuffle(&mut rand::rng());
        let mut characters: Vec<u8> = all[..rows]
            .iter()
            .flat_map(|h| (h << 4)..=(h << 4 | 15))
            .collect();
        characters.shuffle(&mut rand::rng());
        let (symbols, rest) = characters.split_at(1 << bit);
        let from = &rest[..rest.len() / 2];
        let to = &symbols.repeat(64)[..from.len()];

        let definition = Definition {
            symbols,
            msb,
            check_trailing_bits: true,
            padding: None,
            ignore: &[],
            width: 0,
            separator: &[],
            from,
            to,
        };
        let header = definition.header().unwrap();
        let text = |s: &[u8]| std::string::String::from_utf8(s.to_vec()).unwrap();
        let mut spec = data_encoding::Specification::new();
        spec.symbols = text(symbols);
        if !msb {
            spec.bit_order = data_encoding::BitOrder::LeastSignificantFirst;
        }
        spec.translate.from = text(from);
        spec.translate.to = text(to);
        Self {
            header,
            kernels: Kernels::new(&header),
            reference: spec.encoding().unwrap(),
            name: format!("{bit} bits, msb {msb}, symbols {:?}", text(symbols)),
        }
    }

    fn table(&self) -> Table<'_> {
        Table::new(&self.header, self.kernels)
    }
}

/// Every width and bit order, in the fewest rows and in all, and base 64 or
/// less in each number between.
fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for bit in 1..=6 {
        let fewest = (1usize << bit).div_ceil(16);
        for rows in fewest..=8 {
            cases.push(Case::new(bit, true, rows));
            cases.push(Case::new(bit, false, rows));
        }
    }
    cases
}

/// Encodes and decodes every length through all of a kernel's steps and
/// tails, then a long one, in buffers of exactly the length.
pub(super) fn check_round_trips(
    encode: impl Fn(&Table<'_>, &[u8], &mut [u8]),
    decode: impl Fn(&Table<'_>, &[u8], &mut [u8]) -> usize,
) {
    for case in cases() {
        let t = case.table();
        for len in (0..=2 * 8 * t.bit + 1).chain([1_009]) {
            let input = bytes(len);
            let expected = case.reference.encode(&input).into_bytes();
            let mut encoded = vec![0; expected.len()];
            encode(&t, &input, &mut encoded);
            assert_eq!(encoded, expected, "encode {len} bytes, {}", case.name);

            let mut decoded = vec![0; len];
            assert_eq!(decode(&t, &expected, &mut decoded), expected.len());
            assert_eq!(decoded, input, "decode {len} bytes, {}", case.name);
        }
    }
}

/// Every byte that is no symbol, at any position, stops decoding at the
/// `step` characters around it, all before them decoded.
pub(super) fn check_stops_at_invalid(
    step: usize,
    decode: impl Fn(&Table<'_>, &[u8], &mut [u8]) -> usize,
) {
    for case in cases() {
        let t = case.table();
        let input = bytes(5 * 8 * t.bit);
        let mut encoded = case.reference.encode(&input).into_bytes();
        for bad in (0..=u8::MAX).filter(|&c| t.value(c) >= 64) {
            let at = rand::rng().random_range(0..encoded.len());
            let valid = std::mem::replace(&mut encoded[at], bad);
            let mut decoded = vec![0; input.len()];
            let done = decode(&t, &encoded, &mut decoded);
            assert_eq!(done, at / step * step, "{bad:#04x} at {at}, {}", case.name);
            let written = done / 8 * t.bit;
            assert_eq!(decoded[..written], input[..written], "{}", case.name);
            encoded[at] = valid;
        }
    }
}

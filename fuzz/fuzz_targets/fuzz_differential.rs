#![no_main]

use data_encoding as reference;
use data_encoding_turbo as turbo;
use libfuzzer_sys::fuzz_target;

/// Splits off a string: its length modulo `most + 1`, then its bytes.
fn text(data: &mut &[u8], most: usize) -> Option<String> {
    let (&len, rest) = data.split_first()?;
    let (text, rest) = rest.split_at_checked(usize::from(len) % (most + 1))?;
    *data = rest;
    Some(text.iter().map(|&c| char::from(c)).collect())
}

/// A specification from the front of `data`, starting from a predefined one
/// so that most are valid.
fn specification(data: &mut &[u8]) -> Option<reference::Specification> {
    let (&[base, flags, width], rest) = data.split_first_chunk()?;
    *data = rest;
    let mut spec = match base % 9 {
        0 => reference::HEXLOWER.specification(),
        1 => reference::BASE32.specification(),
        2 => reference::BASE32_DNSCURVE.specification(),
        3 => reference::BASE64.specification(),
        4 => reference::BASE64_MIME.specification(),
        5 => reference::HEXUPPER_PERMISSIVE.specification(),
        other => {
            let mut spec = reference::Specification::new();
            spec.symbols.push_str(&"01234567"[..1 << (other - 5)]);
            spec
        }
    };
    if flags & 1 != 0 {
        spec.bit_order = reference::BitOrder::LeastSignificantFirst;
    }
    spec.check_trailing_bits &= flags & 2 == 0;
    if flags & 4 != 0 {
        spec.padding = text(data, 1)?.pop();
    }
    if flags & 8 != 0 {
        spec.ignore.push_str(&text(data, 3)?);
    }
    if flags & 16 != 0 {
        spec.wrap.width = usize::from(width);
        spec.wrap.separator = text(data, 3)?;
    }
    if flags & 32 != 0 {
        spec.translate.from.push_str(&text(data, 4)?);
        spec.translate.to.push_str(&text(data, 4)?);
    }
    Some(spec)
}

fn ours(spec: &reference::Specification) -> turbo::Specification {
    let mut ours = turbo::Specification::new();
    ours.symbols.clone_from(&spec.symbols);
    if spec.bit_order == reference::BitOrder::LeastSignificantFirst {
        ours.bit_order = turbo::BitOrder::LeastSignificantFirst;
    }
    ours.check_trailing_bits = spec.check_trailing_bits;
    ours.padding = spec.padding;
    ours.ignore.clone_from(&spec.ignore);
    ours.wrap.width = spec.wrap.width;
    ours.wrap.separator.clone_from(&spec.wrap.separator);
    ours.translate.from.clone_from(&spec.translate.from);
    ours.translate.to.clone_from(&spec.translate.to);
    ours
}

fn check_decode(ours: &turbo::Encoding, theirs: &reference::Encoding, input: &[u8]) {
    let len = theirs.decode_len(input.len());
    assert_eq!(
        format!("{:?}", ours.decode_len(input.len())),
        format!("{len:?}")
    );
    let Ok(len) = len else { return };
    let (mut a, mut b) = (vec![0; len], vec![0; len]);
    let result = theirs.decode_mut(input, &mut b);
    assert_eq!(
        format!("{:?}", ours.decode_mut(input, &mut a)),
        format!("{result:?}")
    );
    let written = result.unwrap_or_else(|e| e.written);
    assert_eq!(a[..written], b[..written]);
}

fuzz_target!(|data: &[u8]| {
    let mut data = data;
    let Some(spec) = specification(&mut data) else {
        return;
    };
    let (ours, theirs) = match (ours(&spec).encoding(), spec.encoding()) {
        (Ok(ours), Ok(theirs)) => (ours, theirs),
        (Err(ours), Err(theirs)) => return assert_eq!(ours.to_string(), theirs.to_string()),
        (ours, theirs) => panic!("{ours:?}, {theirs:?}"),
    };
    let encoded = theirs.encode(data);
    assert_eq!(ours.encode(data), encoded);
    check_decode(&ours, &theirs, encoded.as_bytes());
    // Arbitrary bytes, then the same as symbols, which get further.
    check_decode(&ours, &theirs, data);
    let accepted: Vec<u8> = (0..128)
        .filter(|&c| !theirs.interpret_byte(c).is_invalid())
        .collect();
    let symbols: Vec<u8> = data
        .iter()
        .map(|&c| accepted[usize::from(c) % accepted.len()])
        .collect();
    check_decode(&ours, &theirs, &symbols);
});

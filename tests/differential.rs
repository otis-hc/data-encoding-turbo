//! Every result, error and position against `data-encoding`'s, for random
//! specifications and inputs.
#![cfg(feature = "alloc")]
#![allow(clippy::unwrap_used, missing_docs)]

use data_encoding as reference;
use data_encoding_turbo as turbo;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt};

fn bytes(rng: &mut impl Rng, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    rng.fill(&mut bytes[..]);
    bytes
}

/// Up to `most` of `characters`, none with probability `1 - p`.
fn take(rng: &mut impl Rng, characters: &mut Vec<char>, p: f64, most: usize) -> String {
    let len = if rng.random_bool(p) {
        rng.random_range(1..=most)
    } else {
        0
    };
    let left = characters.len().saturating_sub(len);
    characters.split_off(left).iter().collect()
}

/// The same random specification for both, valid but for the odd mistake.
fn specifications(rng: &mut impl Rng) -> (turbo::Specification, reference::Specification) {
    let bit = rng.random_range(1..=6);
    let mut ascii: Vec<char> = (0..128u8).map(char::from).collect();
    ascii.shuffle(rng);
    // Sometimes a standard alphabet, which takes another path.
    let standard = [
        reference::HEXLOWER,
        reference::BASE32,
        reference::BASE32HEX,
        reference::BASE64,
        reference::BASE64URL,
    ];
    let symbols = if rng.random_bool(0.4) {
        standard.choose(rng).unwrap().specification().symbols
    } else {
        ascii[..1 << bit].iter().collect()
    };
    let block = match symbols.len() {
        16 => 2,
        4 | 64 => 4,
        _ => 8,
    };
    ascii.retain(|&c| !symbols.contains(c));

    let padding = take(rng, &mut ascii, 0.5, 1).pop();
    let ignore = take(rng, &mut ascii, 0.3, 3);
    let separator = take(rng, &mut ascii, 0.3, 3);
    let from = take(rng, &mut ascii, 0.4, 20);
    let targets: Vec<char> = symbols
        .chars()
        .chain(ignore.chars())
        .chain(padding)
        .collect();
    let to: String = from
        .chars()
        .map(|_| *targets.choose(rng).unwrap())
        .collect();

    let mut spec = reference::Specification::new();
    spec.symbols = symbols;
    if rng.random_bool(0.3) {
        spec.bit_order = reference::BitOrder::LeastSignificantFirst;
    }
    spec.check_trailing_bits = rng.random_bool(0.7);
    spec.padding =
        padding.filter(|_| ![4, 16].contains(&spec.symbols.len()) && spec.symbols.len() > 4);
    spec.ignore = ignore;
    spec.wrap.width = block * rng.random_range(0..=255 / block);
    spec.wrap.separator = separator;
    if spec.padding == padding {
        spec.translate.from = from;
        spec.translate.to = to;
    }
    if rng.random_bool(0.1) {
        match rng.random_range(0..7) {
            0 => drop(spec.symbols.pop()),
            1 => spec.symbols.replace_range(..1, "é"),
            2 => spec.ignore.push('0'),
            3 => spec.padding = Some(*['=', 'é', '1'].choose(rng).unwrap()),
            4 => spec.wrap.width += 1,
            5 => spec.wrap.width = 256,
            _ => spec.translate.from.push('!'),
        }
    }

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
    (ours, spec)
}

/// Changes, inserts, removes or appends up to three times.
fn corrupt(rng: &mut impl Rng, text: &mut Vec<u8>, characters: &[u8], other: &[u8]) {
    for _ in 0..rng.random_range(0..=3) {
        let at = rng.random_range(0..=text.len());
        let c = *characters.choose(rng).unwrap();
        match rng.random_range(0..5) {
            0 if at < text.len() => text[at] = c,
            1 if at < text.len() => drop(text.remove(at)),
            2 => text.extend_from_slice(other),
            3 if at < text.len() => text[at] = rng.random(),
            _ => text.insert(at, c),
        }
    }
}

fn check_decode(ours: &turbo::Encoding, theirs: &reference::Encoding, input: &[u8]) {
    let context = || format!("{} by {:?}", input.escape_ascii(), theirs.specification());
    let len = theirs.decode_len(input.len());
    let our_len = ours.decode_len(input.len());
    assert_eq!(format!("{our_len:?}"), format!("{len:?}"), "{}", context());
    let Ok(len) = len else { return };

    let (mut a, mut b) = (vec![0; len], vec![0; len]);
    let our_result = ours.decode_mut(input, &mut a);
    let result = theirs.decode_mut(input, &mut b);
    assert_eq!(
        format!("{our_result:?}"),
        format!("{result:?}"),
        "{}",
        context()
    );
    let written = result.unwrap_or_else(|e| e.written);
    assert_eq!(a[..written], b[..written], "{}", context());
}

fn check_encoding(rng: &mut impl Rng, ours: &turbo::Encoding, theirs: &reference::Encoding) {
    assert_eq!(
        ours.internal_implementation(),
        theirs.internal_implementation()
    );
    assert_eq!(format!("{ours:?}"), format!("{theirs:?}"));
    assert_eq!(ours.is_canonical(), theirs.is_canonical());
    assert_eq!(ours.encode_align(), theirs.encode_align());
    assert_eq!(ours.bit_width(), theirs.bit_width());
    let spec = ours.specification();
    assert_eq!(format!("{spec:?}"), format!("{:?}", theirs.specification()));
    assert_eq!(&spec.encoding().unwrap(), ours);
    let characters: Vec<u8> = (0..=u8::MAX)
        .inspect(|&c| {
            let (a, b) = (ours.interpret_byte(c), theirs.interpret_byte(c));
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
        })
        .filter(|&c| !ours.interpret_byte(c).is_invalid())
        .collect();

    for most in [12, 100, 600] {
        let len = rng.random_range(0..=most);
        let input = bytes(rng, len);
        let expected = theirs.encode(&input);
        assert_eq!(ours.encode_len(len), expected.len());
        assert_eq!(ours.encode(&input), expected);
        assert_eq!(ours.encode_display(&input).to_string(), expected);

        let mut appended = String::from("é");
        let mut encoder = ours.new_encoder(&mut appended);
        let (mut rest, mut n) = (&input[..], 0);
        while !rest.is_empty() {
            n = rng.random_range(0..=(n + 9).min(rest.len()));
            encoder.append(&rest[..n]);
            rest = &rest[n..];
        }
        encoder.finalize();
        assert_eq!(appended.strip_prefix('é'), Some(&expected[..]));

        let mut text = expected.into_bytes();
        check_decode(ours, theirs, &text);
        let other = theirs.encode(&input[..len / 2]);
        for _ in 0..4 {
            corrupt(rng, &mut text, &characters, other.as_bytes());
            check_decode(ours, theirs, &text);
        }
        let len = rng.random_range(0..=most);
        let noise: Vec<u8> = (0..len).map(|_| *characters.choose(rng).unwrap()).collect();
        check_decode(ours, theirs, &noise);
    }
}

#[test]
fn random_specifications() {
    let mut rng = rand::rng();
    for _ in 0..4_000 {
        let (ours, theirs) = specifications(&mut rng);
        let (ours, theirs) = (ours.encoding(), theirs.encoding());
        let error = theirs.as_ref().err().map(ToString::to_string);
        assert_eq!(ours.as_ref().err().map(ToString::to_string), error);
        if let (Ok(ours), Ok(theirs)) = (ours, theirs) {
            check_encoding(&mut rng, &ours, &theirs);
        }
    }
}

macro_rules! constants {
    ($($name:ident)+) => { [$((turbo::$name, reference::$name)),+] };
}

#[test]
fn predefined_encodings() {
    let mut rng = rand::rng();
    for (ours, theirs) in constants!(
        HEXLOWER HEXLOWER_PERMISSIVE HEXUPPER HEXUPPER_PERMISSIVE
        BASE32 BASE32_NOPAD BASE32_NOPAD_NOCASE BASE32_NOPAD_VISUAL
        BASE32HEX BASE32HEX_NOPAD BASE32_DNSSEC BASE32_DNSCURVE
        BASE64 BASE64_NOPAD BASE64_MIME BASE64_MIME_PERMISSIVE BASE64URL BASE64URL_NOPAD
    ) {
        for _ in 0..50 {
            check_encoding(&mut rng, &ours, &theirs);
        }
        let input = bytes(&mut rng, 100_003);
        let mut text = theirs.encode(&input).into_bytes();
        assert_eq!(ours.encode(&input).as_bytes(), text);
        check_decode(&ours, &theirs, &text);
        // Lines of random lengths, where the encoding takes them.
        for _ in 0..50 {
            text.insert(rng.random_range(0..text.len()), b'\n');
        }
        check_decode(&ours, &theirs, &text);
    }
}

#[test]
fn strict_hex_rejects_the_other_case() {
    let mut rng = rand::rng();
    for (ours, theirs) in constants!(HEXLOWER HEXUPPER) {
        for len in 1..=200 {
            let mut text = theirs.encode(&bytes(&mut rng, len)).into_bytes();
            let at = rng.random_range(0..text.len());
            text[at] = *b"abcdefABCDEF".choose(&mut rng).unwrap();
            check_decode(&ours, &theirs, &text);
        }
    }
}

#[test]
#[cfg(panic = "unwind")]
fn panics_on_the_same_buffer_lengths() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn panics(f: impl FnOnce()) -> bool {
        catch_unwind(AssertUnwindSafe(f)).is_err()
    }

    let mut rng = rand::rng();
    for (ours, theirs) in constants!(HEXLOWER BASE32 BASE64 BASE64_NOPAD BASE64_MIME) {
        for _ in 0..100 {
            let input = bytes(&mut rng, 40);
            let input = &input[..rng.random_range(0..=40)];
            let mut output = vec![0; theirs.encode_len(input.len()) + 1];
            let len = output.len() - rng.random_range(0..=output.len().min(3));
            let output = &mut output[..len];
            assert_eq!(
                panics(|| ours.encode_mut(input, output)),
                panics(|| theirs.encode_mut(input, output)),
            );

            let text = theirs.encode(input);
            let mut output = vec![0; input.len() + 3];
            let len = rng.random_range(input.len().saturating_sub(1)..=output.len());
            let output = &mut output[..len];
            assert_eq!(
                panics(|| _ = ours.decode_mut(text.as_bytes(), output)),
                panics(|| _ = theirs.decode_mut(text.as_bytes(), output)),
            );
        }
    }
}

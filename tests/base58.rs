//! Base58 against `base58-turbo`, and its limits and errors.
#![cfg(all(feature = "std", feature = "base58"))]
#![allow(clippy::unwrap_used, missing_docs)]

use data_encoding_turbo::base58::{BITCOIN, Base58, FLICKR, MAX_BYTES, RIPPLE};
use data_encoding_turbo::{DecodeError, DecodeKind};
use rand::RngExt;

#[test]
fn matches_base58_turbo() {
    let mut rng = rand::rng();
    for (ours, theirs) in [
        (&BITCOIN, &base58_turbo::BITCOIN),
        (&RIPPLE, &base58_turbo::RIPPLE),
        (&FLICKR, &base58_turbo::FLICKR),
    ] {
        for _ in 0..500 {
            let mut input = vec![0; rng.random_range(0..=MAX_BYTES)];
            let zeros = rng.random_range(0..=input.len().min(4));
            rng.fill(&mut input[zeros..]);
            let text = theirs.encode(&input).unwrap();

            assert_eq!(ours.encode(&input), text);
            let mut appended = String::from("é");
            ours.encode_append(&input, &mut appended);
            assert_eq!(appended.strip_prefix('é'), Some(&text[..]));
            let mut buffer = vec![0; ours.encode_len(input.len())];
            assert_eq!(ours.encode_mut_str(&input, &mut buffer), text);

            assert_eq!(ours.decode(text.as_bytes()).unwrap(), input);
            let mut buffer = vec![0; ours.decode_len(text.len())];
            let len = ours.decode_mut(text.as_bytes(), &mut buffer).unwrap();
            assert_eq!(buffer[..len], input);
        }
    }
}

#[test]
fn errors_have_the_first_position() {
    let mut rng = rand::rng();
    for len in 1..300 {
        let mut text: Vec<u8> = (0..len).map(|_| rng.random_range(b'2'..=b'9')).collect();
        let position = rng.random_range(0..len);
        text[position] = b'0';
        text[rng.random_range(position..len)] = b'l';
        let error = DecodeError {
            position,
            kind: DecodeKind::Symbol,
        };
        assert_eq!(BITCOIN.decode(&text), Err(error));
        let partial = BITCOIN.decode_mut(&text, &mut vec![0; len]).unwrap_err();
        assert_eq!(
            (partial.read, partial.written, partial.error),
            (0, 0, error)
        );
    }
}

#[test]
fn only_the_allocating_functions_take_any_length() {
    let input = vec![0xff; MAX_BYTES + 1];
    let text = BITCOIN.encode(&input);
    assert_eq!(BITCOIN.decode(text.as_bytes()).unwrap(), input);
    let partial = BITCOIN
        .decode_mut(text.as_bytes(), &mut vec![0; text.len()])
        .unwrap_err();
    assert_eq!(partial.error.kind, DecodeKind::Length);
}

#[test]
fn rejects_bad_alphabets() {
    assert!(Base58::new(&[b'a'; 58]).is_none());
    let mut alphabet = *b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    assert!(Base58::new(&alphabet).is_some());
    alphabet[0] = 0x80;
    assert!(Base58::new(&alphabet).is_none());
}

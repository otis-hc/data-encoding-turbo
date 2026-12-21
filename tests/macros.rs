//! `data-encoding-macro` names its crate `data_encoding`: it must work with
//! this one under that name.
#![allow(missing_docs)]

use data_encoding_macro::new_encoding;
use data_encoding_turbo as data_encoding;

const OCTAL: data_encoding::Encoding = new_encoding! {
    symbols: "01234567",
    padding: '=',
    ignore: " ",
    wrap_width: 8,
    wrap_separator: "\n",
};

#[test]
fn encodes_and_decodes() {
    let mut encoded = [0; 18];
    let text = OCTAL.encode_mut_str(b"Hello", &mut encoded);
    assert_eq!(text, "22062554\n330674==\n");
    let mut decoded = [0; 6];
    assert_eq!(OCTAL.decode_mut(text.as_bytes(), &mut decoded), Ok(5));
    assert_eq!(&decoded[..5], b"Hello");
}

//! Where each width and bit order puts a group's bits.
//!
//! Symbols are handled in pairs: pair `j` starts at bit `2 * j * bit` of the
//! group and never spans more than two bytes.

/// `constants[bit - 1][msb]`, for a [`crate::table::Table`]'s.
type ByEncoding<T> = [[T; 2]; 6];

macro_rules! by_encoding {
    ($new:path) => {
        [
            [$new(1, false), $new(1, true)],
            [$new(2, false), $new(2, true)],
            [$new(3, false), $new(3, true)],
            [$new(4, false), $new(4, true)],
            [$new(5, false), $new(5, true)],
            [$new(6, false), $new(6, true)],
        ]
    };
}
pub(super) use by_encoding;

/// Splits a group into pairs, for the kernels that can shift 16-bit lanes by
/// different amounts.
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod split {
    #[cfg(target_arch = "aarch64")]
    use super::ByEncoding;

    /// The first bit of pair `j`: its byte, the bit in it, and whether the
    /// pair goes on in the next byte.
    const fn pair(bit: usize, j: usize) -> (usize, usize, bool) {
        let at = 2 * j * bit;
        (at / 8, at % 8, at % 8 + 2 * bit > 8)
    }

    /// Byte shuffle giving pair `j` of each of two groups a 16-bit word: the
    /// bytes it spans in reading order, or its only byte twice.
    #[allow(clippy::cast_possible_truncation)] // indices below 16
    const fn spread(bit: usize, msb: bool) -> [u8; 16] {
        let mut t = [0; 16];
        let mut i = 0;
        while i < 8 {
            let (byte, _, spans) = pair(bit, i % 4);
            let first = (i / 4 * bit + byte) as u8;
            let second = first + spans as u8;
            (t[2 * i], t[2 * i + 1]) = if msb {
                (second, first)
            } else {
                (first, second)
            };
            i += 1;
        }
        t
    }

    /// Where the word of [`spread`] holds the first and second symbol of pair
    /// `j`: the bit to shift to 0 for the first, to 8 for the second.
    const fn positions(bit: usize, msb: bool, j: usize) -> (usize, usize) {
        let (_, at, spans) = pair(bit, j);
        if !msb {
            (at, at + bit)
        } else if spans {
            (16 - at - bit, 16 - at - 2 * bit)
        } else {
            (16 - at - bit, 8 - at - 2 * bit)
        }
    }

    /// `pmulhuw` shifts one symbol of each word right to its low byte,
    /// `pmullw` the other left to the high one. The left one is the pair's
    /// second symbol, or least significant bit first, where that would take a
    /// right shift, the first.
    #[cfg(target_feature = "sse2")]
    pub(crate) struct Split {
        pub spread: [u8; 16],
        pub right_mask: [u16; 4],
        pub right: [u16; 4],
        pub left_mask: [u16; 4],
        pub left: [u16; 4],
    }

    #[cfg(target_feature = "sse2")]
    impl Split {
        pub(crate) const fn new(bit: usize, msb: bool) -> Self {
            let mut s = Self {
                spread: spread(bit, msb),
                right_mask: [0; 4],
                right: [0; 4],
                left_mask: [0; 4],
                left: [0; 4],
            };
            let mask = (1 << bit) - 1;
            let mut j = 0;
            while j < 4 {
                let (first, second) = positions(bit, msb, j);
                let (right, left) = if msb {
                    (first, second)
                } else {
                    (second, first)
                };
                s.right_mask[j] = mask << right;
                // The extra 1 only adds bits that `pmulhuw` drops, and keeps
                // LLVM from turning powers of two into slower shifts.
                s.right[j] = 1 << (16 - right) | 1;
                s.left_mask[j] = mask << left;
                s.left[j] = 1 << (8 - left);
                j += 1;
            }
            s
        }
    }

    /// Byte shuffle swapping each word's bytes: least significant bit first,
    /// [`Split`] leaves the second symbol before the first.
    #[cfg(target_feature = "sse2")]
    pub(crate) static SWAP: [u8; 16] = [1, 0, 3, 2, 5, 4, 7, 6, 9, 8, 11, 10, 13, 12, 15, 14];

    /// `ushl` takes a signed shift per lane, so each symbol gets its own.
    #[cfg(target_arch = "aarch64")]
    pub(crate) struct Split {
        pub spread: [u8; 16],
        pub first: [i16; 8],
        pub second: [i16; 8],
    }

    #[cfg(target_arch = "aarch64")]
    impl Split {
        #[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)] // below 16
        const fn new(bit: usize, msb: bool) -> Self {
            let mut s = Self {
                spread: spread(bit, msb),
                first: [0; 8],
                second: [0; 8],
            };
            let mut j = 0;
            while j < 8 {
                let (first, second) = positions(bit, msb, j % 4);
                s.first[j] = -(first as i16);
                s.second[j] = 8 - second as i16;
                j += 1;
            }
            s
        }
    }

    #[cfg(target_arch = "aarch64")]
    pub(crate) static SPLIT: ByEncoding<Split> = by_encoding!(Split::new);
}

/// Merges a group's 8 values by two multiply-adds, each joining neighbours,
/// into two halves of `4 * bit` bits in 32-bit lanes.
///
/// For an odd width a half ends mid-byte. The one with the group's upper bits
/// is then shifted 4 further, so that the middle byte is an OR of a byte of
/// each half.
#[cfg(not(target_arch = "aarch64"))]
pub(super) struct Merge {
    #[cfg(target_feature = "sse2")]
    pub pairs: [u8; 2],
    pub halves: [u16; 4],
    /// Byte shuffle laying out two groups from their halves.
    pub pack: [u8; 16],
    /// The other half's part of the middle byte, all else reading 0.
    pub middle: [u8; 16],
}

#[cfg(not(target_arch = "aarch64"))]
impl Merge {
    #[allow(clippy::cast_possible_truncation)] // indices below 16
    pub(super) const fn new(bit: usize, msb: bool) -> Self {
        let odd = bit % 2;
        let (upper, lower) = (1 << (2 * bit), 1);
        let shift = 4 * odd;
        // Bytes a half spans.
        let half = bit.div_ceil(2);

        let mut pack = [0x80; 16];
        let mut middle = [0x80; 16];
        let mut i = 0;
        while i < 2 * bit {
            let (group, byte) = (i / bit, i % bit);
            // The halves are at bytes 0 and 4 of each qword. Little-endian
            // lanes hold a half least significant byte first.
            let from = if byte < half {
                if msb { half - 1 - byte } else { byte }
            } else if msb {
                4 + bit - 1 - byte
            } else {
                4 + byte - (bit - half)
            };
            pack[i] = (8 * group + from) as u8;
            if odd == 1 && byte == half - 1 {
                middle[i] = (8 * group + 4 + if msb { half - 1 } else { 0 }) as u8;
            }
            i += 1;
        }

        Self {
            #[cfg(target_feature = "sse2")]
            pairs: if msb { [1 << bit, 1] } else { [1, 1 << bit] },
            halves: if msb {
                [upper << shift, lower << shift, upper, lower]
            } else {
                [lower, upper, lower << shift, upper << shift]
            },
            pack,
            middle,
        }
    }
}

#[cfg(not(target_arch = "aarch64"))]
pub(super) static MERGE: ByEncoding<Merge> = by_encoding!(Merge::new);

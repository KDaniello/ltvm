//! A number of TVM.
//!
//! The machine counts in 257 bits, the sign included, and Rust has no type so
//! wide. The code of a contract can hold a longer number yet, of up to 259
//! bits. The machine fails on it, but it is written there and has to be shown.
//! So a number here has 320 bits: five words of 64.
//!
//! ```text
//! words     lowest              …  highest
//!  5        0000000000000005    …  0000000000000000
//! -5        fffffffffffffffb    …  ffffffffffffffff
//! ```
//!
//! A negative number opens with ones, as it does in the code of a contract.
//! That form is called two's complement.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{cmp::Ordering, fmt};

/// Four hold 256 bits, one less than the machine needs.
const WORDS: usize = 5;
/// Printing takes so many decimal digits at once: a word holds no more.
const CHUNK_DIGITS: u32 = 19;
const CHUNK: u64 = 10_u64.pow(CHUNK_DIGITS);

/// A whole number with a sign.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Int {
    /// The lowest one first.
    words: [u64; WORDS],
}

impl Int {
    /// Reads digits, with a minus before them or without. None if there is
    /// anything else, or if the number takes more than 320 bits.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let negative = text.strip_prefix('-');
        let digits = negative.unwrap_or(text);
        if digits.is_empty() {
            return None;
        }
        let mut words = [0_u64; WORDS];
        for digit in digits.chars() {
            let mut carry = u64::from(digit.to_digit(10)?);
            for word in &mut words {
                (*word, carry) = word.carrying_mul(10, carry);
            }
            if carry != 0 {
                return None;
            }
        }
        let number = Self { words };
        if number.is_negative() {
            return None;
        }
        Some(if negative.is_some() {
            Self {
                words: negated(words),
            }
        } else {
            number
        })
    }

    /// Writes so many bits after the lowest one. A long number is read this
    /// way, piece by piece. There must be room: 320 bits, the sign included.
    #[must_use]
    pub fn append(self, bits: u64, count: u32) -> Self {
        assert!(count <= u64::BITS, "a piece has no more than 64 bits");
        assert!(bits.unbounded_shr(count) == 0, "a piece fits its length");
        let mut carry = bits;
        let words = self.words.map(|word| {
            let moved = word.unbounded_shl(count) | carry;
            carry = word.unbounded_shr(u64::BITS - count);
            moved
        });
        let longer = Self { words };
        // Only copies of the sign may be pushed out at the top.
        let sign = if self.is_negative() { u64::MAX } else { 0 };
        let copies = sign.unbounded_shr(u64::BITS - count);
        let is_whole = carry == copies && longer.is_negative() == self.is_negative();
        assert!(is_whole, "a number has no more than 320 bits");
        longer
    }

    /// The same number, if it is short enough.
    #[must_use]
    pub fn to_i64(self) -> Option<i64> {
        let [lowest, ..] = self.words;
        let short = lowest.cast_signed();
        (Self::from(short) == self).then_some(short)
    }

    #[must_use]
    pub fn is_negative(self) -> bool {
        let [.., highest] = self.words;
        highest.cast_signed() < 0
    }

    /// How many bits it takes, the sign included.
    pub(crate) fn bits(self) -> u32 {
        let sign = if self.is_negative() { u64::MAX } else { 0 };
        let mut taken = 0;
        for (word, start) in self.words.iter().zip((0..).step_by(64)) {
            if *word != sign {
                taken = start + (word ^ sign).bit_width();
            }
        }
        taken + 1
    }

    /// The lowest bits, so many of them, in pieces from the highest.
    pub(crate) fn pieces(self, bits: u32) -> impl Iterator<Item = (u64, usize)> {
        let [first, second, third, fourth, last] = self.words;
        let words = [
            (last, 256),
            (fourth, 192),
            (third, 128),
            (second, 64),
            (first, 0),
        ];
        words.into_iter().filter_map(move |(word, start)| {
            let count = bits.checked_sub(start)?.min(u64::BITS);
            let piece = word & u64::MAX.unbounded_shr(u64::BITS - count);
            Some((piece, usize::try_from(count).expect("64 bits are few")))
        })
    }

    /// The number without its sign.
    fn magnitude(self) -> [u64; WORDS] {
        if self.is_negative() {
            negated(self.words)
        } else {
            self.words
        }
    }
}

impl From<i64> for Int {
    fn from(number: i64) -> Self {
        let sign = if number < 0 { u64::MAX } else { 0 };
        let mut words = [sign; WORDS];
        let [lowest, ..] = &mut words;
        *lowest = number.cast_unsigned();
        Self { words }
    }
}

/// As numbers, not as words.
impl Ord for Int {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |number: &Self| {
            let [low @ .., top] = number.words;
            let [first, second, third, fourth] = low;
            (top.cast_signed(), [fourth, third, second, first])
        };
        key(self).cmp(&key(other))
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Int {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(short) = self.to_i64() {
            return fmt::Display::fmt(&short, out);
        }
        let mut rest = self.magnitude();
        let mut chunks = Vec::new();
        while rest != [0; WORDS] {
            chunks.push(cut_chunk(&mut rest));
        }
        let mut digits: String = chunks.pop().unwrap_or(0).to_string();
        let width = usize::try_from(CHUNK_DIGITS).expect("19 fits");
        digits.extend(chunks.iter().rev().map(|chunk| format!("{chunk:0width$}")));
        out.pad_integral(!self.is_negative(), "", &digits)
    }
}

/// The words mean nothing to a reader, so the number itself is shown.
impl fmt::Debug for Int {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

/// The number with the other sign.
fn negated(words: [u64; WORDS]) -> [u64; WORDS] {
    let mut carry = true;
    words.map(|word| {
        let (negated, is_over) = (!word).overflowing_add(u64::from(carry));
        carry = is_over;
        negated
    })
}

/// Takes the last 19 decimal digits off. It is long division, a word at a time
/// from the highest.
fn cut_chunk(words: &mut [u64; WORDS]) -> u64 {
    let divisor = u128::from(CHUNK);
    let mut rest = 0;
    for word in words.iter_mut().rev() {
        let part = rest << u64::BITS | u128::from(*word);
        *word = u64::try_from(part / divisor).expect("the rest is less than the divisor");
        rest = part % divisor;
    }
    u64::try_from(rest).expect("the divisor is a word")
}

//! Bits on their own, copied out of a cell.
//!
//! They are written the way TON writes them, in hexadecimal digits of four
//! bits. If the last digit is not full, a one and then zeros fill it up, and
//! `_` after it tells so:
//!
//! ```text
//! 1010 1011     x{AB}
//! 1010 11       x{AE_}      11 is followed by 1 0
//! ```

use alloc::vec::Vec;
use core::fmt;

const DIGIT_BITS: usize = 4;

/// Any number of bits, the first one highest in its byte.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bits {
    /// No more bytes than it takes. The bits that are left over are zeros.
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    /// The first bits of these bytes. None if there are not so many.
    #[must_use]
    pub fn new(mut bytes: Vec<u8>, count: usize) -> Option<Self> {
        if count > bytes.len() * 8 {
            return None;
        }
        bytes.truncate(count.div_ceil(8));
        let left_over = bytes.len() * 8 - count;
        if let Some(last) = bytes.last_mut() {
            *last = *last >> left_over << left_over;
        }
        Some(Self { bytes, count })
    }

    /// Reads what is written as TON writes it: `x{AE_}`. None if it is not so.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix("x{")?.strip_suffix('}')?;
        let filled = digits.strip_suffix('_');
        let mut bits = Self::default();
        for digit in filled.unwrap_or(digits).chars() {
            bits.append(u64::from(digit.to_digit(16)?), DIGIT_BITS);
        }
        if filled.is_none() {
            return Some(bits);
        }
        // The last one was put there to fill the digit up, with the zeros after it.
        let mut bytes = bits.bytes.iter().enumerate();
        let (place, last) = bytes.rfind(|(_, byte)| **byte != 0)?;
        let zeros = usize::try_from(last.trailing_zeros()).ok()?;
        let count = place * 8 + 7 - zeros;
        Self::new(bits.bytes, count)
    }

    /// Writes so many bits at the end, the highest of the number first. No more
    /// than 64 may be written at once, and the number must fit.
    pub fn append(&mut self, number: u64, count: usize) {
        assert!(count <= 64, "a number has no more than 64 bits");
        let mut left = count;
        while left > 0 {
            let room = 8 - self.count % 8;
            if room == 8 {
                self.bytes.push(0);
            }
            let taken = left.min(room);
            left -= taken;
            let part = number >> left & ((1 << taken) - 1);
            let part = u8::try_from(part).expect("no more than a byte was taken");
            let last = self.bytes.last_mut().expect("there is room for a bit");
            *last |= part << (room - taken);
            self.count += taken;
        }
    }

    /// Writes other bits at the end.
    pub fn extend(&mut self, other: &Self) {
        self.bytes.reserve(other.bytes.len());
        if self.count.is_multiple_of(8) {
            self.bytes.extend(&other.bytes);
            self.count += other.count;
            return;
        }
        let mut left = other.count;
        for byte in &other.bytes {
            let present = left.min(8);
            self.append(u64::from(byte >> (8 - present)), present);
            left -= present;
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }
}

impl fmt::Display for Bits {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.bytes.iter().flat_map(|byte| [byte >> 4, byte & 0xF]);
        write!(formatter, "x{{")?;
        for (place, digit) in digits.take(self.count.div_ceil(DIGIT_BITS)).enumerate() {
            match self.count - place * DIGIT_BITS {
                bits @ 1..DIGIT_BITS => {
                    let filled = digit | 1 << (DIGIT_BITS - 1 - bits);
                    write!(formatter, "{filled:X}_")?;
                }
                _ => write!(formatter, "{digit:X}")?,
            }
        }
        write!(formatter, "}}")
    }
}

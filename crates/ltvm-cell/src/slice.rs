//! A place in a cell, from which its bits and references are taken in order.
//!
//! Code in a cell is not split into bytes: an instruction may take 13 bits
//! and the next one start in the middle of a byte. A slice therefore counts
//! bits. References lie apart from the bits and are counted apart.
//!
//! A slice need not reach the end of its cell. An instruction can carry other
//! code within its own bits, and a slice of that code ends where it ends:
//!
//! ```text
//! 92 7778 78      pushcont of two bytes, and then the code goes on
//!    └──┘         the slice of the inner code: bits 8 to 24 of 32
//! ```
//!
//! The name is that of TVM, where a slice is the same thing.

use alloc::vec::Vec;

use crate::{
    bits::Bits,
    tree::{Cell, CellId},
};

const NUMBER_BITS: usize = 64;

/// A part of a cell, or what is left of it. A copy goes its own way: taking
/// from one does not move the other.
#[derive(Clone, Copy, Debug)]
pub struct Slice<'a> {
    cell: &'a Cell,
    bits: Span,
    refs: Span,
}

/// From the first one to the last. The end itself is not a part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl<'a> Slice<'a> {
    /// The whole cell, with nothing taken yet.
    #[must_use]
    pub fn new(cell: &'a Cell) -> Self {
        let whole = |end| Span { start: 0, end };
        Self {
            cell,
            bits: whole(cell.bits),
            refs: whole(cell.refs.len()),
        }
    }

    /// Where the bits that are left lie in the cell.
    #[must_use]
    pub fn bits(self) -> Span {
        self.bits
    }

    /// Where the references that are left lie among those of the cell.
    #[must_use]
    pub fn refs(self) -> Span {
        self.refs
    }

    #[must_use]
    pub fn bits_left(self) -> usize {
        self.bits.end - self.bits.start
    }

    #[must_use]
    pub fn refs_left(self) -> usize {
        self.refs.end - self.refs.start
    }

    /// The next bits as a number, the highest bit first, without taking them.
    /// None if fewer are left. No more than 64 may be asked for.
    #[must_use]
    pub fn peek(self, count: usize) -> Option<u64> {
        assert!(count <= NUMBER_BITS, "a number has no more than 64 bits");
        if count > self.bits_left() {
            return None;
        }
        let mut place = self.bits.start;
        let end = place + count;
        let mut number = 0;
        while place < end {
            let room = 8 - place % 8;
            let taken = room.min(end - place);
            let part = self.byte_of(place) >> (room - taken) & ((1 << taken) - 1);
            number = number << taken | part;
            place += taken;
        }
        Some(number)
    }

    /// Takes the next bits as a number. If fewer are left, none are taken.
    pub fn take(&mut self, count: usize) -> Option<u64> {
        let number = self.peek(count)?;
        self.bits.start += count;
        Some(number)
    }

    /// Takes the next reference, or none if all are taken.
    pub fn take_ref(&mut self) -> Option<CellId> {
        if self.refs_left() == 0 {
            return None;
        }
        let id = self.cell.refs.get(self.refs.start);
        self.refs.start += 1;
        Some(*id.expect("a slice lies within its cell"))
    }

    /// Takes the next bits and references as a slice of their own. If fewer
    /// are left, nothing is taken.
    pub fn take_slice(&mut self, bits: usize, refs: usize) -> Option<Self> {
        if bits > self.bits_left() || refs > self.refs_left() {
            return None;
        }
        Some(Self {
            cell: self.cell,
            bits: self.bits.cut(bits),
            refs: self.refs.cut(refs),
        })
    }

    /// Without the last bit `1` and the zeros after it: they mark where data
    /// ends if its length is not told. If all bits are zeros, none are left.
    #[must_use]
    pub fn without_marker(self) -> Self {
        let places = self.bits.start..self.bits.end;
        let marker = places.rev().find(|place| self.bit(*place) == 1);
        let bits = Span {
            start: self.bits.start,
            end: marker.unwrap_or(self.bits.start),
        };
        Self { bits, ..self }
    }

    /// Copies the bits that are left.
    #[must_use]
    pub fn to_bits(mut self) -> Bits {
        let count = self.bits_left();
        let mut bytes = Vec::with_capacity(count.div_ceil(8));
        while self.bits_left() > 0 {
            let present = self.bits_left().min(8);
            let bits = self.take(present).expect("no more is taken than is left");
            bytes.push(u8::try_from(bits << (8 - present)).expect("8 bits are a byte"));
        }
        Bits::new(bytes, count).expect("every bit is copied")
    }

    /// Places are counted from the highest bit of the first byte.
    fn bit(self, place: usize) -> u64 {
        self.byte_of(place) >> (7 - place % 8) & 1
    }

    /// The byte that the bit at this place lies in.
    fn byte_of(self, place: usize) -> u64 {
        let found = self.cell.data.get(place / 8);
        u64::from(*found.expect("every bit of a cell lies in its data"))
    }
}

impl Span {
    /// Takes so many from the start and gives them as a span of their own.
    fn cut(&mut self, count: usize) -> Self {
        let start = self.start;
        self.start += count;
        Self {
            start,
            end: self.start,
        }
    }
}

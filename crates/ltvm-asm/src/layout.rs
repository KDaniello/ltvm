//! What follows the code of an instruction in the bytecode.
//!
//! An instruction opens with its code. Its operands come right after, one
//! by one, and almost each takes a fixed number of bits:
//!
//! ```text
//! F2E064 = 1111001011100 00001100100
//!          throwifnot    100          [number(11)]
//!
//! A6FB   = 10100110 11111011
//!          addint   -5                [signed(8)]
//!
//! 5202   = 01010010 0000 0010
//!          puxc     s0   s1           [stack(4), stack(4).plus(-1)]
//! ```
//!
//! What is written is not always what is meant. `puxc` has 2 in its bits and
//! means `s1`, so the difference stands in the table, once for both ways:
//! reading adds it and writing takes it away.
//!
//! # Long numbers
//!
//! Only `PUSHINT_LONG` has one. It says its own length `l` in 5 bits, and then
//! `8 * l + 19` bits hold the number, from 19 to 259 of them:
//!
//! ```text
//! 82000005 = 10000010 00000 0000000000000000101
//!            code     l = 0 5 in 19 bits        [Long]
//! ```
//!
//! # Data and code inside an instruction
//!
//! An instruction can carry a run of bits and references. It first tells how
//! many references there are, if there can be any, and then how many whole
//! bytes. The number of bits over those bytes is always the same:
//!
//! ```text
//! 8B1AA8 = 10001011 0001 10101010 1000
//!          code     1 byte and 4 bits      [data(4, 4)]
//!
//! 927778 = 1001 0010 0111011101111000
//!          code 2 bytes                    [code(4)]
//! ```
//!
//! Data can be of any length and not only of so many. So a one is written after
//! it, then zeros, and they are no part of it: `8B1AA8` carries `AA`. That is
//! what the bits over the bytes are for. Code needs none: it takes the bytes
//! whole.

/// The longest number the machine writes as a field.
const NUMBER_BITS_MAX: u8 = 32;
/// The machine names no deeper places in its code.
const STACK_BITS_MAX: u8 = 8;
/// How many bits hold the `l` of a long number.
pub(crate) const LONG_LENGTH_BITS: u8 = 5;
/// The greatest `l`. The next one belongs to no instruction.
const LONG_LENGTH_MAX: u32 = 30;
/// How many bits tell the length of a text.
pub(crate) const TEXT_LENGTH_BITS: u8 = 4;
/// How many bits tell a register, and the greatest of them.
pub(crate) const REGISTER_BITS: u8 = 4;
const REGISTER_MAX: u32 = 7;

/// One operand of an instruction, as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Number(Field),
    /// A number with a sign that says its own length.
    Long,
    /// A place on the stack.
    Stack(Field),
    /// The same, but it lies deeper than the place before it. Other bits are
    /// no instruction.
    Deeper(Field),
    /// A control register.
    Register,
    /// The next reference of the cell. Takes no bits.
    Cell,
    /// The same, but the cell is code.
    CodeRef,
    /// Bits and references that follow in the same cell.
    Data(Run),
    /// The same, but they are code.
    Code(Run),
    /// Bytes to be printed, at least one. The length written is one less.
    Text,
}

/// Some bits, and how to get from them to what they mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub bits: u8,
    /// The bits hold a number from `from` to `to`. The codes outside belong
    /// to other instructions or to none.
    pub from: u32,
    pub to: u32,
    /// The least number the bits can mean: -128 if 8 of them have a sign.
    pub least: i32,
    /// What to add to that number to get the meaning.
    pub plus: i16,
}

/// How a run of bits and references tells its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The number of references. If there is no such field, there are none.
    pub refs: Option<Field>,
    /// How many bits hold the number of whole bytes.
    pub length_bits: u8,
    /// How many bits there are over the whole bytes. If there are any, the
    /// data ends before the last `1`.
    pub extra: u8,
}

impl Layout {
    /// The bits it opens with, if there are any. What comes after them depends
    /// on them if it is a long number, a run or a text.
    pub(crate) const fn field(self) -> Option<Field> {
        match self {
            Self::Number(field) | Self::Stack(field) | Self::Deeper(field) => Some(field),
            Self::Long => Some(Field {
                to: LONG_LENGTH_MAX,
                ..field(LONG_LENGTH_BITS)
            }),
            Self::Register => Some(Field {
                to: REGISTER_MAX,
                ..field(REGISTER_BITS)
            }),
            Self::Data(run) | Self::Code(run) => match run.refs {
                Some(refs) => Some(refs),
                None => Some(field(run.length_bits)),
            },
            Self::Text => Some(field(TEXT_LENGTH_BITS)),
            Self::Cell | Self::CodeRef => None,
        }
    }

    /// Narrows what may stand in the bits, whatever they mean.
    pub(crate) const fn within(self, from: u32, to: u32) -> Self {
        let field = self.field().expect("a reference has no limits");
        self.with(Field { from, to, ..field })
    }

    pub(crate) const fn least(self, least: i32) -> Self {
        let field = self.field().expect("a reference is not a number");
        self.with(Field { least, ..field })
    }

    pub(crate) const fn plus(self, plus: i16) -> Self {
        let field = self.field().expect("a reference is not a number");
        self.with(Field { plus, ..field })
    }

    const fn with(self, field: Field) -> Self {
        match self {
            Self::Number(_) => Self::Number(field),
            Self::Stack(_) => Self::Stack(field),
            Self::Deeper(_) => Self::Deeper(field),
            Self::Long
            | Self::Register
            | Self::Cell
            | Self::CodeRef
            | Self::Data(_)
            | Self::Code(_)
            | Self::Text => panic!("it has no field to change"),
        }
    }

    /// Puts a number of references before the length of a run.
    pub(crate) const fn refs(self, count: Self) -> Self {
        let refs = count.field();
        match self {
            Self::Data(run) => Self::Data(Run { refs, ..run }),
            Self::Code(run) => Self::Code(Run { refs, ..run }),
            Self::Number(_)
            | Self::Long
            | Self::Stack(_)
            | Self::Deeper(_)
            | Self::Register
            | Self::Cell
            | Self::CodeRef
            | Self::Text => panic!("only a run has references"),
        }
    }

    /// Whether every value it allows fits into an [`Operand`](crate::Operand).
    pub(crate) const fn fits(self) -> bool {
        match self {
            Self::Number(field) => field.is_whole(NUMBER_BITS_MAX),
            // A place is only ever moved up, past what the command has put.
            Self::Stack(field) | Self::Deeper(field) => {
                field.is_whole(STACK_BITS_MAX) && field.least == 0 && field.plus <= 0
            }
            Self::Data(run) => run.is_whole(),
            Self::Code(run) => run.is_whole() && run.extra == 0,
            Self::Long | Self::Register | Self::Cell | Self::CodeRef | Self::Text => true,
        }
    }
}

impl Field {
    /// What the bits mean. Numbers go up from zero, and those that would be
    /// too great are the negative ones.
    pub(crate) fn meaning(self, written: u32) -> i64 {
        let count = i64::from(greatest(self.bits)) + 1;
        let above_the_greatest = count + i64::from(self.least);
        let written = i64::from(written);
        let number = if written < above_the_greatest {
            written
        } else {
            written - count
        };
        number + i64::from(self.plus)
    }

    /// The bits that mean this number. None if there are none, or if they
    /// belong to another instruction.
    pub(crate) fn written(self, meaning: i64) -> Option<u32> {
        let count = i64::from(greatest(self.bits)) + 1;
        let written = meaning.checked_sub(i64::from(self.plus))?;
        let written = u32::try_from(written.rem_euclid(count)).ok()?;
        let is_own = (self.from..=self.to).contains(&written);
        (is_own && self.meaning(written) == meaning).then_some(written)
    }

    pub(crate) const fn is_limited(self) -> bool {
        self.from != 0 || self.to != greatest(self.bits)
    }

    const fn is_whole(self, bits_max: u8) -> bool {
        self.bits <= bits_max
            && self.from <= self.to
            && self.to <= greatest(self.bits)
            && least_with_sign(self.bits) <= self.least
            && self.least <= 0
    }
}

impl Run {
    /// The bits before the data itself.
    pub(crate) fn head_bits(self) -> usize {
        let refs = self.refs.map_or(0, |field| usize::from(field.bits));
        refs + usize::from(self.length_bits)
    }

    /// Whether it fits into a cell: 1023 bits and 4 references.
    const fn is_whole(self) -> bool {
        let refs_fit = match self.refs {
            Some(refs) => match refs.plus {
                0 => refs.is_whole(3) && refs.to <= 4,
                1 => refs.is_whole(3) && refs.to <= 3,
                _ => false,
            },
            None => true,
        };
        refs_fit && self.length_bits <= 7 && self.extra < 8
    }
}

/// How many bits a long number takes after its `l`.
pub(crate) fn long_bits(length: u16) -> u16 {
    8 * length + 19
}

/// A number that takes this many bits.
pub(crate) const fn number(bits: u8) -> Layout {
    Layout::Number(field(bits))
}

/// The same, but the first bit is the sign.
pub(crate) const fn signed(bits: u8) -> Layout {
    number(bits).least(least_with_sign(bits))
}

/// A place on the stack that takes this many bits.
pub(crate) const fn stack(bits: u8) -> Layout {
    Layout::Stack(field(bits))
}

/// The same for a place that lies deeper than the one before it.
pub(crate) const fn deeper(bits: u8) -> Layout {
    Layout::Deeper(field(bits))
}

/// Data whose length in bytes takes this many bits, with `extra` bits over
/// the whole bytes.
pub(crate) const fn data(length_bits: u8, extra: u8) -> Layout {
    Layout::Data(Run {
        refs: None,
        length_bits,
        extra,
    })
}

/// Code whose length in bytes takes this many bits.
pub(crate) const fn code(length_bits: u8) -> Layout {
    Layout::Code(Run {
        refs: None,
        length_bits,
        extra: 0,
    })
}

const fn field(bits: u8) -> Field {
    Field {
        bits,
        from: 0,
        to: greatest(bits),
        least: 0,
        plus: 0,
    }
}

/// The greatest number that so many bits hold, from 1 to 32 of them.
const fn greatest(bits: u8) -> u32 {
    u32::MAX >> (NUMBER_BITS_MAX - bits)
}

/// The least number that they hold if the first one is the sign.
const fn least_with_sign(bits: u8) -> i32 {
    i32::MIN >> (NUMBER_BITS_MAX - bits)
}

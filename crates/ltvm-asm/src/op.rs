//! An instruction of TVM and what is true of it wherever it stands.

use core::{cmp::Ordering, ops::RangeInclusive};

use crate::{
    code::Operand,
    effect::Effect,
    int::Int,
    layout::{Field, Layout},
    operand::find_misfit,
    operations::arithmetic,
    touch::{Parts, Touch},
};

/// The machine looks at this many bits to tell an instruction.
pub(crate) const WINDOW_BITS: u8 = 24;

/// One instruction. Its code in bytecode tells it from all the others.
///
/// It is written down once in the table, and this only leads there: a contract
/// holds tens of thousands of them.
#[derive(Clone, Copy, Debug, Eq)]
pub struct Op(&'static Row);

/// What the table tells of an instruction.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Row {
    code: u32,
    bits: u8,
    name: &'static str,
    layout: &'static [Layout],
    effect: Effect,
    touch: Touch,
    since: Version,
    /// All that 24 bits can be where it starts.
    first: u32,
    last: u32,
}

/// A version of the machine. The network raises it to add instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u8);

impl Op {
    /// Those that push a number written into them, the shortest first.
    pub const PUSHES: [Self; 4] = [
        arithmetic::PUSHINT_4,
        arithmetic::PUSHINT_8,
        arithmetic::PUSHINT_16,
        arithmetic::PUSHINT_LONG,
    ];

    pub(crate) const fn new(row: &'static Row) -> Self {
        Self(row)
    }

    /// The shortest instruction that pushes the number. If none can hold it, the
    /// longest one.
    #[must_use]
    pub fn pushing(number: Int) -> Self {
        let mut pushes = Self::PUSHES.into_iter();
        let shortest = pushes.find(|op| op.misfit(&[Operand::Number(number)]).is_none());
        shortest.unwrap_or(arithmetic::PUSHINT_LONG)
    }

    /// The bits an instruction opens with. What is written into it follows.
    #[must_use]
    pub fn code(self) -> u32 {
        self.0.code
    }

    /// The length of [`Op::code`].
    #[must_use]
    pub fn bits(self) -> u8 {
        self.0.bits
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        self.0.name
    }

    /// The operands that follow the code, in order.
    #[must_use]
    pub fn layout(self) -> &'static [Layout] {
        self.0.layout
    }

    /// The first operand that the instruction has no place for. It may be of
    /// another kind, too great, missing, or one too many.
    #[must_use]
    pub fn misfit(self, operands: &[Operand]) -> Option<usize> {
        find_misfit(self.0.layout, operands)
    }

    #[must_use]
    pub fn effect(self) -> Effect {
        self.0.effect
    }

    /// What it does besides taking values and giving others.
    #[must_use]
    pub fn touch(self) -> Touch {
        self.0.touch
    }

    /// The first version that runs it, zero if all of them do. An older one
    /// fails on it with exit code 6.
    #[must_use]
    pub fn since(self) -> Version {
        self.0.since
    }

    /// All values that 24 bits can have where this instruction starts. No
    /// two instructions share one: such a table does not compile.
    #[must_use]
    pub const fn codes(self) -> RangeInclusive<u32> {
        self.0.first..=self.0.last
    }
}

impl Row {
    /// The table is built by the compiler, so a wrong row does not compile.
    pub(crate) const fn new(
        code: u32,
        bits: u8,
        name: &'static str,
        layout: &'static [Layout],
        effect: Effect,
        since: Version,
    ) -> Self {
        assert!(bits <= WINDOW_BITS, "a code is no longer than the window");
        assert!(code < 1 << bits, "a code fits its length");
        assert!(effect.fits(layout), "the effect fits the operands");
        let mut rest = layout;
        let mut end = bits;
        while let Some((part, after)) = rest.split_first() {
            assert!(part.fits(), "an operand fits its type");
            if let Some(field) = part.field() {
                let is_first = end == bits;
                end += field.bits;
                let is_seen = is_first && end <= WINDOW_BITS;
                assert!(is_seen || !field.is_limited(), "the window tells limits");
            }
            rest = after;
        }
        let (first, last) = codes(code, bits, layout);
        Self {
            code,
            bits,
            name,
            layout,
            effect,
            touch: Touch::of(effect),
            since,
            first,
            last,
        }
    }

    /// With what the row tells itself in place of what follows from the effect.
    pub(crate) const fn touching(self, reads: Parts, writes: Parts) -> Self {
        let touch = Touch {
            reads,
            writes,
            ..self.touch
        };
        Self { touch, ..self }
    }

    /// As a row tells that says `is never_failing`.
    pub(crate) const fn never_failing(self) -> Self {
        let touch = Touch {
            can_fail: false,
            ..self.touch
        };
        Self { touch, ..self }
    }
}

/// By the code: no two instructions share one.
impl PartialEq for Op {
    fn eq(&self, other: &Self) -> bool {
        (self.0.code, self.0.bits) == (other.0.code, other.0.bits)
    }
}

/// By the codes, of which no two instructions share one.
impl Ord for Op {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.first.cmp(&other.0.first)
    }
}

impl PartialOrd for Op {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The first and the last value of 24 bits that open with the code and what the
/// operands allow after it.
const fn codes(code: u32, bits: u8, layout: &[Layout]) -> (u32, u32) {
    let (first, last, bits) = match first_field(layout) {
        Some(field) if field.is_limited() => (
            code << field.bits | field.from,
            code << field.bits | field.to,
            bits + field.bits,
        ),
        Some(_) | None => (code, code, bits),
    };
    let rest = WINDOW_BITS - bits;
    (first << rest, ((last + 1) << rest) - 1)
}

const fn first_field(layout: &[Layout]) -> Option<Field> {
    let mut rest = layout;
    while let Some((part, after)) = rest.split_first() {
        if let Some(field) = part.field() {
            return Some(field);
        }
        rest = after;
    }
    None
}

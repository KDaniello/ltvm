//! What an instruction does to the stack.
//!
//! ```text
//! ldu    1 -> 2                                takes a value, gives two new ones
//! xchg2  [swap(s(1), FIRST), swap(s(0), SECOND)]    only moves what is there
//! ```
//!
//! # Moves
//!
//! An instruction that only rearranges the stack is written as steps, and
//! `FIRST` is its first operand. Every step counts places from the value that
//! was the top before the instruction. A copy goes above it, to `s(-1)`, and
//! the next one to `s(-2)`:
//!
//! ```text
//! puxc s2, s0       places     2  1  0 -1
//!                              a  b  c
//! copy(FIRST)                  a  b  c  a
//! swap(s(-1), s(0))            a  b  a  c
//! swap(s(-1), SECOND)          a  b  c  a
//! ```
//!
//! A step that works on several values at once is always the last.
//!
//! # Two outcomes
//!
//! A quiet instruction does not fail but tells by the number on top how it
//! went, and leaves a different number of values. `-1` mostly means that all
//! went well, but for one that stores it means that it did not:
//!
//! ```text
//! lduq   1 -> 2 or 1       x s -1      or  s 0
//! stbq   2 -> 2 or 1       b b' -1     or  b 0
//! ```

use crate::{code::Operand, layout::Layout, value::Type};

pub(crate) const FIRST: Amount = Amount::Operand(0);
pub(crate) const SECOND: Amount = Amount::Operand(1);
pub(crate) const THIRD: Amount = Amount::Operand(2);
/// The code that is the first operand, or the second.
pub(crate) const HERE: Source = Source::Operand(0);
pub(crate) const THERE: Source = Source::Operand(1);

/// What becomes of the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Takes these values from the top and puts new ones there. The last one is
    /// the top.
    Fixed {
        takes: &'static [Type],
        gives: &'static [Type],
    },
    /// The same, but one of the numbers is an operand.
    Counted { takes: Many, gives: Many },
    /// Takes a number from the top, so many values under it, and `under` that
    /// lie deeper. An operand of 255 stands for a second number, which is taken
    /// first.
    Gathered {
        under: &'static [Type],
        each: Type,
        gives: &'static [Type],
    },
    /// Takes these values. Then puts either `yes` and `-1` above them, or `no`
    /// and `0`.
    Either {
        takes: &'static [Type],
        yes: &'static [Type],
        no: &'static [Type],
    },
    /// Looks at the number on top. If it is as `when` tells, puts so many nulls
    /// under it and `under` more values.
    Nulls { count: u8, when: When, under: u8 },
    /// Goes elsewhere, or changes where the code will go.
    Control(Control),
    /// Makes no new values, only moves, copies and drops those that are there.
    Moves(&'static [Move]),
    /// Something else, and the table does not tell what.
    Undescribed,
}

/// Several values of one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Many {
    pub count: Amount,
    pub each: Type,
}

/// How an instruction steers the machine. What `c0` to `c3` are for is told in
/// [`control`](crate::control).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Go(When, Way),
    /// Takes a number and calls one of two codes: `yes` if it is not zero.
    Choose {
        yes: Source,
        no: Source,
    },
    /// Takes a number and returns to `c0` if it is not zero, to `c1` if it is.
    ReturnEither,
    Loop(Cycle, Source, Leaving),
    /// Fails. The code of the error is an operand or is taken from the top.
    /// `takes` tells how many values are taken in all.
    Throw {
        takes: u8,
        code: Source,
    },
    /// Takes a handler and a code from above to below, and runs the code.
    Try,
    /// Calls the method whose number is the operand, or jumps to it.
    CallMethod,
    JumpMethod,
    /// Pushes a dictionary. It may be the method table.
    PushDictionary,
    /// Jumps to the method whose number is taken from under the table. If
    /// there is none, goes on and may put the number back.
    FindMethod(Saving),
    PushCode(Source),
    PushRegister,
    PopRegister,
    /// Makes the return to `c0`, to `c1` or to both put a register back.
    SaveRegister {
        ret: Saving,
        alt: Saving,
    },
    /// Makes `c1` the same as `c0`. The return may put the old `c1` back.
    SameAlt(Saving),
    ExchangeReturns,
    /// Runs the code on top before the return to `c0`, or to `c1`.
    AtExit,
    AtExitAlt,
    /// Runs it instead of the return to `c1`, and then returns to `c0`.
    SetExitAlt,
    /// Calls the code on top with no more than some of the values under it. The
    /// others are out of its reach and come back after it.
    CallWith(Counts),
    /// Pushes a method number and `c3`, which finds the method by it.
    PushMethod,
    Change(Change),
}

/// What is written into code that lies on the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Values from under the code on top. It will begin with them at the bottom
    /// of its stack.
    Give(Counts),
    /// A value from under the code on top, into a register of that code.
    WriteRegister,
    /// What some registers hold now. They are the bits of the operand.
    WriteRegisters,
    /// The code on top, as a return of the code under it.
    Join(Joint),
}

/// How many values code gets, and how many it gives back or may still take.
/// `-1` in the second place stands for any number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counts {
    /// Both lie on the stack above the code, the second one on top.
    Stack,
    Known(Amount, Amount),
}

/// Which return of a code leads to another code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joint {
    Return,
    ReturnAlt,
    Both,
}

/// What the number on top must be for an instruction to act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// It is not looked at.
    Always,
    NotZero,
    Zero,
}

/// How the machine goes elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Comes back when the code is over.
    Call(Source),
    Jump(Source),
    /// To `c0`.
    Return,
    /// To `c1`.
    ReturnAlt,
}

/// Where an instruction takes a code or a number from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Stack,
    /// The operand with this number, counted from zero.
    Operand(u8),
    /// The code after the instruction itself.
    Rest,
}

/// Which loop it is. A `while` takes its condition, a code, from the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cycle {
    Repeat,
    Until,
    While,
    Again,
}

/// Whether the return to `c1` leaves the loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    Plain,
    ByAlt,
}

/// Whether the old value of a register is kept for the return, or a number that
/// has led nowhere is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    Kept,
    Lost,
}

/// One step of a rearrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Exchanges the values at two places.
    Swap(Amount, Amount),
    /// Copies the value at a place to the top.
    Copy(Amount),
    /// The same so many times, each time from as deep as before. The copies
    /// move the others down, so the next one is of the value above.
    Repeat { count: Amount, place: Amount },
    /// Removes so many values that lie under so many others.
    Drop { count: Amount, under: Amount },
    /// Exchanges the upper values with the lower ones right under them.
    Rotate { lower: Amount, upper: Amount },
    /// Turns around so many values that lie under so many others.
    Reverse { count: Amount, under: Amount },
}

/// A place on the stack or a number of values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    Known(i16),
    /// It is the operand with this number, counted from zero.
    Operand(u8),
}

impl Effect {
    /// Whether the operands it speaks of are there and the steps stay on the
    /// stack.
    pub(crate) const fn fits(self, layout: &[Layout]) -> bool {
        match self {
            Self::Moves(moves) => stay_on_stack(moves, layout),
            Self::Counted { takes, gives } => {
                takes.count.is_count(layout) && gives.count.is_count(layout)
            }
            Self::Control(control) => control.fits(layout),
            Self::Fixed { .. }
            | Self::Gathered { .. }
            | Self::Either { .. }
            | Self::Nulls { .. }
            | Self::Undescribed => true,
        }
    }
}

impl Control {
    const fn fits(self, layout: &[Layout]) -> bool {
        match self {
            Self::Go(_, Way::Call(source) | Way::Jump(source))
            | Self::PushCode(source)
            | Self::Loop(_, source, _) => source.is_code(layout),
            Self::Choose { yes, no } => yes.is_code(layout) && no.is_code(layout),
            Self::Throw { code, .. } => code.is_number(layout),
            Self::CallMethod
            | Self::JumpMethod
            | Self::PushMethod
            | Self::Change(Change::WriteRegisters) => Source::Operand(0).is_number(layout),
            Self::PushDictionary => {
                matches!(operand(layout, 0), Some(Layout::Cell))
                    && Source::Operand(1).is_number(layout)
            }
            Self::CallWith(Counts::Known(takes, _))
            | Self::Change(Change::Give(Counts::Known(takes, _))) => takes.is_count(layout),
            Self::PushRegister
            | Self::PopRegister
            | Self::SaveRegister { .. }
            | Self::Change(Change::WriteRegister) => {
                matches!(operand(layout, 0), Some(Layout::Register))
            }
            Self::Go(_, Way::Return | Way::ReturnAlt)
            | Self::ReturnEither
            | Self::Try
            | Self::FindMethod(_)
            | Self::SameAlt(_)
            | Self::ExchangeReturns
            | Self::AtExit
            | Self::AtExitAlt
            | Self::SetExitAlt
            | Self::CallWith(Counts::Stack)
            | Self::Change(Change::Give(Counts::Stack) | Change::Join(_)) => layout.is_empty(),
        }
    }
}

impl Source {
    const fn is_code(self, layout: &[Layout]) -> bool {
        match self {
            Self::Stack | Self::Rest => true,
            Self::Operand(index) => matches!(
                operand(layout, index),
                Some(Layout::CodeRef | Layout::Code(_))
            ),
        }
    }

    const fn is_number(self, layout: &[Layout]) -> bool {
        match self {
            Self::Stack => true,
            Self::Rest => false,
            Self::Operand(index) => matches!(operand(layout, index), Some(Layout::Number(_))),
        }
    }
}

impl Amount {
    /// The number itself, or the one in the operands of the command. A place is
    /// counted from the top before the command, and can lie above it.
    #[must_use]
    pub fn in_command(self, operands: &[Operand]) -> i64 {
        match self {
            Self::Known(number) => i64::from(number),
            Self::Operand(index) => operands
                .get(usize::from(index))
                .and_then(number_in)
                .expect("the table names operands that are numbers"),
        }
    }

    /// The same for a number of values, which is never below zero.
    #[must_use]
    pub fn count_in(self, operands: &[Operand]) -> usize {
        let count = usize::try_from(self.in_command(operands));
        count.expect("the table counts no less than nothing")
    }

    /// Whether it is never above the top after so many copies.
    const fn is_place(self, layout: &[Layout], copies: i16) -> bool {
        match self {
            Self::Known(place) => place + copies >= 0,
            Self::Operand(index) => {
                let operand = operand(layout, index);
                let Some(Layout::Stack(field) | Layout::Deeper(field)) = operand else {
                    return false;
                };
                field.plus + copies >= 0
            }
        }
    }

    const fn is_count(self, layout: &[Layout]) -> bool {
        match self {
            Self::Known(count) => count >= 0,
            Self::Operand(index) => {
                let Some(Layout::Number(field)) = operand(layout, index) else {
                    return false;
                };
                field.least == 0 && field.plus >= 0
            }
        }
    }
}

pub(crate) const fn go(when: When, way: Way) -> Effect {
    Effect::Control(Control::Go(when, way))
}

pub(crate) const fn choose(yes: Source, no: Source) -> Effect {
    Effect::Control(Control::Choose { yes, no })
}

pub(crate) const fn cycle(cycle: Cycle, body: Source, leaving: Leaving) -> Effect {
    Effect::Control(Control::Loop(cycle, body, leaving))
}

pub(crate) const fn throw(takes: u8, code: Source) -> Effect {
    Effect::Control(Control::Throw { takes, code })
}

pub(crate) const fn save(ret: Saving, alt: Saving) -> Effect {
    Effect::Control(Control::SaveRegister { ret, alt })
}

pub(crate) const fn nulls(count: u8, when: When, under: u8) -> Effect {
    Effect::Nulls { count, when, under }
}

pub(crate) const fn gathered(under: &'static [Type], each: Type, gives: &'static [Type]) -> Effect {
    Effect::Gathered { under, each, gives }
}

pub(crate) const fn counted(takes: Many, gives: Many) -> Effect {
    Effect::Counted { takes, gives }
}

pub(crate) const fn many(count: Amount, each: Type) -> Many {
    Many { count, each }
}

/// A place, written as the machine names it.
pub(crate) const fn s(place: i16) -> Amount {
    Amount::Known(place)
}

pub(crate) const fn count(values: i16) -> Amount {
    Amount::Known(values)
}

pub(crate) const fn swap(one: Amount, other: Amount) -> Move {
    Move::Swap(one, other)
}

pub(crate) const fn copy(place: Amount) -> Move {
    Move::Copy(place)
}

pub(crate) const fn repeat(count: Amount, place: Amount) -> Move {
    Move::Repeat { count, place }
}

pub(crate) const fn drop(count: Amount) -> Move {
    drop_under(count, Amount::Known(0))
}

pub(crate) const fn drop_under(count: Amount, under: Amount) -> Move {
    Move::Drop { count, under }
}

pub(crate) const fn rotate(lower: Amount, upper: Amount) -> Move {
    Move::Rotate { lower, upper }
}

pub(crate) const fn reverse(count: Amount, under: Amount) -> Move {
    Move::Reverse { count, under }
}

const fn stay_on_stack(steps: &[Move], layout: &[Layout]) -> bool {
    let mut moves = steps;
    let mut copies = 0;
    while let Some((step, after)) = moves.split_first() {
        let is_last = after.is_empty();
        let fits = match *step {
            Move::Swap(one, other) => {
                one.is_place(layout, copies) && other.is_place(layout, copies)
            }
            Move::Copy(place) => {
                copies += 1;
                place.is_place(layout, copies - 1)
            }
            Move::Repeat { count, place } => {
                is_last && count.is_count(layout) && place.is_place(layout, copies)
            }
            Move::Drop { count, under } | Move::Reverse { count, under } => {
                is_last && count.is_count(layout) && under.is_count(layout)
            }
            Move::Rotate { lower, upper } => {
                is_last && lower.is_count(layout) && upper.is_count(layout)
            }
        };
        if !fits {
            return false;
        }
        moves = after;
    }
    true
}

const fn operand(layout: &[Layout], index: u8) -> Option<Layout> {
    let mut rest = layout;
    let mut left = index;
    while let Some((part, after)) = rest.split_first() {
        if left == 0 {
            return Some(*part);
        }
        left -= 1;
        rest = after;
    }
    None
}

fn number_in(operand: &Operand) -> Option<i64> {
    match operand {
        Operand::Number(number) => number.to_i64(),
        Operand::Stack(place) => Some(i64::from(*place)),
        Operand::Register(_)
        | Operand::Cell(_)
        | Operand::Methods
        | Operand::Slice(_)
        | Operand::Code(_) => None,
    }
}

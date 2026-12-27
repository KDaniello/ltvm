//! One instruction, with values in place of stack positions.

use alloc::vec::Vec;

use ltvm_asm::{Control, Effect, Int, Op, Register, control};

use crate::{
    block::Value,
    data::{CellId, Data},
    module::FunctionId,
};

/// These throw by the number on top: if it is not zero, or if it is.
const THROWS_IF: [Op; 5] = [
    control::THROWIF_SHORT,
    control::THROWIF,
    control::THROWARGIF,
    control::THROWANYIF,
    control::THROWARGANYIF,
];
const THROWS_IF_NOT: [Op; 5] = [
    control::THROWIFNOT_SHORT,
    control::THROWIFNOT,
    control::THROWARGIFNOT,
    control::THROWANYIFNOT,
    control::THROWARGANYIFNOT,
];

/// What an instruction does, takes and gives. The last value of a list is
/// the one nearest the top of the stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    pub op: Op,
    pub args: Vec<Value>,
    pub results: Vec<Value>,
    pub immediates: Vec<Immediate>,
}

/// A part of the instruction itself, known before the contract runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Immediate {
    Number(Int),
    Register(Register),
    /// Data written into the instruction, taken as a slice.
    Slice(Data),
    /// A cell of the module.
    Cell(CellId),
    /// A function that is called here, or whose code becomes a value.
    Function(FunctionId),
}

impl Inst {
    /// Whether it throws if the number on top is not zero, or if it is. None if
    /// that is not what it does.
    #[must_use]
    pub fn throws_if(&self) -> Option<bool> {
        if THROWS_IF.contains(&self.op) {
            Some(true)
        } else {
            THROWS_IF_NOT.contains(&self.op).then_some(false)
        }
    }

    /// The function that is called here: by its number, or as code that lies in a
    /// cell of its own.
    #[must_use]
    pub fn called(&self) -> Option<FunctionId> {
        let calls =
            self.op.effect() == Effect::Control(Control::CallMethod) || self.op == control::CALLREF;
        match self.immediates.as_slice() {
            [Immediate::Function(id)] if calls => Some(*id),
            _ => None,
        }
    }

    /// The number that is written in it, if it is this instruction.
    pub(crate) fn number_of(&self, op: Op) -> Option<i64> {
        match self.immediates.as_slice() {
            [Immediate::Number(number)] if self.op == op => number.to_i64(),
            _ => None,
        }
    }

    /// The number, if all that the instruction does is push it. None if it takes
    /// more than 64 bits.
    #[must_use]
    pub fn pushed_number(&self) -> Option<i64> {
        self.pushed().and_then(Int::to_i64)
    }

    /// The same, however long it is.
    pub(crate) fn pushed(&self) -> Option<Int> {
        match self.immediates.as_slice() {
            [Immediate::Number(number)] if Op::PUSHES.contains(&self.op) => Some(*number),
            _ => None,
        }
    }
}

impl From<i64> for Immediate {
    fn from(number: i64) -> Self {
        Self::Number(number.into())
    }
}

impl From<Int> for Immediate {
    fn from(number: Int) -> Self {
        Self::Number(number)
    }
}

impl From<Register> for Immediate {
    fn from(register: Register) -> Self {
        Self::Register(register)
    }
}

impl From<Data> for Immediate {
    fn from(data: Data) -> Self {
        Self::Slice(data)
    }
}

impl From<CellId> for Immediate {
    fn from(cell: CellId) -> Self {
        Self::Cell(cell)
    }
}

impl From<FunctionId> for Immediate {
    fn from(function: FunctionId) -> Self {
        Self::Function(function)
    }
}

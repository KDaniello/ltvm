//! One instruction, with values in place of stack positions.

use alloc::vec::Vec;

use ltvm_asm::{Int, Op, Register, arithmetic};

use crate::{
    block::Value,
    data::{CellId, Data},
    module::FunctionId,
};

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
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// The number, if all that the instruction does is push it. None if it takes
    /// more than 64 bits.
    #[must_use]
    pub fn pushed_number(&self) -> Option<i64> {
        let pushes = [
            arithmetic::PUSHINT_4,
            arithmetic::PUSHINT_8,
            arithmetic::PUSHINT_16,
            arithmetic::PUSHINT_LONG,
        ];
        match self.immediates.as_slice() {
            [Immediate::Number(number)] if pushes.contains(&self.op) => number.to_i64(),
            _ => None,
        }
    }
}

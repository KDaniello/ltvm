//! One instruction, with values in place of stack positions.

use alloc::vec::Vec;

use ltvm_asm::{Int, Op, Register};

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

//! Why a module could not become code.

use core::fmt;

use ltvm::{BlockId, FunctionId, Op};

/// What is wrong with the module, or what is not supported in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The module does not hold every method of the contract.
    MissingMethods,
    /// The block ends where its code was not understood.
    UnknownCode {
        function: FunctionId,
        block: BlockId,
    },
    /// The instruction has no place for what it is given.
    WrongInst { op: Op },
    /// A call names a function that has no method number.
    WrongCall { function: FunctionId },
    /// The number of a method does not fit into a key of the table, or another
    /// method has it already.
    WrongMethod { function: FunctionId },
    /// More values are alive at once than the instructions can reach.
    StackTooDeep { function: FunctionId },
    /// An error is handled by a block that handles its own errors, or that is
    /// the start of a loop around them.
    EndlessHandler { function: FunctionId },
    /// A caught error may have emptied the stack, and the function says on one way
    /// that this is so, on another that it is not.
    WrongReturn { function: FunctionId },
    /// The entry leads to the methods from inside a loop or a handler.
    WrongEntry { function: FunctionId },
    /// No cell can hold this.
    Cell(ltvm_cell::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMethods => write!(out, "some methods of the contract are not known"),
            Self::UnknownCode { function, block } => {
                write!(
                    out,
                    "block b{} of f{} is not understood",
                    block.0, function.0
                )
            }
            Self::WrongInst { op } => write!(out, "an instruction {} is wrong", op.name()),
            Self::WrongCall { function } => write!(out, "f{} cannot be called", function.0),
            Self::WrongMethod { function } => {
                write!(out, "the method number of f{} is wrong", function.0)
            }
            Self::StackTooDeep { function } => {
                write!(out, "f{} keeps more than 255 values", function.0)
            }
            Self::EndlessHandler { function } => {
                write!(out, "a handler in f{} leads to itself", function.0)
            }
            Self::WrongReturn { function } => {
                write!(
                    out,
                    "f{} returns now with the stack, now without",
                    function.0
                )
            }
            Self::WrongEntry { function } => {
                write!(out, "f{} goes to a method from inside a loop", function.0)
            }
            Self::Cell(error) => write!(out, "{error}"),
        }
    }
}

impl core::error::Error for Error {}

impl From<ltvm_cell::Error> for Error {
    fn from(error: ltvm_cell::Error) -> Self {
        Self::Cell(error)
    }
}

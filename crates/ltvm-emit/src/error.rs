//! Why a module could not become code.
//!
//! A module is checked, so nothing here means that it is wrong. It means that
//! there is no way to write it yet, or that a part of it is not understood.

use core::fmt;

use ltvm::{BlockId, FunctionId};

/// What is not known of the module, or not supported in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The module does not hold every method of the contract.
    MissingMethods,
    /// The block ends where its code was not understood.
    UnknownCode {
        function: FunctionId,
        block: BlockId,
    },
    /// A call names a function that has no method number.
    WrongCall { function: FunctionId },
    /// The number of a method does not fit into a key of the table.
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
            Self::WrongCall { function } => write!(out, "f{} cannot be called", function.0),
            Self::WrongMethod { function } => {
                write!(out, "the method number of f{} is too long", function.0)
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
        }
    }
}

impl core::error::Error for Error {}

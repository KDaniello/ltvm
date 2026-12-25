//! Why commands could not be put into cells.

use core::fmt;

use crate::{code::BodyId, op::Op};

/// What is wrong with the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The bits of this body are not all known, so it cannot be written anew.
    UnknownCode { body: BodyId },
    /// A part of the method table could not be read, or there is no table
    /// where a command takes it.
    UnknownMethods,
    /// The instruction has no place for an operand like the one it is given.
    WrongOperand { op: Op, index: usize },
    /// The body leads to itself. Code in cells cannot: a loop is made by the
    /// commands for loops.
    EndlessCode { body: BodyId },
    /// No cell can hold this.
    Cell(ltvm_cell::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCode { body } => write!(out, "body {} is not understood", body.0),
            Self::UnknownMethods => write!(out, "the method table is not known whole"),
            Self::WrongOperand { op, index } => {
                write!(out, "operand {index} does not fit {}", op.name())
            }
            Self::EndlessCode { body } => write!(out, "body {} leads to itself", body.0),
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

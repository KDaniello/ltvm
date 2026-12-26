//! What can be wrong with a draft, and where.
//!
//! A fault is not something that is not understood: a block that ends with
//! [`Exit::Unknown`](crate::Exit::Unknown) is right. It is something that means
//! nothing, whatever one does with the draft.

use alloc::vec::Vec;
use core::fmt;

use ltvm_asm::{Op, Register};

use crate::{
    block::{BlockId, ExitCode, Value},
    data::CellId,
    module::{Draft, FunctionId},
};

/// A draft that is no module. It comes back with its faults, so that both can
/// be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    pub draft: Draft,
    /// Never empty, and in the order of the text.
    pub faults: Vec<Fault>,
}

/// One rule that is broken in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub place: Place,
    pub rule: Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Module,
    Cell(CellId),
    Function(FunctionId),
    Block(FunctionId, BlockId, Spot),
}

/// A part of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Params,
    Inst(InstId),
    Exit,
    Handler,
}

/// The place of an instruction in its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstId(pub usize);

/// What a right module never does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// There is no function, so nothing to start with.
    NoEntry,
    NoBlocks,
    NoSuchFunction(FunctionId),
    NoSuchBlock(BlockId),
    NoSuchCell(CellId),
    /// The cell refers to itself, maybe through others, or to such a cell.
    EndlessCell,
    /// No cell can hold this.
    WrongCell(ltvm_cell::Error),
    /// Another function has the same method number.
    SameMethod(FunctionId),
    /// The number of a value leaves no room for new ones after it.
    TooGreat(Value),
    MadeTwice(Value),
    NeverMade(Value),
    /// The value is made, but not on every way that leads here.
    MadeElsewhere(Value),
    /// A block gets another number of values than it has parameters.
    WrongParams {
        block: BlockId,
        wants: usize,
        gets: usize,
    },
    WrongArgs {
        op: Op,
        wants: usize,
        gets: usize,
    },
    WrongResults {
        op: Op,
        gives: usize,
        named: usize,
    },
    /// The instruction has no place for this constant, or one is missing.
    WrongImmediate {
        op: Op,
        index: usize,
    },
    /// Only an exit does this in the IR, or nothing does.
    Misplaced(Op),
    /// The register holds where to return or where an error goes. In the IR blocks
    /// tell that, and the register is set by whoever writes the code.
    HiddenRegister(Register),
    /// It takes as many values as a number on the stack tells, and that number is
    /// not known or is another one.
    UnknownCount(Op),
    /// The function does not always come back with equally many values, so
    /// nobody can call it.
    NotCallable(FunctionId),
    /// No instruction throws such a code.
    WrongCode(ExitCode),
    /// The block says that its last instruction never comes back, but it does.
    ComesBack,
}

impl fmt::Display for Rejected {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (place, fault) in self.faults.iter().enumerate() {
            if place > 0 {
                writeln!(out)?;
            }
            write!(out, "{fault}")?;
        }
        Ok(())
    }
}

impl core::error::Error for Rejected {}

impl fmt::Display for Fault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { place, rule } = self;
        write!(out, "{place}: {rule}")
    }
}

impl fmt::Display for Place {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Module => write!(out, "module"),
            Self::Cell(CellId(cell)) => write!(out, "cell{cell}"),
            Self::Function(FunctionId(function)) => write!(out, "f{function}"),
            Self::Block(FunctionId(function), BlockId(block), spot) => {
                write!(out, "f{function} b{block}, {spot}")
            }
        }
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Params => write!(out, "parameters"),
            Self::Inst(InstId(inst)) => write!(out, "instruction {inst}"),
            Self::Exit => write!(out, "exit"),
            Self::Handler => write!(out, "handler"),
        }
    }
}

impl fmt::Display for Rule {
    #[expect(
        clippy::too_many_lines,
        reason = "a list of messages, one for each rule"
    )]
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEntry => write!(out, "there is no function"),
            Self::NoBlocks => write!(out, "there is no block"),
            Self::NoSuchFunction(FunctionId(function)) => {
                write!(out, "there is no function f{function}")
            }
            Self::NoSuchBlock(BlockId(block)) => write!(out, "there is no block b{block}"),
            Self::NoSuchCell(CellId(cell)) => write!(out, "there is no cell{cell}"),
            Self::EndlessCell => write!(out, "the cell leads to itself or to one that does"),
            Self::WrongCell(error) => write!(out, "{error}"),
            Self::SameMethod(FunctionId(function)) => {
                write!(out, "f{function} has the same method number")
            }
            Self::TooGreat(Value(value)) => write!(out, "the number of v{value} is too great"),
            Self::MadeTwice(Value(value)) => write!(out, "v{value} is made twice"),
            Self::NeverMade(Value(value)) => write!(out, "v{value} is never made"),
            Self::MadeElsewhere(Value(value)) => {
                write!(out, "v{value} is not made on every way here")
            }
            Self::WrongParams {
                block: BlockId(block),
                wants,
                gets,
            } => write!(out, "b{block} wants values: {wants}, gets: {gets}"),
            Self::WrongArgs { op, wants, gets } => {
                write!(out, "{} takes values: {wants}, gets: {gets}", op.name())
            }
            Self::WrongResults { op, gives, named } => {
                write!(out, "{} gives values: {gives}, named: {named}", op.name())
            }
            Self::WrongImmediate { op, index } => {
                write!(out, "constant {index} does not fit {}", op.name())
            }
            Self::Misplaced(op) => write!(out, "{} cannot stand here", op.name()),
            Self::HiddenRegister(Register(register)) => {
                write!(out, "c{register} cannot be seen in the IR")
            }
            Self::UnknownCount(op) => {
                write!(out, "it is not known how many values {} takes", op.name())
            }
            Self::NotCallable(FunctionId(function)) => {
                write!(out, "it is not known what f{function} gives back")
            }
            Self::WrongCode(ExitCode(code)) => write!(out, "no instruction throws {code}"),
            Self::ComesBack => write!(out, "the last instruction comes back"),
        }
    }
}

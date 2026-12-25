//! One contract, taken apart into functions.
//!
//! A contract in the network is a tree of cells. Its code usually opens with
//! a method table that maps a number to a function. [`Module`] keeps that
//! split: a list of functions, each with its blocks and, if the table
//! lists it, its number.
//!
//! The numbers come from the bytecode and are never invented. Names are not
//! here, because the bytecode has none. Where the code is not understood, a
//! block ends with [`Exit::Unknown`]: everything before that point stays,
//! and so do the other functions.
//!
//! [`Exit::Unknown`]: crate::Exit::Unknown

use alloc::vec::Vec;

use ltvm_asm::MethodId;

use crate::{block::Block, data::Cell};

/// A whole contract: every function found in its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The first one is the entry: every run of the contract starts there.
    pub functions: Vec<Function>,
    /// The cells that instructions and other cells refer to.
    pub cells: Vec<Cell>,
    pub coverage: Coverage,
}

/// Whether every method of the contract is in its module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// The method table is read whole, or the contract has none.
    Full,
    /// The method table was not understood whole, so there may be others.
    Partial,
}

/// The place of a function in its [`Module`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FunctionId(pub usize);

/// One function of a contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// None for the entry and for code that is only used as a value.
    pub method: Option<MethodId>,
    /// Never empty: the first block is where the function starts.
    pub blocks: Vec<Block>,
}

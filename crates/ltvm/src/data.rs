//! Data that a contract carries in its code: a price, an address, the code of
//! another contract.
//!
//! What is written into an instruction stays with it. A cell can refer to
//! other cells and be used in many places, so cells lie in one list of the
//! module and are named by their number.

use alloc::vec::Vec;

use ltvm_cell::{Bits, Kind};

/// What a slice holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    pub bits: Bits,
    pub refs: Vec<CellId>,
}

/// A cell that is known before the contract runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub kind: Kind,
    pub data: Data,
}

/// The place of a cell in its [`Module`](crate::Module).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellId(pub usize);

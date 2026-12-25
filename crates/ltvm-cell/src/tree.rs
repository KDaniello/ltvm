//! Cells as they lie in memory after reading.
//!
//! A cell holds up to 1023 bits and up to four references to other cells. In
//! the bytes a reference is the number of a cell, and it stays a number here:
//! all cells lie in one list. A cell that is referenced many times is
//! therefore stored once.
//!
//! A reference always leads forward in the list, so every walk ends. It may
//! still be long: a walk that enters a shared cell each time it is met can
//! take far more steps than there are cells.

use alloc::vec::Vec;

use crate::{cells::Cells, kind::Kind};

/// Every cell of one bag, and the one to start from. Two trees are equal if
/// their lists are: the same cells in another order make another tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    cells: Cells,
    root: CellId,
}

/// The place of a cell in its [`Tree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellId(pub(crate) usize);

/// One cell: its bits, its references and what its first two bytes told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub(crate) kind: Kind,
    /// See [`crate::kind`].
    pub(crate) level_mask: u8,
    pub(crate) data: Vec<u8>,
    pub(crate) bits: usize,
    pub(crate) refs: Vec<CellId>,
}

impl Tree {
    /// The cells must have passed the checks in `read`: the rest of the code
    /// relies on references that lead forward.
    pub(crate) fn new(cells: Vec<Cell>, root: CellId) -> Self {
        let cells = Cells::new(cells);
        Self { cells, root }
    }

    #[must_use]
    pub fn root(&self) -> CellId {
        self.root
    }

    /// The id must come from this tree.
    #[must_use]
    pub fn cell(&self, id: CellId) -> &Cell {
        self.cells.cell(id)
    }

    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        self.cells.all()
    }

    /// The same cells, without a root.
    #[must_use]
    pub fn into_cells(self) -> Cells {
        self.cells
    }
}

impl Cell {
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Whole bytes. If the bits end inside the last one, its tail is zero.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// How many bits of [`Cell::data`] belong to the cell.
    #[must_use]
    pub fn bits(&self) -> usize {
        self.bits
    }

    #[must_use]
    pub fn refs(&self) -> &[CellId] {
        &self.refs
    }
}

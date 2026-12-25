//! Data on its way from the bytecode into the module.
//!
//! A cell is copied once, however many commands and cells refer to it.

use alloc::{collections::BTreeMap, vec::Vec};

use ltvm::{Cell, CellId, Data};
use ltvm_asm::Code;
use ltvm_cell::{Bits, Slice};

/// The cells met so far. It is both the list of what to copy and the
/// numbering: source 3 becomes cell 3 of the module.
pub(crate) struct Cells<'a> {
    code: &'a Code,
    sources: Vec<ltvm_cell::CellId>,
    known: BTreeMap<ltvm_cell::CellId, CellId>,
}

impl<'a> Cells<'a> {
    pub(crate) fn new(code: &'a Code) -> Self {
        Self {
            code,
            sources: Vec::new(),
            known: BTreeMap::new(),
        }
    }

    pub(crate) fn data(&mut self, bits: Bits, refs: &[ltvm_cell::CellId]) -> Data {
        let refs = refs.iter().map(|source| self.add(*source)).collect();
        Data { bits, refs }
    }

    /// Copies every cell met and all those below them.
    pub(crate) fn finish(mut self) -> Vec<Cell> {
        let mut cells = Vec::new();
        // Copying a cell may add new ones, so the list is over only when there
        // are as many cells as sources.
        while let Some(source) = self.sources.get(cells.len()).copied() {
            let cell = self.code.cells.cell(source);
            let bits = Slice::new(cell).to_bits();
            cells.push(Cell {
                kind: cell.kind(),
                data: self.data(bits, cell.refs()),
            });
        }
        cells
    }

    pub(crate) fn add(&mut self, source: ltvm_cell::CellId) -> CellId {
        if let Some(id) = self.known.get(&source) {
            return *id;
        }
        let id = CellId(self.sources.len());
        self.sources.push(source);
        self.known.insert(source, id);
        id
    }
}

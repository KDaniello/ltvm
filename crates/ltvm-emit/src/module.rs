//! What the functions of a module share while they are written.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use ltvm::{Cell, CellId};
use ltvm_cell::Builder;

use crate::error::Error;

/// The cells of the module, made anew.
pub(crate) struct Cells {
    pub(crate) builder: Builder,
    made: BTreeMap<CellId, ltvm_cell::CellId>,
}

impl Cells {
    /// Makes every cell after those that it refers to.
    pub(crate) fn new(cells: &[Cell]) -> Result<Self, Error> {
        let mut own = Self {
            builder: Builder::default(),
            made: BTreeMap::new(),
        };
        for place in 0..cells.len() {
            own.make(cells, CellId(place))?;
        }
        Ok(own)
    }

    fn make(&mut self, cells: &[Cell], root: CellId) -> Result<(), Error> {
        let mut left = alloc::vec![root];
        let mut waiting = BTreeSet::new();
        while let Some(id) = left.pop() {
            if self.made.contains_key(&id) {
                continue;
            }
            // A cell that is not there, or one that lies in itself.
            let wrong = Error::Cell(ltvm_cell::Error::WrongRef {
                cell: root.0,
                target: id.0,
            });
            let cell = cells.get(id.0).ok_or(wrong)?;
            let refs = cell.data.refs.iter().map(|below| self.find(*below));
            if let Some(refs) = refs.collect::<Option<Vec<_>>>() {
                let made = self.builder.add(cell.kind, &cell.data.bits, &refs)?;
                self.made.insert(id, made);
            } else if waiting.insert(id) {
                left.push(id);
                left.extend(&cell.data.refs);
            } else {
                return Err(wrong);
            }
        }
        Ok(())
    }

    pub(crate) fn find(&self, id: CellId) -> Option<ltvm_cell::CellId> {
        self.made.get(&id).copied()
    }
}

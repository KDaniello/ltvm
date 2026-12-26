//! What the functions of a module share while they are written.

use alloc::{collections::BTreeMap, vec::Vec};

use ltvm::{Cell, CellId, bottom_up};
use ltvm_cell::Builder;

/// The cells of the module, made anew.
pub(crate) struct Cells {
    pub(crate) builder: Builder,
    made: BTreeMap<CellId, ltvm_cell::CellId>,
}

impl Cells {
    pub(crate) fn new(cells: &[Cell]) -> Self {
        let mut own = Self {
            builder: Builder::default(),
            made: BTreeMap::new(),
        };
        for id in bottom_up(cells) {
            let cell = cells.get(id.0).expect("the order is of these cells");
            let refs = cell.data.refs.iter().map(|below| own.find(*below));
            let refs: Vec<_> = refs.collect();
            let made = own.builder.add(cell.kind, &cell.data.bits, &refs);
            let made = made.expect("the cells of a module are checked");
            own.made.insert(id, made);
        }
        own
    }

    pub(crate) fn find(&self, id: CellId) -> ltvm_cell::CellId {
        let made = self.made.get(&id).copied();
        made.expect("a module refers to its own cells")
    }
}

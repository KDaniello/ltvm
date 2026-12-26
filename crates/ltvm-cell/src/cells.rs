//! Cells in one list, and how a tree of them is built.
//!
//! In a tree every reference leads forward, from a cell to those it is made
//! of. Building goes the other way: a cell can only refer to what is there
//! already. So [`Builder`] collects cells from the lowest up, and
//! [`Builder::tree`] puts them in order in the end.
//!
//! Two cells with the same content are the same cell. The network keeps and
//! counts them once, and the builder does too.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use crate::{
    bits::Bits,
    error::Error,
    hash::{Hash, find_hashes},
    kind::Kind,
    tree::{Cell, CellId, Tree},
};

/// The most a cell holds.
pub const CELL_BITS_MAX: usize = 1023;
pub const CELL_REFS_MAX: usize = 4;
pub(crate) const DEPTH_MAX: usize = 1024;

/// A list of cells that refer to each other by place, never in a circle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    list: Vec<Cell>,
}

/// Makes new cells.
#[derive(Clone, Debug, Default)]
pub struct Builder {
    cells: Cells,
    depths: Vec<usize>,
    known: BTreeMap<Content, CellId>,
}

/// Everything that tells one cell from another.
type Content = (Kind, Bits, Vec<CellId>);

impl Cells {
    pub(crate) fn new(list: Vec<Cell>) -> Self {
        Self { list }
    }

    /// The id must come from this list.
    #[must_use]
    pub fn cell(&self, id: CellId) -> &Cell {
        self.list.get(id.0).expect("an id comes from its own list")
    }

    #[must_use]
    pub fn all(&self) -> &[Cell] {
        &self.list
    }

    /// The hash of every cell. Those with a part of the tree cut out below them
    /// have several, and are left out.
    #[must_use]
    pub fn hashes(&self) -> BTreeMap<CellId, Hash> {
        find_hashes(self)
    }
}

impl Builder {
    /// Adds a cell, or finds the one that is the same. The references must come
    /// from this builder.
    pub fn add(&mut self, kind: Kind, bits: &Bits, refs: &[CellId]) -> Result<CellId, Error> {
        let content = (kind, bits.clone(), refs.to_vec());
        if let Some(id) = self.known.get(&content) {
            return Ok(*id);
        }
        let cell = self.cells.list.len();
        if bits.count() > CELL_BITS_MAX {
            return Err(Error::TooManyBits { cell });
        }
        if refs.len() > CELL_REFS_MAX {
            return Err(Error::TooManyRefs { cell });
        }
        if kind != Kind::Ordinary
            && Kind::of_exotic(bits.bytes(), bits.count(), refs.len()) != Some(kind)
        {
            return Err(Error::WrongExotic { cell });
        }
        let depths = refs.iter().filter_map(|id| self.depths.get(id.0));
        let depth = depths.max().map_or(0, |deepest| deepest + 1);
        if depth > DEPTH_MAX {
            return Err(Error::TooDeep { cell });
        }
        let below = refs.iter().map(|id| self.cells.cell(*id).level_mask);
        let below = below.fold(0, |mask, below| mask | below);
        self.cells.list.push(Cell {
            kind,
            level_mask: kind.level_mask(bits.bytes(), below),
            data: bits.bytes().to_vec(),
            bits: bits.count(),
            refs: refs.to_vec(),
        });
        self.depths.push(depth);
        self.known.insert(content, CellId(cell));
        Ok(CellId(cell))
    }

    /// Adds a cell of another list with all that lies below it. What was
    /// copied before is found in `copied` and not walked again.
    pub fn copy(
        &mut self,
        from: &Cells,
        root: CellId,
        copied: &mut BTreeMap<CellId, CellId>,
    ) -> Result<CellId, Error> {
        let mut left = vec![root];
        while let Some(id) = left.pop() {
            if copied.contains_key(&id) {
                continue;
            }
            let cell = from.cell(id);
            let refs = cell.refs().iter().map(|below| copied.get(below).copied());
            if let Some(refs) = refs.collect::<Option<Vec<CellId>>>() {
                let bits = Bits::new(cell.data().to_vec(), cell.bits());
                let bits = bits.expect("a cell holds the bits it counts");
                let new = self.add(cell.kind(), &bits, &refs)?;
                copied.insert(id, new);
            } else {
                // It is met again when all below it is copied.
                left.push(id);
                left.extend(cell.refs().iter().filter(|id| !copied.contains_key(id)));
            }
        }
        Ok(*copied.get(&root).expect("the root is copied last"))
    }

    #[must_use]
    pub fn cells(&self) -> &Cells {
        &self.cells
    }

    #[must_use]
    pub fn into_cells(self) -> Cells {
        self.cells
    }

    /// The tree under one cell. Cells that it does not need are left out.
    #[must_use]
    pub fn tree(&self, root: CellId) -> Tree {
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        let mut left = vec![(root, false)];
        // A cell is written down after all below it, so the order is that of
        // the tree from its end.
        while let Some((id, is_done)) = left.pop() {
            if is_done {
                order.push(id);
            } else if seen.insert(id) {
                left.push((id, true));
                let refs = self.cells.cell(id).refs.iter().rev();
                left.extend(refs.map(|below| (*below, false)));
            }
        }
        order.reverse();
        let places: BTreeMap<CellId, CellId> = order
            .iter()
            .enumerate()
            .map(|(place, id)| (*id, CellId(place)))
            .collect();
        let cells = order.iter().map(|id| {
            let mut cell = self.cells.cell(*id).clone();
            for below in &mut cell.refs {
                *below = *places.get(below).expect("all below is in the order");
            }
            cell
        });
        Tree::new(cells.collect(), CellId(0))
    }
}

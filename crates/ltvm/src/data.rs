//! Data that a contract carries in its code: a price, an address, the code of
//! another contract.
//!
//! What is written into an instruction stays with it. A cell can refer to
//! other cells and be used in many places, so cells lie in one list of the
//! module and are named by their number.

use alloc::{vec, vec::Vec};

use ltvm_cell::{Bits, Kind};

/// What a slice holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

/// The place of a cell in its [`Draft`](crate::Draft).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellId(pub usize);

/// How far the walk over the cells is with one of them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    New,
    Open,
    Done,
}

/// The cells in such an order that each comes after all that it refers to. One
/// that leads to itself has no place in it, and neither has one that leads to
/// such a cell or to one that is not there.
#[must_use]
pub fn bottom_up(cells: &[Cell]) -> Vec<CellId> {
    let mut steps = vec![Step::New; cells.len()];
    let mut order = Vec::new();
    for root in 0..cells.len() {
        let mut left = vec![CellId(root)];
        while let Some(id) = left.pop() {
            let (Some(cell), Some(step)) = (cells.get(id.0), steps.get(id.0).copied()) else {
                continue;
            };
            let step_of = |below: &CellId| steps.get(below.0).copied();
            let refs = &cell.data.refs;
            let is_ready = refs.iter().all(|below| step_of(below) == Some(Step::Done));
            let next = match (step, is_ready) {
                (Step::New | Step::Open, true) => {
                    order.push(id);
                    Step::Done
                }
                (Step::New, false) => {
                    left.push(id);
                    let new = refs
                        .iter()
                        .filter(|below| step_of(below) == Some(Step::New));
                    left.extend(new);
                    Step::Open
                }
                (Step::Open, false) | (Step::Done, _) => continue,
            };
            if let Some(step) = steps.get_mut(id.0) {
                *step = next;
            }
        }
    }
    order
}

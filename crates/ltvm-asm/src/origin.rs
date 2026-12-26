//! Where in the cells of a contract its commands lie.
//!
//! The machine names a command by the hash of its cell and by its first bit in
//! it. So does this, and what the machine tells of a run can be compared with
//! the code:
//!
//! ```text
//! 53 01 bb f2e064 a1       push2 s0, s1    bit 0
//!                          leq             bit 16
//!                          throwifnot 100  bit 24
//!                          sub             bit 48
//! ```
//!
//! A bit is counted from the start of the cell, even if the code does not start
//! there: a method table keeps the number of a method and its code in one cell.

use alloc::vec::Vec;

use ltvm_cell::Hash;

use crate::code::BodyId;

/// Where a command lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin {
    pub cell: Hash,
    pub bit: usize,
}

/// Where every command of a [`Code`](crate::Code) lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origins {
    /// For each body, those of its commands. None if the cell has no hash of
    /// its own.
    bodies: Vec<Vec<Option<Origin>>>,
}

impl Origins {
    pub(crate) fn new(bodies: Vec<Vec<Option<Origin>>>) -> Self {
        Self { bodies }
    }

    /// The command of the body with this number, counted from zero.
    #[must_use]
    pub fn of(&self, body: BodyId, command: usize) -> Option<Origin> {
        let commands = self.bodies.get(body.0)?;
        commands.get(command).copied().flatten()
    }
}

//! The blocks of a function as they were found, each with the commands behind it.
//!
//! [`tidy`](crate::tidy) joins blocks and passes by those that do nothing, and
//! with them goes what the machine did there. So the way of a run is looked for
//! among the blocks before that, here called legs, and each leg knows where it
//! went:
//!
//! ```text
//! legs             commands          block
//! 0                ldu, xchg         b0, from its first instruction
//! 1 after 0        drop              none: it did nothing but jump on
//! 2 after 1        inc               b0, from its second instruction
//! ```

use alloc::vec::Vec;

use ltvm::{Block, BlockId};
use ltvm_asm::BodyId;

/// A block before it was tidied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Leg {
    pub(crate) commands: Vec<Passed>,
    /// How many instructions they have become.
    pub(crate) insts: usize,
    /// Where its exit leads, in the order of [`Block::ways`].
    pub(crate) ways: Vec<LegId>,
    pub(crate) handler: Option<LegId>,
    /// None if nothing is left of it.
    pub(crate) home: Option<Home>,
    /// Whether the exit of the block it is in is its own.
    pub(crate) has_exit: bool,
}

/// The place of a leg in its function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LegId(pub(crate) usize);

/// A command that was gone past, or code that was come to and is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Passed {
    pub(crate) body: BodyId,
    /// None for such code: the machine tells no command of it.
    pub(crate) command: Option<usize>,
    /// How many instructions the leg had before it.
    pub(crate) insts: usize,
}

/// Where a leg is in the function that was made of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Home {
    pub(crate) block: BlockId,
    /// How many instructions of the block come before those of the leg.
    pub(crate) insts: usize,
    /// Whether the block starts with it.
    pub(crate) is_first: bool,
}

impl Home {
    /// The start of a block.
    pub(crate) fn first(block: BlockId) -> Self {
        Self {
            block,
            insts: 0,
            is_first: true,
        }
    }

    /// The rest of a block that has so many instructions already.
    pub(crate) fn after(block: BlockId, insts: usize) -> Self {
        Self {
            block,
            insts,
            is_first: false,
        }
    }
}

impl Leg {
    /// It is not known yet what becomes of the block.
    pub(crate) fn new(block: &Block, commands: Vec<Passed>) -> Self {
        let ways = block.ways().map(|way| LegId(way.target.block.0));
        let mut ways: Vec<LegId> = ways.collect();
        // That of an error is the last one.
        let handler = block.handler.as_ref().and_then(|_| ways.pop());
        Self {
            commands,
            insts: block.body.len(),
            ways,
            handler,
            home: None,
            has_exit: false,
        }
    }
}

//! Blocks that need not be written again.
//!
//! A function is written several times, each time with other orders for the stack where
//! ways meet. Most blocks see nothing of that: their stack starts as it did, and the
//! blocks that they lead to want it as they did. Such a block would become what it
//! was, so it is taken from the try before. For that each keeps all that it has looked
//! at while it was written, and all that it has left for the others.

use alloc::{collections::BTreeMap, rc::Rc, vec::Vec};

use ltvm::{BlockId, Value};

use crate::{place::Placed, stack::Stack};

/// The names of the values on the stack where a block starts.
pub(crate) type Layout = Rc<[Value]>;
pub(crate) type Layouts = BTreeMap<BlockId, Layout>;

/// A block that is written.
pub(crate) struct Trace {
    pub(crate) placed: Placed,
    /// What it costs, as often as it is run.
    pub(crate) gas: usize,
    pub(crate) start: Layout,
    /// How many new names it has given.
    pub(crate) names: u32,
    pub(crate) trail: Trail,
}

/// What a block has asked of the others and left for them.
#[derive(Default)]
pub(crate) struct Trail {
    /// What the blocks that it leads to have wanted, but for what it has chosen itself.
    asked: Vec<(BlockId, Wanted)>,
    pub(crate) laid: Vec<(BlockId, Layout)>,
    pub(crate) arrivals: Vec<(BlockId, Rc<Arrival>)>,
}

/// In which order a block wants the stack when a way comes to it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// So it is written: a way before has chosen that.
    Laid(Layout),
    /// So it was best in the try before.
    Wished(Layout),
    /// The way may choose.
    Anything,
}

/// How the stack comes to a block by one way.
pub(crate) struct Arrival {
    pub(crate) from: BlockId,
    pub(crate) stack: Stack,
    pub(crate) args: Vec<Value>,
}

impl Trail {
    pub(crate) fn ask(&mut self, block: BlockId, wanted: &Wanted) {
        if !self.laid.iter().any(|(own, _)| *own == block) {
            self.asked.push((block, wanted.clone()));
        }
    }
}

impl Trace {
    /// Whether the block would be written the same way again.
    pub(crate) fn is_same(&self, start: &Layout, wanted: impl Fn(BlockId) -> Wanted) -> bool {
        let mut asked = self.trail.asked.iter();
        self.start == *start && asked.all(|(block, known)| wanted(*block) == *known)
    }
}

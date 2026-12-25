//! Which values must be on the stack where a block starts.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use ltvm::{Block, BlockId, Value};

use crate::graph::Graph;

/// The values made before a block and read in it or after it, without its own
/// parameters.
pub(crate) struct Live {
    into: BTreeMap<BlockId, BTreeSet<Value>>,
}

impl Live {
    /// Goes from the last blocks to the first until nothing changes.
    pub(crate) fn new(blocks: &[Block], graph: &Graph) -> Self {
        let own: BTreeMap<BlockId, Vec<Value>> = blocks
            .iter()
            .enumerate()
            .map(|(place, block)| (BlockId(place), block.makes().collect()))
            .collect();
        let mut into: BTreeMap<BlockId, BTreeSet<Value>> = BTreeMap::new();
        let mut is_changed = true;
        while is_changed {
            is_changed = false;
            for id in graph.order.iter().rev() {
                let block = blocks.get(id.0).expect("the order is of these blocks");
                let mut needed: BTreeSet<Value> = block.reads().collect();
                for after in graph.after.get(id).into_iter().flatten() {
                    needed.extend(into.get(after).into_iter().flatten());
                }
                for value in own.get(id).into_iter().flatten() {
                    needed.remove(value);
                }
                if into.get(id) != Some(&needed) {
                    into.insert(*id, needed);
                    is_changed = true;
                }
            }
        }
        Self { into }
    }

    /// What must be there as the block starts.
    pub(crate) fn before(&self, block: BlockId) -> BTreeSet<Value> {
        self.into.get(&block).cloned().unwrap_or_default()
    }

    /// Keeps one more value over a block.
    pub(crate) fn keep(&mut self, block: BlockId, value: Value) {
        self.into.entry(block).or_default().insert(value);
    }
}

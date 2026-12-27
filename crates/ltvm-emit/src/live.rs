//! Which values must be on the stack where a block starts.

use alloc::{vec, vec::Vec};

use ltvm::{Block, BlockId, Value};

use crate::graph::Graph;

/// The values made before a block and read in it or after it, without its own
/// parameters.
pub(crate) struct Live {
    into: Vec<Values>,
}

/// Some values in the order of their names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Values(Vec<Value>);

impl Live {
    /// Goes from the last blocks to the first until nothing changes. What a block needs
    /// only grows on the way, so equally many values are the same ones.
    pub(crate) fn new(blocks: &[Block], graph: &Graph) -> Self {
        let makers = find_makers(blocks);
        let maker_of = |value: Value| makers.get(place_of(value)).copied().flatten();
        let mut into = vec![Values::default(); blocks.len()];
        let mut seen = vec![0_usize; makers.len()];
        let mut turn = 0;
        let mut needed = Vec::new();
        let mut is_changed = true;
        while is_changed {
            is_changed = false;
            for id in graph.order.iter().rev() {
                turn += 1;
                needed.clear();
                let mut need = |value: Value| {
                    let seen = seen.get_mut(place_of(value));
                    let is_new = seen.is_none_or(|seen| core::mem::replace(seen, turn) != turn);
                    if is_new && maker_of(value) != Some(*id) {
                        needed.push(value);
                    }
                };
                let block = blocks.get(id.0).expect("the order is of these blocks");
                block.reads().for_each(&mut need);
                for after in graph.after(*id) {
                    let after = into.get(after.0).map(Values::iter);
                    after.into_iter().flatten().for_each(&mut need);
                }
                let own = into.get_mut(id.0).expect("every block has its values");
                if own.0.len() != needed.len() {
                    *own = needed.iter().copied().collect();
                    is_changed = true;
                }
            }
        }
        Self { into }
    }

    /// What must be there as the block starts.
    pub(crate) fn before(&self, block: BlockId) -> &Values {
        let values = self.into.get(block.0);
        values.expect("every block has its values")
    }

    /// Keeps one more value over a block.
    pub(crate) fn keep(&mut self, block: BlockId, value: Value) {
        if let Some(Values(values)) = self.into.get_mut(block.0)
            && let Err(place) = values.binary_search(&value)
        {
            values.insert(place, value);
        }
    }
}

impl Values {
    pub(crate) fn contains(&self, value: Value) -> bool {
        self.0.binary_search(&value).is_ok()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Value> {
        self.0.iter().copied()
    }
}

impl FromIterator<Value> for Values {
    fn from_iter<T: IntoIterator<Item = Value>>(values: T) -> Self {
        let mut values: Vec<Value> = values.into_iter().collect();
        values.sort_unstable();
        values.dedup();
        Self(values)
    }
}

/// For each value the block that makes it, if there is one.
fn find_makers(blocks: &[Block]) -> Vec<Option<BlockId>> {
    let values = |block: &'_ Block| block.makes().chain(block.reads()).max();
    let last = blocks.iter().filter_map(values).max();
    let mut makers = vec![None; last.map_or(0, |last| place_of(last) + 1)];
    for (place, block) in blocks.iter().enumerate() {
        for value in block.makes() {
            if let Some(maker) = makers.get_mut(place_of(value)) {
                *maker = Some(BlockId(place));
            }
        }
    }
    makers
}

fn place_of(value: Value) -> usize {
    usize::try_from(value.0).expect("so many names have fitted into memory")
}

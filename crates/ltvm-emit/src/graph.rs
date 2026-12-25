//! Which blocks lead to which, in what order they can be written, and where
//! the loops are.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Made};

/// The ways of a function that starts with block 0. Blocks that are not reached
/// have no place in it.
pub(crate) struct Graph {
    /// Every block after all that lead to it, but for the ways back in loops.
    pub(crate) order: Vec<BlockId>,
    places: BTreeMap<BlockId, usize>,
    pub(crate) after: BTreeMap<BlockId, Vec<BlockId>>,
    pub(crate) before: BTreeMap<BlockId, Vec<BlockId>>,
    /// Where an error in a block goes. It is among the ways above too.
    pub(crate) handlers: BTreeMap<BlockId, BlockId>,
    /// The last block that every way to this one goes through.
    pub(crate) dominator: BTreeMap<BlockId, BlockId>,
    /// The first block of each loop, and all blocks in it.
    pub(crate) loops: BTreeMap<BlockId, BTreeSet<BlockId>>,
    /// Blocks whose first parameter is the count that a `repeat` has left.
    pub(crate) counted: BTreeSet<BlockId>,
}

impl Graph {
    pub(crate) fn new(blocks: &[Block]) -> Self {
        let mut after = BTreeMap::new();
        for (place, block) in blocks.iter().enumerate() {
            let targets = block.ways().map(|way| way.target.block);
            after.insert(BlockId(place), targets.collect::<Vec<_>>());
        }
        let ways = blocks.iter().flat_map(Block::ways);
        let counted = ways.filter(|way| way.made == Made::First);
        let counted = counted.map(|way| way.target.block).collect();
        let order = order_of(&after);
        after.retain(|id, _| order.contains_key(id));
        let mut listed: Vec<BlockId> = order.keys().copied().collect();
        listed.sort_unstable_by_key(|id| order.get(id));
        let mut before: BTreeMap<BlockId, Vec<BlockId>> = BTreeMap::new();
        for id in &listed {
            for target in after.get(id).into_iter().flatten() {
                before.entry(*target).or_default().push(*id);
            }
        }
        let handlers = listed.iter().filter_map(|id| {
            let handler = blocks.get(id.0)?.handler.as_ref()?;
            Some((*id, handler.block))
        });
        let mut graph = Self {
            handlers: handlers.collect(),
            order: listed,
            places: order,
            after,
            before,
            dominator: BTreeMap::new(),
            loops: BTreeMap::new(),
            counted,
        };
        graph.find_dominators();
        graph.find_loops();
        graph
    }

    /// Whether every way to the block goes through the first one.
    pub(crate) fn dominates(&self, first: BlockId, block: BlockId) -> bool {
        let mut block = block;
        loop {
            if block == first {
                return true;
            }
            match self.dominator.get(&block) {
                Some(above) if self.places.get(above) >= self.places.get(&first) => block = *above,
                Some(_) | None => return false,
            }
        }
    }

    pub(crate) fn is_reached_once(&self, block: BlockId) -> bool {
        self.before
            .get(&block)
            .is_none_or(|before| before.len() == 1)
    }

    /// Whether every loop is entered only at its first block.
    pub(crate) fn has_whole_loops(&self) -> bool {
        self.order.iter().all(|from| {
            let targets = self.after.get(from).into_iter().flatten();
            let mut back = targets.filter(|to| self.is_back(*from, **to));
            back.all(|to| self.dominates(*to, *from))
        })
    }

    /// Whether the way leads back in the order of blocks.
    pub(crate) fn is_back(&self, from: BlockId, to: BlockId) -> bool {
        self.places.get(&to) <= self.places.get(&from)
    }

    /// The loops around a block, from the outer one in, by their first blocks.
    pub(crate) fn loops_of(&self, block: BlockId) -> Vec<BlockId> {
        let around = self.loops.iter().filter(|(_, body)| body.contains(&block));
        let mut around: Vec<BlockId> = around.map(|(first, _)| *first).collect();
        around.sort_unstable_by_key(|first| self.places.get(first));
        around
    }

    /// Goes over the blocks until nothing changes: the nearest block above two
    /// is found by going up from the one that comes later.
    fn find_dominators(&mut self) {
        let mut is_changed = true;
        while is_changed {
            is_changed = false;
            for id in self.order.iter().skip(1) {
                let known = self.before.get(id).into_iter().flatten().filter(|above| {
                    self.dominator.contains_key(above) || Some(*above) == self.order.first()
                });
                let above = known.copied().reduce(|one, other| self.meet(one, other));
                if let Some(above) = above
                    && self.dominator.insert(*id, above) != Some(above)
                {
                    is_changed = true;
                }
            }
        }
    }

    fn meet(&self, mut one: BlockId, mut other: BlockId) -> BlockId {
        while one != other {
            let is_later = self.places.get(&one) > self.places.get(&other);
            let later = if is_later { &mut one } else { &mut other };
            *later = *self
                .dominator
                .get(later)
                .expect("the first block is above all");
        }
        one
    }

    fn find_loops(&mut self) {
        for from in &self.order {
            for to in self.after.get(from).into_iter().flatten() {
                if !self.is_back(*from, *to) || !self.dominates(*to, *from) {
                    continue;
                }
                let body = self.loops.entry(*to).or_default();
                body.insert(*to);
                let mut left = vec![*from];
                while let Some(id) = left.pop() {
                    if body.insert(id) {
                        left.extend(self.before.get(&id).into_iter().flatten());
                    }
                }
            }
        }
    }
}

/// The place of each block that is reached from block 0. A block is done after
/// all it leads to, and the order is that from its end.
fn order_of(after: &BTreeMap<BlockId, Vec<BlockId>>) -> BTreeMap<BlockId, usize> {
    let mut done = Vec::new();
    let mut seen = BTreeSet::from([BlockId(0)]);
    let mut left = vec![(BlockId(0), 0)];
    while let Some((id, next)) = left.pop() {
        match after.get(&id).and_then(|targets| targets.get(next)) {
            Some(target) => {
                left.push((id, next + 1));
                if seen.insert(*target) {
                    left.push((*target, 0));
                }
            }
            None => done.push(id),
        }
    }
    let order = done.into_iter().rev().enumerate();
    order.map(|(place, id)| (id, place)).collect()
}

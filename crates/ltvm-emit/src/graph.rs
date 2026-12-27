//! Which blocks lead to which, in what order they can be written, and where
//! the loops are.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Flow, Made};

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
    /// Arms of forks in a loop from which it can be left, though not from the other
    /// arm. Each is here with the loop. Most turns do not go there: the loop would
    /// have ended.
    pub(crate) rare: BTreeMap<BlockId, BlockId>,
    /// Blocks whose first parameter is the count that a `repeat` has left.
    pub(crate) counted: BTreeSet<BlockId>,
    flow: Flow,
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
        let flow = Flow::new(blocks);
        let listed = flow.order().to_vec();
        after.retain(|id, _| flow.is_reached(*id));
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
            places: listed.iter().copied().zip(0..).collect(),
            dominator: listed
                .iter()
                .filter_map(|id| Some((*id, flow.above(*id)?)))
                .collect(),
            order: listed,
            after,
            before,
            loops: BTreeMap::new(),
            rare: BTreeMap::new(),
            counted,
            flow,
        };
        graph.find_loops();
        graph.find_rare();
        graph
    }

    /// Whether every way to the block goes through the first one.
    pub(crate) fn dominates(&self, first: BlockId, block: BlockId) -> bool {
        self.flow.dominates(first, block)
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

    /// In how many loops the block is run by every turn, or by most.
    pub(crate) fn depth_of(&self, block: BlockId) -> usize {
        let around = self.loops_of(block);
        let is_common = |first: &&BlockId| {
            let mut rare = self.rare.iter().filter(|(_, own)| own == first);
            !rare.any(|(arm, _)| self.dominates(*arm, block))
        };
        around.iter().filter(is_common).count()
    }

    fn find_rare(&mut self) {
        for id in &self.order {
            let Some(first) = self.loops_of(*id).last().copied() else {
                continue;
            };
            let Some(body) = self.loops.get(&first) else {
                continue;
            };
            let [yes, no] = self.after.get(id).map_or(&[][..], Vec::as_slice) else {
                continue;
            };
            let leaves = |arm: &BlockId| {
                let own = body.iter().filter(|id| self.dominates(*arm, **id));
                let mut after = own.filter_map(|id| self.after.get(id)).flatten();
                self.is_reached_once(*arm) && after.any(|to| !body.contains(to))
            };
            let arm = match (leaves(yes), leaves(no)) {
                (true, false) => *yes,
                (false, true) => *no,
                (true, true) | (false, false) => continue,
            };
            if body.contains(yes) && body.contains(no) {
                self.rare.insert(arm, first);
            }
        }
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

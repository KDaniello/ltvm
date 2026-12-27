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
    /// The place of each block in that order.
    places: Vec<Option<usize>>,
    after: Vec<Vec<BlockId>>,
    before: Vec<Vec<BlockId>>,
    /// Where an error in a block goes. It is among the ways above too.
    pub(crate) handlers: BTreeMap<BlockId, BlockId>,
    /// The first block of each loop, and all blocks in it.
    pub(crate) loops: BTreeMap<BlockId, BTreeSet<BlockId>>,
    /// For each block the loops around it, from the outer one in.
    around: Vec<Vec<BlockId>>,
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
        let ways = blocks.iter().flat_map(Block::ways);
        let counted = ways.filter(|way| way.made == Made::First);
        let counted = counted.map(|way| way.target.block).collect();
        let flow = Flow::new(blocks);
        let order = flow.order().to_vec();
        let mut places = vec![None; blocks.len()];
        let mut after = vec![Vec::new(); blocks.len()];
        let mut before = vec![Vec::new(); blocks.len()];
        let mut handlers = BTreeMap::new();
        for (place, id) in order.iter().enumerate() {
            let block = blocks.get(id.0).expect("the order is of these blocks");
            let targets: Vec<BlockId> = block.ways().map(|way| way.target.block).collect();
            for target in &targets {
                let before: Option<&mut Vec<BlockId>> = before.get_mut(target.0);
                before.expect("a way leads to a block").push(*id);
            }
            if let (Some(own), Some(ways)) = (places.get_mut(id.0), after.get_mut(id.0)) {
                *own = Some(place);
                *ways = targets;
            }
            if let Some(handler) = &block.handler {
                handlers.insert(*id, handler.block);
            }
        }
        let mut graph = Self {
            order,
            places,
            after,
            before,
            handlers,
            loops: BTreeMap::new(),
            around: Vec::new(),
            rare: BTreeMap::new(),
            counted,
            flow,
        };
        graph.find_loops();
        graph.around = graph.find_around(blocks.len());
        graph.find_rare();
        graph
    }

    /// Where the block leads, the handler last. Nowhere if it is not reached.
    pub(crate) fn after(&self, block: BlockId) -> &[BlockId] {
        self.after.get(block.0).map_or(&[], Vec::as_slice)
    }

    /// The blocks that lead to this one.
    pub(crate) fn before(&self, block: BlockId) -> &[BlockId] {
        self.before.get(block.0).map_or(&[], Vec::as_slice)
    }

    /// The last block that every way to this one goes through.
    pub(crate) fn above(&self, block: BlockId) -> Option<BlockId> {
        self.flow.above(block)
    }

    /// Whether every way to the block goes through the first one.
    pub(crate) fn dominates(&self, first: BlockId, block: BlockId) -> bool {
        self.flow.dominates(first, block)
    }

    pub(crate) fn is_reached_once(&self, block: BlockId) -> bool {
        self.before(block).len() <= 1
    }

    /// Whether every loop is entered only at its first block.
    pub(crate) fn has_whole_loops(&self) -> bool {
        self.order.iter().all(|from| {
            let targets = self.after(*from).iter();
            let mut back = targets.filter(|to| self.is_back(*from, **to));
            back.all(|to| self.dominates(*to, *from))
        })
    }

    /// Whether the way leads back in the order of blocks.
    pub(crate) fn is_back(&self, from: BlockId, to: BlockId) -> bool {
        self.place_of(to) <= self.place_of(from)
    }

    fn place_of(&self, block: BlockId) -> Option<usize> {
        self.places.get(block.0).copied().flatten()
    }

    /// The loops around a block, from the outer one in, by their first blocks.
    pub(crate) fn loops_of(&self, block: BlockId) -> &[BlockId] {
        self.around.get(block.0).map_or(&[], Vec::as_slice)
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
            let [yes, no] = self.after(*id) else {
                continue;
            };
            let leaves = |arm: &BlockId| {
                let own = body.iter().filter(|id| self.dominates(*arm, **id));
                let mut after = own.flat_map(|id| self.after(*id));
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
            for to in self.after.get(from.0).into_iter().flatten() {
                if !self.is_back(*from, *to) || !self.dominates(*to, *from) {
                    continue;
                }
                let body = self.loops.entry(*to).or_default();
                body.insert(*to);
                let mut left = vec![*from];
                while let Some(id) = left.pop() {
                    if body.insert(id) {
                        left.extend(self.before.get(id.0).into_iter().flatten());
                    }
                }
            }
        }
    }

    fn find_around(&self, count: usize) -> Vec<Vec<BlockId>> {
        let mut firsts: Vec<BlockId> = self.loops.keys().copied().collect();
        firsts.sort_unstable_by_key(|first| self.place_of(*first));
        let mut around = vec![Vec::new(); count];
        for first in firsts {
            for id in self.loops.get(&first).into_iter().flatten() {
                if let Some(around) = around.get_mut(id.0) {
                    around.push(first);
                }
            }
        }
        around
    }
}

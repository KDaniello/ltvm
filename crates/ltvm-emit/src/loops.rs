//! Prepares the blocks for a machine that has only whole loops.
//!
//! In TVM a loop is one piece of code that is run again from its start. So a
//! loop must be entered at one block, and that block must be entered from
//! outside in one place, where the loop is begun. Both are made so here:
//!
//! ```text
//! before              after
//! a ─> b <─┐          a ─> d(0) ─┐      d chooses by a number:
//! a ─> c   │          a ─> d(1) ─┴> d   0 leads to b, 1 to c
//!      b ─> c ─┘      c ─> d(0)
//! ```
//!
//! The way with a chooser is that of LLVM for WebAssembly, which has the same
//! loops: `WebAssemblyFixIrreducibleControlFlow`.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Exit, Immediate, Inst, Int, Made, Op, Target, Value, Way};
use ltvm_asm::{arithmetic, tuple};

use crate::{
    graph::Graph,
    live::Live,
    native::{carry_results, join_counts},
};

/// So many times more names than values are no great gaps.
const GAPS_MAX: u32 = 8;

/// Blocks that lead to each other, and those of them that are led to from
/// outside.
struct Circle {
    body: BTreeSet<BlockId>,
    entries: Vec<BlockId>,
}

/// Gives new names to values.
pub(crate) struct Names(u32);

impl Names {
    fn after(blocks: &[Block]) -> Self {
        let own = blocks.iter().flat_map(Block::makes);
        Self(own.map(|value| value.0 + 1).max().unwrap_or(0))
    }

    pub(crate) fn next(&mut self) -> Value {
        let value = Value(self.0);
        self.0 += 1;
        value
    }

    fn many(&mut self, count: usize) -> Vec<Value> {
        (0..count).map(|_| self.next()).collect()
    }
}

/// Makes every loop have one way in.
pub(crate) fn prepare(mut blocks: Vec<Block>) -> Vec<Block> {
    close_gaps(&mut blocks);
    let mut names = Names::after(&blocks);
    // The first block must not be a part of a loop itself, and a handler is set on
    // the way to a block.
    let is_first_met = blocks
        .iter()
        .flat_map(Block::ways)
        .any(|way| way.target.block == BlockId(0));
    let is_handled = blocks.first().is_some_and(|block| block.handler.is_some());
    if is_first_met || is_handled {
        blocks = add_first(blocks, &mut names);
    }
    let mut is_spelled = false;
    let mut graph = Graph::new(&blocks);
    while let Some(circle) = find_circle(&graph) {
        if is_spelled {
            add_chooser(&mut blocks, &circle, &mut names);
        } else {
            blocks = spell_out(blocks, &mut names);
            is_spelled = true;
        }
        graph = Graph::new(&blocks);
    }
    // Most functions have neither, and nothing below makes them.
    let has_loops = !graph.loops.is_empty();
    let has_handlers = !graph.handlers.is_empty();
    if has_loops {
        join_counts(&mut blocks, &mut names);
    }
    skip_jumps(&mut blocks);
    if has_handlers {
        part_from_handlers(&mut blocks, &mut names);
    }
    if has_loops {
        add_starts(&mut blocks, &mut names);
        carry_results(&mut blocks, &mut names);
    }
    if has_handlers {
        part_handlers(&mut blocks, &mut names);
    }
    blocks
}

/// Gives new names to the values, in the same order but without gaps, if there are
/// great ones: what is known of a value lies in a list with a place for each name.
fn close_gaps(blocks: &mut [Block]) {
    let mut made: Vec<Value> = blocks.iter().flat_map(Block::makes).collect();
    made.sort_unstable();
    let count = u32::try_from(made.len()).unwrap_or(u32::MAX);
    let last = made.last().map_or(0, |last| last.0);
    if last <= count.saturating_mul(GAPS_MAX) {
        return;
    }
    let name = |value: &mut Value| {
        let place = made.partition_point(|made| *made < *value);
        *value = Value(u32::try_from(place).expect("there are fewer than the greatest name"));
    };
    for block in blocks {
        block.params.iter_mut().for_each(name);
        for inst in &mut block.body {
            inst.args.iter_mut().chain(&mut inst.results).for_each(name);
        }
        block.exit.reads_mut().into_iter().for_each(name);
        for target in targets(block) {
            target.args.iter_mut().for_each(name);
        }
    }
}

/// Leads past blocks that only hand values on. Else the stack would be put into
/// one order for them, and then into another for the block after them.
fn skip_jumps(blocks: &mut [Block]) {
    for place in 1..blocks.len() {
        let id = BlockId(place);
        let Some(block) = blocks.get(place) else {
            continue;
        };
        let Exit::Jump(next) = &block.exit else {
            continue;
        };
        let is_empty = block.body.is_empty() && block.handler.is_none();
        let is_own = |other: &Block| other.reads().all(|value| !block.params.contains(&value));
        let others = blocks.iter().enumerate().filter(|(own, _)| *own != place);
        let mut others = others.map(|(_, other)| other);
        if !is_empty || next.block == id || !others.all(is_own) {
            continue;
        }
        let (params, next) = (block.params.clone(), next.clone());
        for way in blocks.iter_mut().flat_map(Block::ways_mut) {
            // What an exit makes has no name yet, and only a block can give it one.
            if way.target.block != id || way.made != Made::Nothing {
                continue;
            }
            let given = &way.target.args;
            let args = next.args.iter().map(|arg| {
                let place = params.iter().position(|param| param == arg);
                let given = place.and_then(|place| given.get(place));
                given.copied().unwrap_or(*arg)
            });
            *way.target = to(next.block, args.collect());
        }
        let is_led_to = |block: &Block| block.ways().any(|way| way.target.block == id);
        if !blocks.iter().any(is_led_to)
            && let Some(block) = blocks.get_mut(place)
        {
            // Nobody comes here now, so it reads nothing either.
            block.exit = Exit::Unreachable;
        }
    }
}

/// Puts an empty block before some of those with a handler, so that the machine
/// sets the handler there. It remembers where to return at that moment, and
/// that must be the same place for all the code under the handler:
///
/// - Before the first block of a loop. The loop is then begun before the
///   handlers inside it are set.
/// - Before a block where ways meet, if the handler was not set before they have
///   parted. Otherwise it would be set in the arms of a fork, and return to
///   where the arms do.
fn part_from_handlers(blocks: &mut Vec<Block>, names: &mut Names) {
    let graph = Graph::new(blocks);
    for id in &graph.order {
        let handler_of = |id: &BlockId| blocks.get(id.0).and_then(|block| block.handler.as_ref());
        let Some(handler) = handler_of(id) else {
            continue;
        };
        let is_set_before = graph.above(*id).as_ref().and_then(handler_of) == Some(handler);
        let is_loop = graph.loops.contains_key(id);
        if !is_loop && (is_set_before || graph.is_reached_once(*id)) {
            continue;
        }
        let count = blocks.get(id.0).map_or(0, |block| block.params.len());
        let new = BlockId(blocks.len());
        for target in blocks.iter_mut().flat_map(targets) {
            if target.block == *id {
                target.block = new;
            }
        }
        blocks.push(jump(names.many(count), *id));
    }
}

/// A block that hands its parameters on.
fn jump(params: Vec<Value>, to: BlockId) -> Block {
    Block {
        exit: Exit::Jump(Target {
            block: to,
            args: params.clone(),
        }),
        params,
        body: vec![],
        handler: None,
    }
}

fn add_first(blocks: Vec<Block>, names: &mut Names) -> Vec<Block> {
    let count = blocks.first().map_or(0, |block| block.params.len());
    let params = names.many(count);
    let last = BlockId(blocks.len());
    let first = jump(params, last);
    let mut blocks = blocks;
    // The old first block goes to the end, and all ways to it with it.
    for target in blocks.iter_mut().flat_map(targets) {
        if target.block == BlockId(0) {
            target.block = last;
        }
    }
    let old = blocks.first_mut().map(|old| core::mem::replace(old, first));
    blocks.extend(old);
    blocks
}

/// A loop that is entered at several blocks, if there is one. Looks at a loop and
/// then at what is left of it without its first block.
fn find_circle(graph: &Graph) -> Option<Circle> {
    if graph.has_whole_loops() {
        return None;
    }
    let mut regions: Vec<BTreeSet<BlockId>> = vec![graph.order.iter().copied().collect()];
    while let Some(region) = regions.pop() {
        for circle in circles(graph, &region) {
            let is_entry = |id: &&BlockId| {
                let mut before = graph.before(**id).iter();
                before.any(|from| !circle.contains(from))
            };
            let entries: Vec<BlockId> = circle.iter().filter(is_entry).copied().collect();
            if entries.len() > 1 {
                let body = circle;
                return Some(Circle { body, entries });
            }
            let mut inner = circle;
            for entry in &entries {
                inner.remove(entry);
            }
            regions.push(inner);
        }
    }
    None
}

/// The groups of blocks in which each leads to each other.
fn circles(graph: &Graph, region: &BTreeSet<BlockId>) -> Vec<BTreeSet<BlockId>> {
    let mut found = Vec::new();
    let mut left = region.clone();
    while let Some(start) = left.first().copied() {
        let forward = reached(|id| graph.after(id), start, &left);
        let backward = reached(|id| graph.before(id), start, &left);
        let circle: BTreeSet<BlockId> = forward.intersection(&backward).copied().collect();
        for id in &circle {
            left.remove(id);
        }
        left.remove(&start);
        if !circle.is_empty() {
            found.push(circle);
        }
    }
    found
}

/// The blocks that a step or more leads to. The start is among them only if
/// something leads back to it.
fn reached<'a>(
    ways: impl Fn(BlockId) -> &'a [BlockId],
    start: BlockId,
    region: &BTreeSet<BlockId>,
) -> BTreeSet<BlockId> {
    let mut found = BTreeSet::new();
    let mut left = vec![start];
    while let Some(id) = left.pop() {
        for next in ways(id) {
            if region.contains(next) && found.insert(*next) {
                left.push(*next);
            }
        }
    }
    found
}

/// Gives every block all it reads as parameters, so that blocks can be put
/// between any two others.
fn spell_out(mut blocks: Vec<Block>, names: &mut Names) -> Vec<Block> {
    let graph = Graph::new(&blocks);
    let live = Live::new(&blocks, &graph);
    let mut own: Vec<BTreeMap<Value, Value>> = Vec::new();
    for place in 0..blocks.len() {
        let read = live.before(BlockId(place));
        own.push(read.iter().map(|value| (value, names.next())).collect());
    }
    for (place, block) in blocks.iter_mut().enumerate() {
        let here = own.get(place).expect("every block has its names");
        let rename = |value: &mut Value| *value = *here.get(value).unwrap_or(value);
        for inst in &mut block.body {
            inst.args.iter_mut().for_each(rename);
        }
        block.exit.reads_mut().into_iter().for_each(rename);
        for Way { target, made } in block.ways_mut() {
            target.args.iter_mut().for_each(rename);
            let there = own.get(target.block.0).expect("a way leads to a block");
            let more = there.keys().map(|value| *here.get(value).unwrap_or(value));
            // The parameter that a loop makes stays the first one.
            let at = usize::from(made != Made::First && graph.counted.contains(&target.block));
            let at = at.min(target.args.len());
            target.args.splice(at..at, more);
        }
    }
    for (place, block) in blocks.iter_mut().enumerate() {
        let here = own.get(place).expect("every block has its names");
        let at = usize::from(graph.counted.contains(&BlockId(place)));
        block.params.splice(at..at, here.values().copied());
    }
    blocks
}

/// Puts a block before the entries of a loop. It gets the parameters of all of
/// them and a number that tells which one is meant.
fn add_chooser(blocks: &mut Vec<Block>, circle: &Circle, names: &mut Names) {
    let Circle { body, entries } = circle;
    let counts: Vec<usize> = entries
        .iter()
        .map(|id| blocks.get(id.0).map_or(0, |block| block.params.len()))
        .collect();
    let chooser = BlockId(blocks.len());
    blocks.extend(chain(chooser, entries, &counts, names));
    let ways_in = blocks.len();
    // The ways from outside and those from inside are kept apart, or the blocks
    // between would themselves be entries.
    for _ in [false, true] {
        for (place, count) in counts.iter().enumerate() {
            blocks.push(way_in(place, *count, &counts, chooser, names));
        }
    }
    for (from, block) in blocks.iter_mut().take(chooser.0).enumerate() {
        let is_inside = body.contains(&BlockId(from));
        let first = ways_in + if is_inside { entries.len() } else { 0 };
        for target in targets(block) {
            if let Some(place) = entries.iter().position(|entry| *entry == target.block) {
                target.block = BlockId(first + place);
            }
        }
    }
}

/// The chooser itself: each block of it takes one entry or leaves it to the
/// next, and the last entry is all that is left.
fn chain(first: BlockId, entries: &[BlockId], counts: &[usize], names: &mut Names) -> Vec<Block> {
    let number = names.next();
    let mut taken = vec![number];
    let mut blocks = Vec::new();
    for (place, (entry, count)) in entries.iter().zip(counts).enumerate() {
        let params = names.many(*count);
        taken.extend(&params);
        let entry = to(*entry, params);
        let is_last = place + 1 == entries.len();
        let mut block = Block {
            params: vec![],
            body: vec![],
            exit: Exit::Jump(entry.clone()),
            handler: None,
        };
        if !is_last {
            let condition = names.next();
            block.body.push(Inst {
                op: arithmetic::EQINT,
                args: vec![number],
                results: vec![condition],
                immediates: vec![Immediate::Number(small(place))],
            });
            block.exit = Exit::Branch {
                condition,
                yes: entry,
                no: to(BlockId(first.0 + place + 1), vec![]),
            };
        }
        blocks.push(block);
    }
    if let Some(block) = blocks.first_mut() {
        block.params = taken;
    }
    blocks
}

/// Leads to the chooser with the number of one entry and its parameters. The
/// parameters of the others are not read, so they are nulls.
fn way_in(
    place: usize,
    count: usize,
    counts: &[usize],
    chooser: BlockId,
    names: &mut Names,
) -> Block {
    let params = names.many(count);
    let mut body = Vec::new();
    let mut push = |op: Op, immediates: Vec<Immediate>, names: &mut Names| {
        let value = names.next();
        body.push(Inst {
            op,
            args: vec![],
            results: vec![value],
            immediates,
        });
        value
    };
    let number = vec![Immediate::Number(small(place))];
    let mut args = vec![push(arithmetic::PUSHINT_4, number, names)];
    for (other, count) in counts.iter().enumerate() {
        if other == place {
            args.extend(&params);
        } else {
            args.extend((0..*count).map(|_| push(tuple::PUSHNULL, vec![], names)));
        }
    }
    Block {
        params,
        body,
        exit: Exit::Jump(Target {
            block: chooser,
            args,
        }),
        handler: None,
    }
}

fn to(block: BlockId, args: Vec<Value>) -> Target {
    Target { block, args }
}

fn small(place: usize) -> Int {
    Int::from(i64::try_from(place).expect("a loop has few entries"))
}

/// Puts a block before each loop, where the loop is begun.
fn add_starts(blocks: &mut Vec<Block>, names: &mut Names) {
    let graph = Graph::new(blocks);
    for (first, body) in &graph.loops {
        let count = blocks.get(first.0).map_or(0, |block| block.params.len());
        let params = names.many(count);
        let start = BlockId(blocks.len());
        for id in graph.order.iter().filter(|id| !body.contains(id)) {
            for target in blocks.get_mut(id.0).into_iter().flat_map(targets) {
                if target.block == *first {
                    target.block = start;
                }
            }
        }
        blocks.push(jump(params, *first));
    }
}

/// Gives each place where a handler is set a block of its own that leads to the
/// handler, if there are other ways to it. The machine keeps the handler as code
/// apart from all the rest, so it cannot be where ways meet.
fn part_handlers(blocks: &mut Vec<Block>, names: &mut Names) {
    let graph = Graph::new(blocks);
    let mut own: BTreeMap<(BlockId, BlockId), BlockId> = BTreeMap::new();
    let mut found = Vec::new();
    for id in &graph.order {
        if let Some(target) = blocks.get(id.0).and_then(|block| block.handler.as_ref()) {
            found.push((*id, target.block, first_under(blocks, &graph, *id)));
        }
    }
    let ways = |handler: BlockId| graph.before(handler).len();
    let same = |handler: BlockId, first: BlockId| {
        let same = |known: &&(BlockId, BlockId, BlockId)| (known.1, known.2) == (handler, first);
        found.iter().filter(same).count()
    };
    let shared = found
        .iter()
        .filter(|(_, to, first)| ways(*to) > same(*to, *first));
    for (id, to, first) in shared {
        let landing = *own.entry((*to, *first)).or_insert_with(|| {
            let count = blocks.get(to.0).map_or(0, |block| block.params.len());
            blocks.push(landing(blocks, *to, names.many(count)));
            BlockId(blocks.len() - 1)
        });
        let block = blocks
            .get_mut(id.0)
            .and_then(|block| block.handler.as_mut());
        if let Some(target) = block {
            target.block = landing;
        }
    }
}

/// The first block on the way to this one from which on its handler is set.
fn first_under(blocks: &[Block], graph: &Graph, id: BlockId) -> BlockId {
    let handler_of = |id: BlockId| blocks.get(id.0).and_then(|block| block.handler.as_ref());
    let mut first = id;
    while let Some(above) = graph.above(first)
        && handler_of(above) == handler_of(id)
    {
        first = above;
    }
    first
}

/// Leads to a handler, and is under the same outer handler as it.
fn landing(blocks: &[Block], to: BlockId, params: Vec<Value>) -> Block {
    let handler = blocks.get(to.0).and_then(|block| {
        let mut outer = block.handler.clone()?;
        for arg in &mut outer.args {
            let place = block.params.iter().position(|param| param == arg);
            *arg = place
                .and_then(|place| params.get(place))
                .copied()
                .unwrap_or(*arg);
        }
        Some(outer)
    });
    Block {
        handler,
        ..jump(params, to)
    }
}

fn targets(block: &mut Block) -> impl Iterator<Item = &mut Target> {
    block.ways_mut().map(|way| way.target)
}

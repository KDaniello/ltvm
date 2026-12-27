//! Loops that the machine can turn by itself.
//!
//! Any loop can be written as `AGAIN`, which never ends: the code in it has to
//! take the return of the function back and jump out. The machine also has loops
//! that end on their own. A turn of them costs no jump, nothing has to be kept
//! for the way out, and what comes after the loop is not carried in it:
//!
//! ```text
//! REPEAT   the first block has only the count and asks nothing else
//! UNTIL    the block that ends the loop is the one that leads back
//! WHILE    the block that ends the loop comes before all that leads back
//! ```
//!
//! The machine takes care of one way out. If there are others, each of them has
//! to put the return of the function back, as in a loop that never ends. A throw
//! is no such way: it needs no return. Loops with handlers are left as they are.
//!
//! Two things are made ready first. A loop that counts asks for the count in
//! one place, and not before the loop and again after each turn:
//!
//! ```text
//! a: repeat n in b(x) then c(x)       a: jump d(n, x)
//! b: .. repeat m in b(y) then c(y)    b: .. jump d(m, y)
//!                                     d(k, z): repeat k in b(z) then c(z)
//! ```
//!
//! And a loop that ends after a turn hands all that the code after it needs back
//! to its start, for both ways out of a turn find one stack.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Exit, Inst, Target, Value};
use ltvm_asm::tuple;

use crate::{graph::Graph, live::Live, loops::Names};

/// How a loop ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Native {
    /// The first block takes the count as this parameter, and hands on what is
    /// left of it as the other one. Neither is ever on the stack in the loop.
    Repeat { count: Value, left: Value },
    /// This block tells after each turn whether to end.
    Until { end: BlockId },
    /// This block tells before each turn whether to go on.
    While { end: BlockId },
}

/// The loops of a function that are such, by their first blocks.
#[derive(Default)]
pub(crate) struct Natives {
    by_first: BTreeMap<BlockId, Native>,
    /// Those that have other ways out.
    open: BTreeSet<BlockId>,
    /// The block of each that decides, and the first one.
    by_end: BTreeMap<BlockId, BlockId>,
}

/// What a `repeat` is asked with.
#[derive(Clone)]
struct Ask {
    count: Value,
    again: Target,
    after: Target,
}

/// The block that asks for all. It has a parameter for the values that come to
/// one place from everywhere.
struct Joined {
    asks: Vec<Ask>,
    /// What each of them brings, and the parameter for it.
    params: Vec<(Vec<Value>, Value)>,
}

impl Joined {
    /// The target of all, with parameters where they bring different values.
    fn join(&mut self, names: &mut Names, target: impl Fn(&Ask) -> &Target) -> Option<Target> {
        let first = target(self.asks.first()?).clone();
        let mut args = Vec::new();
        for at in 0..first.args.len() {
            let brought = self.asks.iter().filter_map(|ask| target(ask).args.get(at));
            let brought: Vec<Value> = brought.copied().collect();
            args.push(self.param(names, brought)?);
        }
        Some(Target { args, ..first })
    }

    fn param(&mut self, names: &mut Names, brought: Vec<Value>) -> Option<Value> {
        let same = *brought.first()?;
        if brought.iter().all(|own| *own == same) {
            return Some(same);
        }
        if let Some((_, known)) = self.params.iter().find(|(own, _)| *own == brought) {
            return Some(*known);
        }
        let param = names.next();
        self.params.push((brought, param));
        Some(param)
    }
}

impl Natives {
    pub(crate) fn find(blocks: &[Block], graph: &Graph) -> Self {
        let mut found = Self::default();
        for (first, body) in &graph.loops {
            let Some(native) = native_of(blocks, graph, *first, body) else {
                continue;
            };
            let end = match native {
                Native::Repeat { .. } => *first,
                Native::Until { end } | Native::While { end } => end,
            };
            found.by_first.insert(*first, native);
            found.by_end.insert(end, *first);
            if has_other_ways(blocks, graph, body, end) {
                found.open.insert(*first);
            }
        }
        found
    }

    pub(crate) fn of(&self, first: BlockId) -> Option<Native> {
        self.by_first.get(&first).copied()
    }

    /// Whether the return of the function must be kept while the loop turns.
    pub(crate) fn keeps_return(&self, first: BlockId) -> bool {
        self.of(first).is_none() || self.open.contains(&first)
    }

    /// The loop that this block ends.
    pub(crate) fn ended_by(&self, block: BlockId) -> Option<(BlockId, Native)> {
        let first = self.by_end.get(&block)?;
        Some((*first, self.of(*first)?))
    }

    /// Whether the value is what `repeat` has left, which nobody can see.
    pub(crate) fn hides(&self, value: Value) -> bool {
        let mut natives = self.by_first.values();
        natives.any(|native| matches!(native, Native::Repeat { left, .. } if *left == value))
    }
}

fn native_of(
    blocks: &[Block],
    graph: &Graph,
    first: BlockId,
    body: &BTreeSet<BlockId>,
) -> Option<Native> {
    if !body.iter().all(|id| blocks.get(id.0).is_some_and(is_plain)) {
        return None;
    }
    let back = graph.before.get(&first)?.iter();
    let back: Vec<BlockId> = back.filter(|id| body.contains(id)).copied().collect();
    if matches!(blocks.get(first.0)?.exit, Exit::Repeat { .. }) {
        return repeat_of(blocks, graph, first);
    }
    // The block that decides has one way out of the loop and one that stays.
    let is_end = |id: &BlockId| {
        let after = graph.after.get(id).map_or(&[][..], Vec::as_slice);
        let leaves = after.iter().filter(|to| !body.contains(to)).count();
        after.len() == 2 && leaves == 1 && graph.loops_of(*id).last() == Some(&first)
    };
    let exit_of = |id: BlockId| blocks.get(id.0).map(|block| &block.exit);
    if let [end] = back.as_slice()
        && is_end(end)
        && matches!(exit_of(*end), Some(Exit::Branch { .. }))
    {
        return Some(Native::Until { end: *end });
    }
    let mut ends = graph.order.iter().filter(|id| body.contains(id));
    let end = ends.find(|id| {
        let is_before = |from: &BlockId| from != *id && graph.dominates(**id, *from);
        let is_asking = matches!(
            exit_of(**id),
            Some(Exit::Branch { .. } | Exit::Either { .. })
        );
        is_asking && is_end(id) && back.iter().all(is_before)
    })?;
    Some(Native::While { end: *end })
}

/// Whether something else than the block that decides leaves the loop.
fn has_other_ways(blocks: &[Block], graph: &Graph, body: &BTreeSet<BlockId>, end: BlockId) -> bool {
    body.iter().filter(|id| **id != end).any(|id| {
        let mut after = graph.after.get(id).into_iter().flatten();
        let returns = |block: &Block| {
            matches!(
                block.exit,
                Exit::Return(_) | Exit::ReturnOnly(_) | Exit::ReturnAlt(_)
            )
        };
        after.any(|to| !body.contains(to)) || blocks.get(id.0).is_some_and(returns)
    })
}

/// Whether the machine can turn code like this. It has no handler, and does not
/// go to where nobody comes back from.
fn is_plain(block: &Block) -> bool {
    let leads_on = match block.exit {
        Exit::Jump(_)
        | Exit::Branch { .. }
        | Exit::Repeat { .. }
        | Exit::Either { .. }
        | Exit::Throw { .. }
        | Exit::Return(_)
        | Exit::ReturnOnly(_)
        | Exit::ReturnAlt(_)
        | Exit::Unreachable => true,
        Exit::Method { .. } | Exit::Run { .. } | Exit::Unknown { .. } => false,
    };
    leads_on && block.handler.is_none()
}

/// The first block must do nothing but count, and nobody else may read the count
/// or what is left of it.
fn repeat_of(blocks: &[Block], graph: &Graph, first: BlockId) -> Option<Native> {
    let block = blocks.get(first.0)?;
    let Exit::Repeat {
        count,
        again,
        after,
    } = &block.exit
    else {
        return None;
    };
    let body = graph.loops.get(&first)?;
    let leaves = body.contains(&again.block) && !body.contains(&after.block);
    let is_only = graph.before.get(&again.block)?.as_slice() == [first];
    if !leaves || !block.body.is_empty() || !is_only || again.block == first {
        return None;
    }
    let place = block.params.iter().position(|param| param == count)?;
    let left = *blocks.get(again.block.0)?.params.first()?;
    let count = *count;
    let is_hidden = blocks.iter().enumerate().all(|(id, block)| {
        let is_turn = body.contains(&BlockId(id));
        let args = block.ways().flat_map(|way| {
            let to_first = way.target.block == first && is_turn;
            let args = way.target.args.iter().enumerate();
            // What is left goes to the count of the next turn, and only there.
            args.filter(move |(at, _)| !(to_first && *at == place))
                .map(|(_, arg)| *arg)
        });
        let insts = block.body.iter().flat_map(|inst| &inst.args).copied();
        let is_first = BlockId(id) == first;
        let exit = block.exit.reads().into_iter().filter(|_| !is_first);
        let mut reads = args.chain(insts).chain(exit);
        !reads.any(|value| value == count || value == left)
    });
    let hands_on = |target: &Target| target.args.get(place) == Some(&left);
    let mut turns = body.iter().filter_map(|id| blocks.get(id.0));
    let is_handed = turns.all(|block| {
        let mut ways = block.ways().filter(|way| way.target.block == first);
        ways.all(|way| hands_on(way.target))
    });
    (is_hidden && is_handed).then_some(Native::Repeat { count, left })
}

/// Makes loops that count ask for the count in one place.
pub(crate) fn join_counts(blocks: &mut Vec<Block>, names: &mut Names) {
    let graph = Graph::new(blocks);
    for (first, body) in &graph.loops {
        if let Some(askers) = askers_of(blocks, &graph, *first, body) {
            join_asks(blocks, &askers, names);
        }
    }
}

fn join_asks(blocks: &mut Vec<Block>, askers: &[BlockId], names: &mut Names) -> Option<()> {
    let asks = askers.iter().map(|id| ask_of(blocks, *id));
    let mut joined = Joined {
        asks: asks.collect::<Option<_>>()?,
        params: Vec::new(),
    };
    let count = names.next();
    let exit = Exit::Repeat {
        count,
        again: joined.join(names, |ask| &ask.again)?,
        after: joined.join(names, |ask| &ask.after)?,
    };
    let Joined { asks, params } = joined;
    let new = BlockId(blocks.len());
    for (place, (id, ask)) in askers.iter().zip(&asks).enumerate() {
        let brought = params.iter().filter_map(|(brought, _)| brought.get(place));
        let args: Vec<Value> = [ask.count].iter().chain(brought).copied().collect();
        blocks.get_mut(id.0)?.exit = Exit::Jump(new.with(&args));
    }
    let params = params.into_iter().map(|(_, param)| param);
    blocks.push(Block {
        params: [count].into_iter().chain(params).collect(),
        body: vec![],
        exit,
        handler: None,
    });
    Some(())
}

/// All blocks that lead to the first one of a loop, if each does it by a `repeat`
/// that ends in one place.
fn askers_of(
    blocks: &[Block],
    graph: &Graph,
    first: BlockId,
    body: &BTreeSet<BlockId>,
) -> Option<Vec<BlockId>> {
    let askers = graph.before.get(&first)?.clone();
    let left = *blocks.get(first.0)?.params.first()?;
    let end = ask_of(blocks, *askers.first()?)?.after.block;
    let is_asker = |id: &BlockId| {
        let ask = ask_of(blocks, *id);
        ask.is_some_and(|ask| {
            let is_right = !body.contains(id) || ask.count == left;
            is_right && ask.again.block == first && ask.after.block == end
        })
    };
    let is_whole = body.iter().all(|id| blocks.get(id.0).is_some_and(is_plain));
    // Nobody but the loop may look at what is left.
    let is_hidden = body.iter().all(|id| {
        let Some(block) = blocks.get(id.0) else {
            return false;
        };
        let exit = block.exit.reads().into_iter();
        let exit = exit.filter(|_| !askers.contains(id));
        let args = block.ways().flat_map(|way| way.target.args.clone());
        let insts = block.body.iter().flat_map(|inst| inst.args.clone());
        !exit.chain(args).chain(insts).any(|value| value == left)
    });
    let is_right = askers.iter().all(is_asker) && is_whole && is_hidden;
    (is_right && !body.contains(&end)).then_some(askers)
}

/// How the block asks for a count, if that is what it ends with. An error of it
/// must not be caught.
fn ask_of(blocks: &[Block], id: BlockId) -> Option<Ask> {
    let block = blocks.get(id.0).filter(|block| block.handler.is_none())?;
    if let Exit::Repeat {
        count,
        again,
        after,
    } = &block.exit
    {
        return Some(Ask {
            count: *count,
            again: again.clone(),
            after: after.clone(),
        });
    }
    None
}

/// Lets loops that end after a turn hand back what the last turn has made for the
/// code after them. Nobody reads it at the start, and before the first turn it
/// is null.
pub(crate) fn carry_results(blocks: &mut [Block], names: &mut Names) {
    let graph = Graph::new(blocks);
    let natives = Natives::find(blocks, &graph);
    let live = Live::new(blocks, &graph);
    for (first, body) in &graph.loops {
        let Some(Native::Until { end }) = natives.of(*first) else {
            continue;
        };
        let ways = blocks.get(end.0).into_iter().flat_map(Block::ways);
        let (turns, leaves): (Vec<&Target>, Vec<&Target>) = ways
            .map(|way| way.target)
            .partition(|target| target.block == *first);
        let carried: BTreeSet<Value> = turns.iter().flat_map(|way| way.args.clone()).collect();
        let mut needed: BTreeSet<Value> = BTreeSet::new();
        for way in leaves {
            needed.extend(live.before(way.block));
            needed.extend(&way.args);
        }
        let made = body.iter().filter_map(|id| blocks.get(id.0));
        let made: BTreeSet<Value> = made.flat_map(Block::makes).collect();
        needed.retain(|value| made.contains(value) && !carried.contains(value));
        for value in needed {
            carry(blocks, *first, end, value, names);
        }
    }
}

/// Hands one value more from the end of a loop to its first block.
fn carry(blocks: &mut [Block], first: BlockId, end: BlockId, value: Value, names: &mut Names) {
    let nothing = names.next();
    for (id, block) in blocks.iter_mut().enumerate() {
        let is_end = BlockId(id) == end;
        let mut is_start = false;
        for way in block.ways_mut().filter(|way| way.target.block == first) {
            way.target.args.push(if is_end { value } else { nothing });
            is_start = !is_end;
        }
        if is_start {
            block.body.push(Inst {
                op: tuple::PUSHNULL,
                args: vec![],
                results: vec![nothing],
                immediates: vec![],
            });
        }
    }
    if let Some(block) = blocks.get_mut(first.0) {
        block.params.push(names.next());
    }
}

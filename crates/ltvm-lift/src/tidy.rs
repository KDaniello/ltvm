//! Takes out of the blocks of a function what is there only because of the way
//! they were found.
//!
//! - A parameter that gets the same value on every way is that value.
//! - A parameter that nobody reads is not needed.
//! - A block that does nothing but jump on is passed by.
//! - A block that only one other jumps to is the rest of that one.
//!
//! Then the blocks and the values are numbered in the order of the text. No
//! instruction is taken out or moved. Each leg is told where it is now.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Exit, Made, Target, Value, Way};

use crate::leg::{Home, Leg};

/// Real contracts take no more than a few.
const STEPS_PER_PARAM: usize = 64;

/// Where the values of the parameters come from.
#[derive(Default)]
struct Sources {
    /// What a parameter gets on each way.
    args: BTreeMap<Value, Vec<Value>>,
    /// The parameters that get this value on some way.
    params: BTreeMap<Value, Vec<Value>>,
    /// The parameters of the function, and those that an exit makes.
    own: BTreeSet<Value>,
}

pub(crate) fn tidy(mut blocks: Vec<Block>, legs: &mut [Leg]) -> Vec<Block> {
    let mut same = find_same(sources(&mut blocks));
    remove_params(&mut blocks, |param| same.contains_key(&param));
    rename(&mut blocks, &mut same);
    drop_unread(&mut blocks);
    skip_empty(&mut blocks);
    let blocks = join(blocks, legs);
    number(blocks)
}

fn sources(blocks: &mut [Block]) -> Sources {
    let params = all_params(blocks);
    let mut sources = Sources::default();
    sources.own.extend(params.first().into_iter().flatten());
    for way in blocks.iter_mut().flat_map(Block::ways_mut) {
        let params = params.get(way.target.block.0);
        let (named, made) = split(params.expect("a way leads to a block"), &way);
        sources.own.extend(made);
        for (param, arg) in named.iter().zip(&way.target.args) {
            sources.args.entry(*param).or_default().push(*arg);
            sources.params.entry(*arg).or_default().push(*param);
        }
    }
    sources
}

/// Finds parameters that are one value on every way. If one is found, those
/// that get it are looked at again. Code can be made so that this takes very
/// long, so the steps are counted: a parameter that is left does no harm.
fn find_same(mut sources: Sources) -> BTreeMap<Value, Value> {
    let mut same = BTreeMap::new();
    let mut steps = STEPS_PER_PARAM * sources.args.len();
    // The first ones go first: what a later block gets mostly comes from an
    // earlier one, and is known by then.
    let mut left: Vec<Value> = sources.args.keys().rev().copied().collect();
    while let Some(param) = left.pop() {
        if sources.own.contains(&param) || same.contains_key(&param) {
            continue;
        }
        let args = sources.args.get(&param).into_iter().flatten();
        let args: Vec<Value> = args.map(|arg| last_name(&mut same, *arg)).collect();
        steps = steps.saturating_sub(args.len());
        if steps == 0 {
            break;
        }
        let mut others = args.into_iter().filter(|arg| *arg != param);
        let Some(first) = others.next() else { continue };
        if others.all(|arg| arg == first) {
            same.insert(param, first);
            // Whoever got the parameter now gets that value.
            let getters = sources.params.remove(&param).unwrap_or_default();
            steps = steps.saturating_sub(getters.len());
            left.extend(&getters);
            sources.params.entry(first).or_default().extend(getters);
        }
    }
    same
}

/// The value that stands for this one in the end. The way to it is made short,
/// or a long chain of blocks would be walked again for each of them.
fn last_name(names: &mut BTreeMap<Value, Value>, value: Value) -> Value {
    let mut last = value;
    while let Some(next) = names.get(&last) {
        last = *next;
    }
    let mut passed = value;
    while let Some(next) = names.get_mut(&passed) {
        passed = core::mem::replace(next, last);
    }
    last
}

fn all_params(blocks: &[Block]) -> Vec<Vec<Value>> {
    blocks.iter().map(|block| block.params.clone()).collect()
}

/// Removes parameters that are only handed on to parameters nobody reads.
fn drop_unread(blocks: &mut [Block]) {
    let sources = sources(blocks);
    let mut read: Vec<Value> = sources.own.iter().copied().collect();
    for block in blocks.iter_mut() {
        read.extend(block.body.iter().flat_map(|inst| &inst.args));
        read.extend(block.exit.reads());
    }
    let mut needed = BTreeSet::new();
    while let Some(value) = read.pop() {
        if needed.insert(value) {
            read.extend(sources.args.get(&value).into_iter().flatten());
        }
    }
    remove_params(blocks, |param| !needed.contains(&param));
}

fn remove_params(blocks: &mut [Block], is_needless: impl Fn(Value) -> bool) {
    let params = all_params(blocks);
    for block in blocks.iter_mut() {
        for way in block.ways_mut() {
            let params = params
                .get(way.target.block.0)
                .expect("a way leads to a block");
            let (named, _) = split(params, &way);
            let mut named = named.iter();
            way.target
                .args
                .retain(|_| named.next().is_some_and(|param| !is_needless(*param)));
        }
        block.params.retain(|param| !is_needless(*param));
    }
}

/// Puts one value in place of another everywhere.
fn rename(blocks: &mut [Block], names: &mut BTreeMap<Value, Value>) {
    for block in blocks {
        change_values(block, |value| *value = last_name(names, *value));
    }
}

/// Leads past blocks that do nothing but jump on.
fn skip_empty(blocks: &mut [Block]) {
    let mut jumps: BTreeMap<BlockId, Target> = BTreeMap::new();
    for (place, block) in blocks.iter().enumerate() {
        if let Exit::Jump(target) = &block.exit {
            let is_empty = block.params.is_empty() && block.body.is_empty();
            if is_empty && target.block != BlockId(place) {
                jumps.insert(BlockId(place), target.clone());
            }
        }
    }
    for way in blocks.iter_mut().flat_map(Block::ways_mut) {
        if let Some(target) = last_target(&mut jumps, way.target.block) {
            *way.target = target;
        }
    }
}

/// Where the empty blocks lead in the end. The way there is made short, and a
/// circle of them is cut open, so none is walked twice.
fn last_target(jumps: &mut BTreeMap<BlockId, Target>, start: BlockId) -> Option<Target> {
    let mut passed = vec![start];
    let mut last = jumps.get(&start)?.clone();
    let mut seen = BTreeSet::from([start]);
    while let Some(next) = jumps.get(&last.block) {
        if !seen.insert(last.block) {
            jumps.remove(&last.block);
            break;
        }
        passed.push(last.block);
        last = next.clone();
    }
    for block in passed {
        if let Some(target) = jumps.get_mut(&block) {
            target.clone_from(&last);
        }
    }
    Some(last)
}

/// How many ways lead to each block, counting only those that begin where the
/// function does.
fn count_ways(blocks: &mut [Block]) -> Vec<usize> {
    let mut reached = vec![0_usize; blocks.len()];
    let mut left = vec![BlockId(0)];
    while let Some(id) = left.pop() {
        let count = reached.get_mut(id.0).expect("a way leads to a block");
        *count += 1;
        if *count == 1 {
            let block = blocks.get_mut(id.0).expect("a way leads to a block");
            left.extend(block.ways_mut().map(|way| way.target.block));
        }
    }
    reached
}

/// Joins every block with the one that is only reached from its end, and drops
/// those that are not reached.
fn join(mut blocks: Vec<Block>, legs: &mut [Leg]) -> Vec<Block> {
    let reached = count_ways(&mut blocks);
    let kept = blocks.into_iter().zip(&reached);
    let mut blocks: Vec<Option<Block>> = kept
        .map(|(block, ways)| (*ways > 0).then_some(block))
        .collect();
    let mut names = BTreeMap::new();
    for place in 0..blocks.len() {
        let Some(mut block) = blocks.get_mut(place).and_then(Option::take) else {
            continue;
        };
        let mut last = place;
        settle(legs, last, Home::first(BlockId(place)));
        while let Exit::Jump(target) = &block.exit {
            let next = target.block.0;
            let joins = |after: &Block| after.handler == block.handler;
            let after = blocks.get_mut(next).expect("a way leads to a block");
            if reached.get(next) != Some(&1) || !after.as_ref().is_some_and(joins) {
                break;
            }
            let Some(after) = after.take() else { break };
            names.extend(
                after
                    .params
                    .iter()
                    .copied()
                    .zip(target.args.iter().copied()),
            );
            settle(legs, next, Home::after(BlockId(place), block.body.len()));
            last = next;
            block.body.extend(after.body);
            block.exit = after.exit;
        }
        keep_exit(legs, last);
        if let Some(own) = blocks.get_mut(place) {
            *own = Some(block);
        }
    }
    let mut blocks = close_gaps(blocks, legs);
    rename(&mut blocks, &mut names);
    blocks
}

fn settle(legs: &mut [Leg], leg: usize, home: Home) {
    if let Some(leg) = legs.get_mut(leg) {
        leg.home = Some(home);
    }
}

fn keep_exit(legs: &mut [Leg], leg: usize) {
    if let Some(leg) = legs.get_mut(leg) {
        leg.has_exit = true;
    }
}

/// Moves the blocks that are left up to the places of those that are gone.
fn close_gaps(blocks: Vec<Option<Block>>, legs: &mut [Leg]) -> Vec<Block> {
    let mut places = BTreeMap::new();
    for (place, _) in blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.is_some())
    {
        places.insert(BlockId(place), BlockId(places.len()));
    }
    let mut blocks: Vec<Block> = blocks.into_iter().flatten().collect();
    let ways = blocks.iter_mut().flat_map(Block::ways_mut);
    let homes = legs.iter_mut().filter_map(|leg| leg.home.as_mut());
    let named = ways.map(|way| &mut way.target.block);
    for block in named.chain(homes.map(|home| &mut home.block)) {
        *block = *places.get(block).expect("a block that is reached is kept");
    }
    blocks
}

/// Numbers the values in the order in which they appear.
fn number(mut blocks: Vec<Block>) -> Vec<Block> {
    let mut names: BTreeMap<Value, Value> = BTreeMap::new();
    for block in &blocks {
        let results = block.body.iter().flat_map(|inst| &inst.results);
        for value in block.params.iter().chain(results) {
            let next = u32::try_from(names.len()).expect("names were 32 bits before");
            names.insert(*value, Value(next));
        }
    }
    for block in &mut blocks {
        change_values(block, |value| {
            *value = *names.get(value).expect("a value is made before it is used");
        });
    }
    blocks
}

/// The parameters named by a way, and those its exit makes.
fn split<'a>(params: &'a [Value], way: &Way<&mut Target>) -> (&'a [Value], &'a [Value]) {
    let count = way.target.args.len();
    match way.made {
        Made::Nothing | Made::Last => params.split_at(count),
        Made::First => {
            let (made, named) = params.split_at(params.len() - count);
            (named, made)
        }
    }
}

/// Changes every value that a block makes, reads or hands on.
fn change_values(block: &mut Block, mut change: impl FnMut(&mut Value)) {
    block.params.iter_mut().for_each(&mut change);
    for inst in &mut block.body {
        inst.args.iter_mut().for_each(&mut change);
        inst.results.iter_mut().for_each(&mut change);
    }
    block.exit.reads_mut().into_iter().for_each(&mut change);
    for way in block.ways_mut() {
        way.target.args.iter_mut().for_each(&mut change);
    }
}

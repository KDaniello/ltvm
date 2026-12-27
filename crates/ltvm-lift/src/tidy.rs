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
use core::mem::{replace, take};

use ltvm::{Block, BlockId, Exit, Made, Target, Value, Way};

use crate::leg::{Home, Leg};

/// Real contracts take no more than a few.
const STEPS_PER_PARAM: usize = 64;

/// Where the values of the parameters come from.
struct Sources {
    /// What a parameter gets on each way.
    args: Lists,
    /// The parameters of the function, and those that an exit makes.
    own: Vec<bool>,
}

/// A list for each value. They lie one after another in the order of the values.
struct Lists {
    /// Where each of them starts, and at last where the last one ends.
    starts: Vec<u32>,
    items: Vec<Value>,
}

/// The parameters that get a value on some way. If it stands for others too, theirs
/// come after its own.
struct Getters {
    own: Lists,
    /// The value whose list goes on after that of this one. The last one has itself.
    next: Vec<Value>,
    last: Vec<Value>,
}

/// What each value is called now. The values of a function are numbered almost without
/// gaps.
struct Names(Vec<Value>);

impl Lists {
    /// Of values with an item for the list of each. They are gone over twice: to count
    /// the items and to put them in.
    fn new<I>(count: usize, pairs: impl Fn() -> I) -> Self
    where
        I: Iterator<Item = (Value, Value)>,
    {
        // At first each start stands two places too late, and moves while the list
        // before it is filled.
        let mut starts = vec![0; count + 2];
        for (value, _) in pairs() {
            *start_mut(&mut starts, place_of(value) + 2) += 1;
        }
        let mut sum = 0;
        for start in &mut starts {
            sum += *start;
            *start = sum;
        }
        let mut items = vec![Value(0); wide(sum)];
        for (value, item) in pairs() {
            let next = start_mut(&mut starts, place_of(value) + 1);
            let own = items.get_mut(wide(*next));
            *own.expect("the items were counted") = item;
            *next += 1;
        }
        starts.pop();
        Self { starts, items }
    }

    fn of(&self, value: Value) -> &[Value] {
        let place = place_of(value);
        let ends = self.starts.get(place).zip(self.starts.get(place + 1));
        let own = ends.and_then(|(start, end)| self.items.get(wide(*start)..wide(*end)));
        own.unwrap_or_default()
    }
}

impl Getters {
    fn new(blocks: &[Block], count: usize) -> Self {
        let values: Vec<Value> = (0..).map(Value).take(count).collect();
        Self {
            own: Lists::new(count, || handed(blocks).map(|(param, arg)| (arg, param))),
            next: values.clone(),
            last: values,
        }
    }

    /// Adds all of them to a list, and tells how many they were.
    fn add_to(&self, left: &mut Vec<Value>, value: Value) -> usize {
        let before = left.len();
        let mut from = value;
        loop {
            left.extend(self.own.of(from));
            let next = named(&self.next, from);
            if next == from {
                return left.len() - before;
            }
            from = next;
        }
    }

    /// From now on one value stands for another.
    fn join(&mut self, value: Value, other: Value) {
        let last = named(&self.last, value);
        if let Some(next) = self.next.get_mut(place_of(last)) {
            *next = other;
        }
        let end = named(&self.last, other);
        if let Some(last) = self.last.get_mut(place_of(value)) {
            *last = end;
        }
    }
}

impl Names {
    fn new(count: usize) -> Self {
        Self((0..).map(Value).take(count).collect())
    }

    fn of(&self, value: Value) -> Value {
        named(&self.0, value)
    }

    fn set(&mut self, value: Value, name: Value) {
        if let Some(own) = self.0.get_mut(place_of(value)) {
            *own = name;
        }
    }

    /// The value that stands for this one in the end. The way to it is made short, or a
    /// long chain of blocks would be walked again for each of them.
    fn last(&mut self, value: Value) -> Value {
        let mut last = value;
        while self.of(last) != last {
            last = self.of(last);
        }
        let mut passed = value;
        while passed != last {
            let next = self.of(passed);
            self.set(passed, last);
            passed = next;
        }
        last
    }
}

pub(crate) fn tidy(mut blocks: Vec<Block>, legs: &mut [Leg]) -> Vec<Block> {
    let made = blocks.iter().flat_map(Block::makes);
    let count = made.map(|value| place_of(value) + 1).max().unwrap_or(0);
    let mut same = find_same(&sources(&blocks, count), Getters::new(&blocks, count));
    remove_params(&mut blocks, |param| same.of(param) != param);
    rename(&mut blocks, &mut same);
    drop_unread(&mut blocks, count);
    skip_empty(&mut blocks);
    let blocks = join(blocks, legs, count);
    number(blocks, count)
}

fn place_of(value: Value) -> usize {
    wide(value.0)
}

fn wide(number: u32) -> usize {
    usize::try_from(number).expect("so many have fitted into memory")
}

fn named(names: &[Value], value: Value) -> Value {
    names.get(place_of(value)).copied().unwrap_or(value)
}

fn start_mut(starts: &mut [u32], place: usize) -> &mut u32 {
    let start = starts.get_mut(place);
    start.expect("there is a list for each value")
}

fn sources(blocks: &[Block], count: usize) -> Sources {
    let mut own = vec![false; count];
    let mut mark = |value: &Value| {
        if let Some(own) = own.get_mut(place_of(*value)) {
            *own = true;
        }
    };
    let first = blocks.first().map(|block| &block.params);
    first.into_iter().flatten().for_each(&mut mark);
    for way in blocks.iter().flat_map(Block::ways) {
        let (_, made) = split(params_of(blocks, &way), way.target.args.len(), way.made);
        made.iter().for_each(&mut mark);
    }
    let args = Lists::new(count, || handed(blocks));
    Sources { args, own }
}

/// Every parameter with what it gets on each way.
fn handed(blocks: &[Block]) -> impl Iterator<Item = (Value, Value)> {
    let ways = blocks.iter().flat_map(Block::ways);
    ways.flat_map(|way| {
        let args = &way.target.args;
        let (named, _) = split(params_of(blocks, &way), args.len(), way.made);
        named.iter().copied().zip(args.iter().copied())
    })
}

fn params_of<'a>(blocks: &'a [Block], way: &Way<&Target>) -> &'a [Value] {
    let block = blocks.get(way.target.block.0);
    &block.expect("a way leads to a block").params
}

/// Finds parameters that are one value on every way. If one is found, those
/// that get it are looked at again. Code can be made so that this takes very
/// long, so the steps are counted: a parameter that is left does no harm.
fn find_same(sources: &Sources, mut getters: Getters) -> Names {
    let mut same = Names::new(sources.own.len());
    // The first ones go first: what a later block gets mostly comes from an
    // earlier one, and is known by then.
    let params = (0..).map(Value).take(sources.own.len());
    let params = params.filter(|value| !sources.args.of(*value).is_empty());
    let mut left: Vec<Value> = params.collect();
    left.reverse();
    let mut steps = STEPS_PER_PARAM * left.len();
    while let Some(param) = left.pop() {
        let is_own = sources.own.get(place_of(param)) == Some(&true);
        if is_own || same.of(param) != param {
            continue;
        }
        let args = sources.args.of(param);
        steps = steps.saturating_sub(args.len());
        if steps == 0 {
            break;
        }
        let args = args.iter().map(|arg| same.last(*arg));
        let mut others = args.filter(|arg| *arg != param);
        let Some(first) = others.next() else { continue };
        if others.any(|arg| arg != first) {
            continue;
        }
        drop(others);
        same.set(param, first);
        // Whoever got the parameter now gets that value.
        steps = steps.saturating_sub(getters.add_to(&mut left, param));
        getters.join(first, param);
    }
    same
}

/// Removes parameters that are only handed on to parameters nobody reads.
fn drop_unread(blocks: &mut [Block], count: usize) {
    let sources = sources(blocks, count);
    let own = (0..).map(Value).zip(&sources.own);
    let own = own.filter(|(_, is_own)| **is_own);
    let mut read: Vec<Value> = own.map(|(value, _)| value).collect();
    for block in blocks.iter() {
        read.extend(block.body.iter().flat_map(|inst| &inst.args));
        read.extend(block.exit.reads());
    }
    let mut needed = vec![false; count];
    while let Some(value) = read.pop() {
        if let Some(needed) = needed.get_mut(place_of(value))
            && !replace(needed, true)
        {
            read.extend(sources.args.of(value));
        }
    }
    remove_params(blocks, |param| needed.get(place_of(param)) != Some(&true));
}

fn remove_params(blocks: &mut [Block], is_needless: impl Fn(Value) -> bool) {
    let params = blocks.iter_mut().map(|block| take(&mut block.params));
    let params: Vec<Vec<Value>> = params.collect();
    for way in blocks.iter_mut().flat_map(Block::ways_mut) {
        let params = params.get(way.target.block.0);
        let params = params.expect("a way leads to a block");
        let (named, _) = split(params, way.target.args.len(), way.made);
        let mut named = named.iter();
        way.target
            .args
            .retain(|_| named.next().is_some_and(|param| !is_needless(*param)));
    }
    for (block, mut params) in blocks.iter_mut().zip(params) {
        params.retain(|param| !is_needless(*param));
        block.params = params;
    }
}

/// Puts one value in place of another everywhere.
fn rename(blocks: &mut [Block], names: &mut Names) {
    for block in blocks {
        change_values(block, |value| *value = names.last(*value));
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
fn count_ways(blocks: &[Block]) -> Vec<usize> {
    let mut reached = vec![0_usize; blocks.len()];
    let mut left = vec![BlockId(0)];
    while let Some(id) = left.pop() {
        let count = reached.get_mut(id.0).expect("a way leads to a block");
        *count += 1;
        if *count == 1 {
            let block = blocks.get(id.0).expect("a way leads to a block");
            left.extend(block.ways().map(|way| way.target.block));
        }
    }
    reached
}

/// Joins every block with the one that is only reached from its end, and drops
/// those that are not reached.
fn join(blocks: Vec<Block>, legs: &mut [Leg], count: usize) -> Vec<Block> {
    let reached = count_ways(&blocks);
    let kept = blocks.into_iter().zip(&reached);
    let mut blocks: Vec<Option<Block>> = kept
        .map(|(block, ways)| (*ways > 0).then_some(block))
        .collect();
    let mut names = Names::new(count);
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
            for (param, arg) in after.params.iter().zip(&target.args) {
                names.set(*param, *arg);
            }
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
fn number(mut blocks: Vec<Block>, count: usize) -> Vec<Block> {
    let mut names = vec![None; count];
    let made = blocks.iter().flat_map(Block::makes);
    for (value, next) in made.zip((0..).map(Value)) {
        let name = names.get_mut(place_of(value));
        *name.expect("the values were counted") = Some(next);
    }
    for block in &mut blocks {
        change_values(block, |value| {
            let name = names.get(place_of(*value)).copied().flatten();
            *value = name.expect("a value is made before it is used");
        });
    }
    blocks
}

/// The parameters that a way names with so many arguments, and those its exit makes.
fn split(params: &[Value], count: usize, made: Made) -> (&[Value], &[Value]) {
    match made {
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

//! Work whose result nobody reads.
//!
//! Compilers leave little of it, but languages and other passes do: a value that
//! was read by what is gone now, a block that no way leads to any more.
//!
//! An instruction goes only if it changes nothing and can never fail: a failure
//! is seen from outside.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use core::mem;

use ltvm::{Block, BlockId, Draft, Flow, Function, FunctionId, Inst, Made, Module, Op, Value};
use ltvm_asm::{Parts, cell, dictionary};

/// Instructions with two results, the place of the one that nobody reads, and what
/// gives only the other. Both fail for the same values.
const HALVES: [(Op, usize, Op); 5] = [
    (cell::LDU, 1, cell::PLDU),
    (cell::LDI, 1, cell::PLDI),
    (cell::LDSLICE, 1, cell::PLDSLICE),
    (dictionary::LDDICT, 1, dictionary::PLDDICT),
    (dictionary::LDDICT, 0, dictionary::SKIPDICT),
];

/// Which of the values that a function makes are marked.
struct Marks {
    /// All of them in order. A name is mostly the place of the value too.
    values: Vec<Value>,
    is_marked: Vec<bool>,
}

impl Marks {
    fn new(blocks: &[Block]) -> Self {
        let mut values: Vec<Value> = blocks.iter().flat_map(Block::makes).collect();
        if !values.is_sorted() {
            values.sort_unstable();
        }
        Self {
            is_marked: vec![false; values.len()],
            values,
        }
    }

    fn place_of(&self, value: Value) -> Option<usize> {
        let named = usize::try_from(value.0).ok();
        let named = named.filter(|place| self.values.get(*place) == Some(&value));
        named.or_else(|| self.values.binary_search(&value).ok())
    }

    fn has(&self, value: Value) -> bool {
        let place = self.place_of(value);
        place.and_then(|place| self.is_marked.get(place)) == Some(&true)
    }

    /// Whether the value was not marked before.
    fn mark(&mut self, value: Value) -> bool {
        let place = self.place_of(value);
        let own = place.and_then(|place| self.is_marked.get_mut(place));
        own.is_some_and(|own| !mem::replace(own, true))
    }
}

/// Drops blocks that are not reached, values that are not read, and functions
/// that nobody can run.
#[must_use]
pub fn drop_unused(module: Module) -> Draft {
    let mut draft = module.into_draft();
    for function in &mut draft.functions {
        drop_blocks(&mut function.blocks);
        drop_values(&mut function.blocks);
    }
    drop_functions(&mut draft);
    draft
}

fn drop_blocks(blocks: &mut Vec<Block>) {
    let flow = Flow::new(blocks);
    let kept = (0..blocks.len()).map(BlockId);
    let kept: Vec<BlockId> = kept.filter(|id| flow.is_reached(*id)).collect();
    if kept.len() == blocks.len() {
        return;
    }
    let places: BTreeMap<BlockId, usize> = kept.iter().copied().zip(0..).collect();
    let mut place = 0;
    blocks.retain(|_| {
        place += 1;
        places.contains_key(&BlockId(place - 1))
    });
    for way in blocks.iter_mut().flat_map(Block::ways_mut) {
        if let Some(place) = places.get(&way.target.block) {
            way.target.block = BlockId(*place);
        }
    }
}

fn drop_values(blocks: &mut [Block]) {
    let needed = find_needed(blocks);
    let params: Vec<Vec<Value>> = blocks.iter().map(|block| block.params.clone()).collect();
    for block in blocks.iter_mut() {
        let is_needed = |inst: &Inst| inst.results.iter().any(|value| needed.has(*value));
        block.body.retain(|inst| is_kept(inst) || is_needed(inst));
        for inst in &mut block.body {
            give_less(inst, &needed);
        }
        block.params.retain(|param| needed.has(*param));
        for way in block.ways_mut() {
            let first = usize::from(way.made == Made::First);
            let params = params.get(way.target.block.0).into_iter().flatten();
            let mut params = params.skip(first);
            let args = &mut way.target.args;
            args.retain(|_| params.next().is_none_or(|param| needed.has(*param)));
        }
    }
}

fn give_less(inst: &mut Inst, needed: &Marks) {
    let is_unread = |place: usize| {
        let value = inst.results.get(place);
        value.is_some_and(|value| !needed.has(*value))
    };
    let mut halves = HALVES.iter().filter(|(op, _, _)| *op == inst.op);
    if let Some((_, place, op)) = halves.find(|(_, place, _)| is_unread(*place)) {
        inst.op = *op;
        inst.results.remove(*place);
    }
}

/// All values that something depends on. One that is only handed on to a
/// parameter is needed if the parameter is.
fn find_needed(blocks: &[Block]) -> Marks {
    let mut needed = Marks::new(blocks);
    mark_fixed(blocks, &mut needed);
    let mut is_changed = true;
    while is_changed {
        is_changed = false;
        let mut need = |needed: &mut Marks, value: Value| is_changed |= needed.mark(value);
        for block in blocks.iter().rev() {
            for value in block.exit.reads() {
                need(&mut needed, value);
            }
            for way in block.ways() {
                let first = usize::from(way.made == Made::First);
                let target = blocks.get(way.target.block.0).into_iter();
                let params = target.flat_map(|block| &block.params).skip(first);
                for (arg, param) in way.target.args.iter().zip(params) {
                    if needed.has(*param) {
                        need(&mut needed, *arg);
                    }
                }
            }
            for inst in block.body.iter().rev() {
                if is_kept(inst) || inst.results.iter().any(|value| needed.has(*value)) {
                    inst.args.iter().for_each(|arg| need(&mut needed, *arg));
                }
            }
        }
    }
    needed
}

/// Parameters that stay even if nobody reads them: those of the first block take
/// what the caller brings, and an exit gives what it makes.
fn mark_fixed(blocks: &[Block], needed: &mut Marks) {
    let first = blocks.first().into_iter().flat_map(|block| &block.params);
    for param in first {
        needed.mark(*param);
    }
    for way in blocks.iter().flat_map(Block::ways) {
        let target = blocks.get(way.target.block.0);
        let params = target.map_or(&[][..], |block| &block.params);
        let named = way.target.args.len().min(params.len());
        let made = match way.made {
            Made::Nothing => &[],
            Made::First => params.split_at(params.len() - named).0,
            Made::Last => params.split_at(named).1,
        };
        for param in made {
            needed.mark(*param);
        }
    }
}

/// Whether the instruction does something besides giving values.
fn is_kept(inst: &Inst) -> bool {
    let touch = inst.op.touch();
    touch.can_fail || touch.writes != Parts::NOTHING
}

/// Drops functions that have no number and that nothing names. The others move to
/// their places.
fn drop_functions(draft: &mut Draft) {
    let mut named = BTreeSet::new();
    let mut left: Vec<FunctionId> = vec![FunctionId(0)];
    let numbered = draft.functions.iter().enumerate();
    let numbered = numbered.filter(|(_, function)| function.method.is_some());
    left.extend(numbered.map(|(place, _)| FunctionId(place)));
    while let Some(id) = left.pop() {
        if named.insert(id)
            && let Some(function) = draft.functions.get_mut(id.0)
        {
            left.extend(function.names_mut().into_iter().map(|id| *id));
        }
    }
    let places: BTreeMap<FunctionId, FunctionId> =
        named.iter().copied().zip((0..).map(FunctionId)).collect();
    let mut place = 0;
    draft.functions.retain(|_| {
        place += 1;
        places.contains_key(&FunctionId(place - 1))
    });
    for name in draft.functions.iter_mut().flat_map(Function::names_mut) {
        if let Some(id) = places.get(name) {
            *name = *id;
        }
    }
}

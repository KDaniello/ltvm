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

use ltvm::{Block, BlockId, Draft, Flow, FunctionId, Inst, Made, Module, Op, Value};
use ltvm_asm::{Parts, cell, dictionary};

use crate::names::names_in;

/// Instructions with two results, the place of the one that nobody reads, and what
/// gives only the other. Both fail for the same values.
const HALVES: [(Op, usize, Op); 5] = [
    (cell::LDU, 1, cell::PLDU),
    (cell::LDI, 1, cell::PLDI),
    (cell::LDSLICE, 1, cell::PLDSLICE),
    (dictionary::LDDICT, 1, dictionary::PLDDICT),
    (dictionary::LDDICT, 0, dictionary::SKIPDICT),
];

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
        let is_needed = |inst: &Inst| inst.results.iter().any(|value| needed.contains(value));
        block.body.retain(|inst| is_kept(inst) || is_needed(inst));
        for inst in &mut block.body {
            give_less(inst, &needed);
        }
        block.params.retain(|param| needed.contains(param));
        for way in block.ways_mut() {
            let first = usize::from(way.made == Made::First);
            let params = params.get(way.target.block.0).into_iter().flatten();
            let mut params = params.skip(first);
            let args = &mut way.target.args;
            args.retain(|_| params.next().is_none_or(|param| needed.contains(param)));
        }
    }
}

fn give_less(inst: &mut Inst, needed: &BTreeSet<Value>) {
    let is_unread = |place: usize| {
        let value = inst.results.get(place);
        value.is_some_and(|value| !needed.contains(value))
    };
    let mut halves = HALVES.iter().filter(|(op, _, _)| *op == inst.op);
    if let Some((_, place, op)) = halves.find(|(_, place, _)| is_unread(*place)) {
        inst.op = *op;
        inst.results.remove(*place);
    }
}

/// All values that something depends on. One that is only handed on to a
/// parameter is needed if the parameter is.
fn find_needed(blocks: &[Block]) -> BTreeSet<Value> {
    let mut needed = find_fixed(blocks);
    let mut is_changed = true;
    while is_changed {
        let before = needed.len();
        for block in blocks.iter().rev() {
            needed.extend(block.exit.reads());
            for way in block.ways() {
                let first = usize::from(way.made == Made::First);
                let target = blocks.get(way.target.block.0).into_iter();
                let params = target.flat_map(|block| &block.params).skip(first);
                let handed = way.target.args.iter().zip(params);
                let handed = handed.filter(|(_, param)| needed.contains(param));
                let handed: Vec<Value> = handed.map(|(arg, _)| *arg).collect();
                needed.extend(handed);
            }
            for inst in block.body.iter().rev() {
                if is_kept(inst) || inst.results.iter().any(|value| needed.contains(value)) {
                    needed.extend(&inst.args);
                }
            }
        }
        is_changed = needed.len() != before;
    }
    needed
}

/// Parameters that stay even if nobody reads them: those of the first block take
/// what the caller brings, and an exit gives what it makes.
fn find_fixed(blocks: &[Block]) -> BTreeSet<Value> {
    let first = blocks.first().into_iter().flat_map(|block| &block.params);
    let mut fixed: BTreeSet<Value> = first.copied().collect();
    for way in blocks.iter().flat_map(Block::ways) {
        let target = blocks.get(way.target.block.0);
        let params = target.map_or(&[][..], |block| &block.params);
        let named = way.target.args.len().min(params.len());
        fixed.extend(match way.made {
            Made::Nothing => &[],
            Made::First => params.split_at(params.len() - named).0,
            Made::Last => params.split_at(named).1,
        });
    }
    fixed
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
            left.extend(names_in(function).into_iter().map(|id| *id));
        }
    }
    let places: BTreeMap<FunctionId, FunctionId> =
        named.iter().copied().zip((0..).map(FunctionId)).collect();
    let mut place = 0;
    draft.functions.retain(|_| {
        place += 1;
        places.contains_key(&FunctionId(place - 1))
    });
    for name in draft.functions.iter_mut().flat_map(names_in) {
        if let Some(id) = places.get(name) {
            *name = *id;
        }
    }
}

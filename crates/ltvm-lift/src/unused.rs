//! Removes functions that nothing leads to.
//!
//! A function may be found on a way that turns out to be wrong: more values are
//! needed than was thought, or a guess about a call was not true. The way is
//! gone then, but its function is still in the list.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use ltvm::{Block, Exit, Function, FunctionId, Immediate};

use crate::lift::ENTRY;

/// Keeps the entry, the methods and all that they lead to, and gives them new
/// numbers without gaps. Tells the old numbers of those that are kept.
pub(crate) fn drop_unused(functions: Vec<Function>) -> (Vec<Function>, Vec<FunctionId>) {
    let is_method = |(_, function): &(usize, &Function)| function.method.is_some();
    let methods = functions.iter().enumerate().filter(is_method);
    let mut left: Vec<FunctionId> = methods.map(|(place, _)| FunctionId(place)).collect();
    left.push(ENTRY);
    let mut used = BTreeSet::new();
    while let Some(id) = left.pop() {
        if used.insert(id)
            && let Some(function) = functions.get(id.0)
        {
            left.extend(function.blocks.iter().flat_map(leads_to));
        }
    }
    let numbers: BTreeMap<FunctionId, FunctionId> = used
        .iter()
        .copied()
        .enumerate()
        .map(|(new, old)| (old, FunctionId(new)))
        .collect();
    let mut kept = Vec::new();
    for (place, mut function) in functions.into_iter().enumerate() {
        if !numbers.contains_key(&FunctionId(place)) {
            continue;
        }
        for id in function.blocks.iter_mut().flat_map(names) {
            *id = *numbers.get(id).unwrap_or(id);
        }
        kept.push(function);
    }
    (kept, used.into_iter().collect())
}

fn leads_to(block: &Block) -> Vec<FunctionId> {
    let mut block = block.clone();
    names(&mut block).into_iter().map(|id| *id).collect()
}

/// Every place in a block that names a function.
fn names(block: &mut Block) -> Vec<&mut FunctionId> {
    let mut found = Vec::new();
    for immediate in block.body.iter_mut().flat_map(|inst| &mut inst.immediates) {
        if let Immediate::Function(id) = immediate {
            found.push(id);
        }
    }
    if let Exit::Run { then, .. } = &mut block.exit {
        found.extend(then);
    }
    found
}

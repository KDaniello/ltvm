//! Calls that name the code itself and not its number.
//!
//! `calldict` pushes a number and runs the entry, which looks the function up in
//! the table of methods. The first time that costs 500 and more. With `callref`
//! the code lies in a cell that the call refers to, and is there for 126.
//!
//! The function keeps its number: anyone can still ask it from outside. A
//! function that can come back to its caller is called as before: a cell cannot
//! lead to itself.

use alloc::{collections::BTreeSet, vec, vec::Vec};

use ltvm::{Draft, FunctionId, Immediate, Inst, Module};
use ltvm_asm::{Control, Effect, control};

use crate::names::names_in;

/// Calls functions by their code wherever that is possible.
#[must_use]
pub fn call_by_reference(module: Module) -> Draft {
    let mut draft = module.into_draft();
    let named = draft.functions.iter_mut().map(names_in);
    let named: Vec<Vec<FunctionId>> = named
        .map(|names| names.into_iter().map(|id| *id).collect())
        .collect();
    for (place, function) in draft.functions.iter_mut().enumerate() {
        for inst in function.blocks.iter_mut().flat_map(|block| &mut block.body) {
            if let Some(called) = called_by(inst)
                && !leads_to(&named, called, FunctionId(place))
            {
                inst.op = control::CALLREF;
            }
        }
    }
    draft
}

/// The function that the instruction calls by its number.
fn called_by(inst: &Inst) -> Option<FunctionId> {
    match (inst.op.effect(), inst.immediates.as_slice()) {
        (Effect::Control(Control::CallMethod), [Immediate::Function(id)]) => Some(*id),
        (_, _) => None,
    }
}

/// Whether the code of one function can hold that of another, or is the same.
fn leads_to(named: &[Vec<FunctionId>], from: FunctionId, to: FunctionId) -> bool {
    let mut seen = BTreeSet::new();
    let mut left = vec![from];
    while let Some(id) = left.pop() {
        if id == to {
            return true;
        }
        if seen.insert(id) {
            left.extend(named.get(id.0).into_iter().flatten());
        }
    }
    false
}

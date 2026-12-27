//! Where a function names another one.
//!
//! It can call it, take its code as a value, or go on with it after code that is
//! not known. In each case the code of the one lies in that of the other, or is
//! found by its number.

use alloc::vec::Vec;

use ltvm::{Exit, Function, FunctionId, Immediate, Inst};

/// Every place where the function names one, itself too.
pub(crate) fn names_in(function: &mut Function) -> Vec<&mut FunctionId> {
    let mut names = Vec::new();
    for block in &mut function.blocks {
        let (last, then) = match &mut block.exit {
            Exit::Either { inst, .. } => (Some(inst), None),
            Exit::Run { then, .. } => (None, then.as_mut()),
            Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Jump(_)
            | Exit::Branch { .. }
            | Exit::Repeat { .. }
            | Exit::Method { .. }
            | Exit::Unreachable
            | Exit::Unknown { .. } => (None, None),
        };
        let insts = block.body.iter_mut().chain(last);
        names.extend(insts.flat_map(named_by).chain(then));
    }
    names
}

fn named_by(inst: &mut Inst) -> impl Iterator<Item = &mut FunctionId> {
    let immediates = inst.immediates.iter_mut();
    immediates.filter_map(|immediate| match immediate {
        Immediate::Function(id) => Some(id),
        Immediate::Number(_)
        | Immediate::Register(_)
        | Immediate::Slice(_)
        | Immediate::Cell(_) => None,
    })
}

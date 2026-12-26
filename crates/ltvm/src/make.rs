//! What an instruction makes of the terms it is given.
//!
//! The same instruction with the same values always gives the same, unless it
//! looks at something that changes as the contract runs. Then no formula is told,
//! for it would stand for two values that are not equal.

use alloc::{vec, vec::Vec};

use ltvm_asm::{
    Change, Control, Effect, Int, Op, Parts, Register, arithmetic, cell, context, tuple,
};

use crate::{
    inst::{Immediate, Inst},
    memory::{Globals, Memory},
    term::{Input, Inputs, Pool, Term, TermId},
};

/// All that the instruction can give, by the places that [`Term::Result`] tells.
/// It is no call, and what it writes is not seen here.
pub(crate) fn results(
    pool: &mut Pool,
    memory: &Memory,
    inst: &Inst,
    args: &[TermId],
) -> Vec<TermId> {
    let count = match inst.op.effect() {
        Effect::Either { yes, no, .. } => yes.len() + 1 + no.len(),
        Effect::Fixed { .. }
        | Effect::Counted { .. }
        | Effect::Gathered { .. }
        | Effect::Nulls { .. }
        | Effect::Control(_)
        | Effect::Moves(_)
        | Effect::Undescribed => inst.results.len(),
    };
    if let [Immediate::Cell(root), Immediate::Number(length)] = inst.immediates.as_slice()
        && inst.op.effect() == Effect::Control(Control::PushDictionary)
    {
        let parts = [Term::Cell(*root), Term::Number(*length)];
        return parts.map(|part| pool.add(part)).to_vec();
    }
    if let Effect::Control(control) = inst.op.effect() {
        return vec![by_control(pool, memory, inst, control, args); count];
    }
    if let Some(index) = inst.number_of(context::GETGLOB) {
        return vec![memory.globals.read(pool, index)];
    }
    if let Some(inputs) = changing(inst.op, &memory.globals) {
        let inputs = inputs.or(pool.inputs_of(args));
        return vec![pool.mix(inputs); count];
    }
    if let Some(known) = constant(inst).or_else(|| field_of_context(inst)) {
        return vec![pool.add(known)];
    }
    if let Some(fields) = unpacked(pool, inst, args) {
        return fields;
    }
    let result = |index| Term::Result {
        op: inst.op,
        immediates: inst.immediates.clone(),
        args: args.to_vec(),
        index,
    };
    (0..count).map(|index| pool.add(result(index))).collect()
}

/// What an instruction reads that is not the same at every time.
fn changing(op: Op, globals: &Globals) -> Option<Inputs> {
    if op.effect() == Effect::Undescribed {
        return Some(Inputs::UNKNOWN);
    }
    let reads = op.touch().reads;
    let is_read = |parts: Parts| reads.and(parts) != Parts::NOTHING;
    let is_lost = *globals == Globals::Lost && is_read(Parts::CONTEXT.or(Parts::RANDOM));
    let mut inputs = Inputs::NOTHING;
    for (parts, input) in [
        (Parts::RANDOM, Inputs::RANDOM),
        (Parts::GAS, Inputs::GAS),
        // Only `getglob` tells which variable it reads.
        (Parts::GLOBALS, Inputs::UNKNOWN),
        (Parts::STORAGE, Inputs::UNKNOWN),
    ] {
        if is_read(parts) {
            inputs = inputs.or(input);
        }
    }
    if is_lost {
        inputs = inputs.or(Inputs::UNKNOWN);
    }
    (inputs != Inputs::NOTHING).then_some(inputs)
}

fn by_control(
    pool: &mut Pool,
    memory: &Memory,
    inst: &Inst,
    control: Control,
    args: &[TermId],
) -> TermId {
    match (control, inst.immediates.as_slice()) {
        (Control::PushRegister, [Immediate::Register(Register(4))]) => memory.storage,
        (Control::PushCode(_), [Immediate::Function(function)]) => pool.add(Term::Code(*function)),
        (Control::Change(Change::WriteRegister | Change::Join(_)), _) => {
            let inputs = pool.inputs_of(args);
            pool.mix(inputs)
        }
        (_, _) => pool.mix(Inputs::UNKNOWN),
    }
}

/// A value that is written in the code.
fn constant(inst: &Inst) -> Option<Term> {
    let zeros = |count: &Int| u32::try_from(count.to_i64()?).ok();
    Some(match inst.immediates.as_slice() {
        [] if inst.op == tuple::PUSHNULL => Term::Null,
        [Immediate::Number(number)] => {
            let pushes = [
                arithmetic::PUSHINT_4,
                arithmetic::PUSHINT_8,
                arithmetic::PUSHINT_16,
                arithmetic::PUSHINT_LONG,
            ];
            if pushes.contains(&inst.op) {
                Term::Number(*number)
            } else if inst.op == arithmetic::PUSHPOW2 {
                Term::Number(shifted(1, 0, zeros(number)?))
            } else if inst.op == arithmetic::PUSHNEGPOW2 {
                Term::Number(shifted(-1, 0, zeros(number)?))
            } else if inst.op == arithmetic::PUSHPOW2DEC {
                Term::Number(shifted(0, 1, zeros(number)?))
            } else {
                return None;
            }
        }
        [Immediate::Slice(data)] => {
            let pushes = [cell::PUSHSLICE, cell::PUSHSLICE_REFS, cell::PUSHSLICE_LONG];
            if !pushes.contains(&inst.op) {
                return None;
            }
            Term::Slice(data.clone())
        }
        [Immediate::Cell(cell)] if inst.op == cell::PUSHREF => Term::Cell(*cell),
        _ => return None,
    })
}

/// The number with so many bits after it, each of them this one.
fn shifted(number: i64, bit: u64, count: u32) -> Int {
    (0..count).fold(Int::from(number), |number, _| number.append(bit, 1))
}

/// The instructions that only read a field have names enough: each field its own.
fn field_of_context(inst: &Inst) -> Option<Term> {
    let is_field = inst.op.touch().reads == Parts::CONTEXT
        && inst.args.is_empty()
        && inst.immediates.is_empty()
        && inst.results.len() == 1;
    is_field.then_some(Term::Input(Input::Context(inst.op)))
}

/// What is taken out of a tuple that was put together in the contract.
fn unpacked(pool: &mut Pool, inst: &Inst, args: &[TermId]) -> Option<Vec<TermId>> {
    let (first, rest) = args.split_first()?;
    if ![
        tuple::UNTUPLE,
        tuple::INDEX,
        tuple::INDEXVAR,
        tuple::SETINDEX,
        tuple::SETINDEXVAR,
    ]
    .contains(&inst.op)
    {
        return None;
    }
    let mut fields = fields_of(pool, *first)?;
    if inst.op == tuple::UNTUPLE {
        return (fields.len() == inst.results.len()).then_some(fields);
    }
    let index = if let [Immediate::Number(index)] = inst.immediates.as_slice() {
        index
    } else if let Term::Number(index) = pool.term(*rest.last()?) {
        index
    } else {
        return None;
    };
    let index = index.to_i64()?;
    let field = fields.get_mut(usize::try_from(index).ok()?)?;
    if [tuple::INDEX, tuple::INDEXVAR].contains(&inst.op) {
        return Some(vec![*field]);
    }
    *field = *rest.first()?;
    let count = i64::try_from(fields.len()).ok()?;
    Some(vec![pool.add(Term::Result {
        op: tuple::TUPLE,
        immediates: vec![Immediate::Number(Int::from(count))],
        args: fields,
        index: 0,
    })])
}

fn fields_of(pool: &Pool, id: TermId) -> Option<Vec<TermId>> {
    if let Term::Result { op, args, .. } = pool.term(id)
        && *op == tuple::TUPLE
    {
        return Some(args.clone());
    }
    None
}

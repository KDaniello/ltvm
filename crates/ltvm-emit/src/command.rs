//! Commands that need no knowledge of the function they are in.

use alloc::{vec, vec::Vec};

use ltvm::Inst;
use ltvm_asm::{Command, Control, Effect, Op, Operand, Register, arithmetic, control};

/// Calls the code on top with so many values. The others are out of its reach.
/// It gives back so many, or all that it has. None if a number does not fit.
pub(crate) fn call_with(takes: usize, gives: Option<usize>) -> Option<Vec<Command>> {
    let [takes, gives] = small([Some(takes), gives])?;
    if takes > 15 || gives > 15 {
        let numbers = [push_number(takes), push_number(gives)];
        let call = [bare(control::CALLXVARARGS)];
        return Some(numbers.into_iter().chain(call).collect());
    }
    Some(vec![if gives < 0 {
        numbered(control::CALLXARGS, takes)
    } else {
        let operands = [takes, gives].map(|number| Operand::Number(i64::from(number).into()));
        Command {
            op: control::CALLXARGS_1,
            operands: operands.to_vec(),
        }
    }])
}

/// Puts so many values into the code on top.
pub(crate) fn give(count: usize) -> Option<Vec<Command>> {
    let [count, all] = small([Some(count), None])?;
    if count > 15 {
        let numbers = [push_number(count), push_number(all)];
        let give = [bare(control::SETCONTVARARGS)];
        return Some(numbers.into_iter().chain(give).collect());
    }
    let operands = [count, all].map(|number| Operand::Number(i64::from(number).into()));
    let op = control::SETCONTARGS;
    let operands = operands.to_vec();
    Some(vec![Command { op, operands }])
}

/// Numbers of values as the machine wants them: no more than 255, or `-1` for
/// all.
fn small(counts: [Option<usize>; 2]) -> Option<[i32; 2]> {
    let small = |count: Option<usize>| match count {
        Some(count) => u8::try_from(count).ok().map(i32::from),
        None => Some(-1),
    };
    let [first, second] = counts;
    Some([small(first)?, small(second)?])
}

pub(crate) fn push_number(number: i32) -> Command {
    let op = match number {
        -5..=10 => arithmetic::PUSHINT_4,
        -0x80..=0x7F => arithmetic::PUSHINT_8,
        -0x8000..=0x7FFF => arithmetic::PUSHINT_16,
        _ => arithmetic::PUSHINT_LONG,
    };
    numbered(op, number)
}

pub(crate) fn bare(op: Op) -> Command {
    let operands = vec![];
    Command { op, operands }
}

pub(crate) fn numbered(op: Op, number: i32) -> Command {
    let operands = vec![Operand::Number(i64::from(number).into())];
    Command { op, operands }
}

pub(crate) fn registered(op: Op, register: u8) -> Command {
    let operands = vec![Operand::Register(Register(register))];
    Command { op, operands }
}

/// Whether all that the instruction does is push code that it carries.
pub(crate) fn pushes_code(inst: &Inst) -> bool {
    matches!(inst.op.effect(), Effect::Control(Control::PushCode(_)))
}

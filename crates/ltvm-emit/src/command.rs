//! Commands that need no knowledge of the function they are in.

use alloc::{vec, vec::Vec};

use ltvm::Inst;
use ltvm_asm::{Command, Control, Effect, Op, Operand, Register, Way, arithmetic, cell, control};

/// What each command costs besides a unit for a bit.
pub(crate) const GAS_PER_COMMAND: usize = 10;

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
    numbered(Op::pushing(i64::from(number).into()), number)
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

/// The instruction that does the same with its two values the other way round.
pub(crate) fn mirrored(op: Op) -> Option<Op> {
    const EITHER_WAY: [Op; 10] = [
        arithmetic::ADD,
        arithmetic::MUL,
        arithmetic::AND,
        arithmetic::OR,
        arithmetic::XOR,
        arithmetic::MIN,
        arithmetic::MAX,
        arithmetic::EQUAL,
        arithmetic::NEQ,
        cell::SDEQ,
    ];
    const PAIRS: [(Op, Op); 8] = [
        (arithmetic::SUB, arithmetic::SUBR),
        (arithmetic::LESS, arithmetic::GREATER),
        (arithmetic::LEQ, arithmetic::GEQ),
        (cell::STU, cell::STUR),
        (cell::STI, cell::STIR),
        (cell::STREF, cell::STREFR),
        (cell::STSLICE, cell::STSLICER),
        (cell::STB, cell::STBR),
    ];
    if EITHER_WAY.contains(&op) {
        return Some(op);
    }
    PAIRS.iter().find_map(|(one, other)| {
        if op == *one {
            Some(*other)
        } else {
            (op == *other).then_some(*one)
        }
    })
}

/// What a command costs, without what it does to cells and other code.
pub(crate) fn gas_of(command: &Command) -> usize {
    GAS_PER_COMMAND + command.bits()
}

/// Whether the machine runs the next command after this one, whatever `c0` holds.
/// Code made only of such commands does the same wherever it stands.
pub(crate) fn goes_on(command: &Command) -> bool {
    const LOOPS: [Op; 3] = [control::REPEAT, control::UNTIL, control::WHILE];
    // `c0` and `c1` are the returns, and `c2` keeps them for a caught error.
    let is_return = |operand: &Operand| matches!(operand, Operand::Register(Register(0..=2)));
    let Effect::Control(control) = command.op.effect() else {
        return command.op.effect() != Effect::Undescribed;
    };
    match control {
        Control::Go(_, Way::Call(_))
        | Control::Choose { .. }
        | Control::Throw { .. }
        | Control::CallMethod
        | Control::PushDictionary
        | Control::PushCode(_)
        | Control::PushMethod
        | Control::CallWith(_) => true,
        Control::PushRegister | Control::PopRegister => !command.operands.iter().any(is_return),
        Control::Loop(..) => LOOPS.contains(&command.op),
        Control::Go(_, Way::Jump(_) | Way::Return | Way::ReturnAlt)
        | Control::ReturnEither
        | Control::Try
        | Control::JumpMethod
        | Control::FindMethod(_)
        | Control::SaveRegister { .. }
        | Control::SameAlt(_)
        | Control::ExchangeReturns
        | Control::AtExit
        | Control::AtExitAlt
        | Control::SetExitAlt
        | Control::Change(_) => false,
    }
}

//! A [`Draft`] as text, for the people who work on LTVM.
//!
//! ```text
//! fn f0 = method 0 {
//! b0(v0, v1):
//!     v2 = leq v1, v0
//!     throwifnot v2, 100
//!     v3 = sub v0, v1
//!     return v3
//! }
//! ```
//!
//! # How to read it
//!
//! | Text                     | Meaning                                          |
//! |--------------------------|--------------------------------------------------|
//! | `fn f0`                  | the first function of the module                 |
//! | `= method 0`             | the number it is called by, if it has one        |
//! | `b0(v0, v1):`            | its first block and the values the block gets    |
//! | `v2 = leq v1, v0`        | an instruction: results, name, inputs            |
//! | `v2`, `100`              | a value, a constant written into the instruction |
//! | `c4`                     | a control register written into the instruction  |
//! | `x{AB}`                  | bits written into the instruction, as TON does   |
//! | `cell0`                  | a cell, whose bits stand above the functions     |
//! | `cell0 = x{AB} cell1`    | its bits and the cells it refers to              |
//! | `f3`                     | a function that is called or used as a value     |
//! | `b1(v2) catch b4():`     | where an error in this block goes                |
//! | `return v3`, `throw 130` | how the block ends                               |
//! | `throw 130 with v3`      | the same, and `v3` goes with the error           |
//! | `return only v3`         | the same, but the rest of the stack is gone      |
//! | `return alt v3`          | returns to the second place, `c1`                |
//! | `jump b2(v3)`            | goes to a block, whose parameter becomes `v3`    |
//! | `if v3 then b1() else …` | goes to `b1` if `v3` is not zero                 |
//! | `repeat v3 in b1() …`    | goes to `b1` while the count is over zero        |
//! | `dictuget … then b1() …` | goes to `b1` if the instruction gives `-1`       |
//! | `method v3 with v0 …`    | goes to the function with that method number     |
//! | `unreachable`            | the function called before never comes back      |
//! | `unknown instruction`    | the block ends here: its next bits are not known |
//! | `undescribed ifelse`     | the block ends here: what it does is not known   |
//! | `unknown jump`           | the block ends here: where it goes is not proven |
//! | `unknown jump with v2`   | the same, and `v2` is left for the code after it |
//! | `empty stack`            | the block ends here: the next one is sure to fail |
//! | `too large`              | the block ends here: too many ways lead on       |
//! | `unknown methods`        | the contract may have functions not listed here  |
//!
//! In a list of values the last one is the top of the stack. Constants stand
//! after the values. `f0` and `b0` are places, not names: they shift when
//! something is inserted before them.
//!
//! With [`print_typed`] every value has its type where it is made: `v3: int, v4:
//! slice = ldu v1, 32`. A value of type `never` is one that never is: nothing
//! comes to where it would be made.
//!
//! # What to rely on
//!
//! - Every field of the module is seen in the text, and nothing is added. So
//!   [`parse`](crate::parse) gives a checked module back from it.
//! - The same module always gives the same text.
//! - Printing does not check the module. One that makes no sense is printed
//!   as it stands, so that it can be looked at.
//!
//! # How to change it
//!
//! Each part of a module has its own function here, such as [`write_block`]
//! for a [`Block`]. Structures are taken apart without `..` and enums are
//! matched without `_`: a new field or variant does not compile until it is
//! printed.

use alloc::string::String;
use core::fmt::{self, Write};

use ltvm_asm::{MethodId, Register};
use ltvm_cell::Kind;

use crate::{
    block::{Block, BlockId, ErrorCode, Exit, ExitCode, Reason, Target, Value},
    data::{Cell, CellId, Data},
    infer::Types,
    inst::{Immediate, Inst},
    module::{Coverage, Draft, Function, FunctionId, Module},
};

/// Writes a value where it is made.
type Made<'a> = &'a dyn Fn(&mut String, Value);

/// Shows everything a draft holds, one instruction a line. Never fails.
#[must_use]
pub fn print(draft: &Draft) -> String {
    draft_text(draft, |out, _, value| write_value(out, value))
}

/// The same, with the type of every value.
#[must_use]
pub fn print_typed(module: &Module, types: &Types) -> String {
    draft_text(module.draft(), |out, function, value| {
        write_value(out, value);
        write(out, format_args!(": {}", types.of(function, value)));
    })
}

fn draft_text(draft: &Draft, made: impl Fn(&mut String, FunctionId, Value)) -> String {
    let Draft {
        functions,
        cells,
        coverage,
    } = draft;
    let mut text = String::new();
    let out = &mut text;
    for (place, cell) in cells.iter().enumerate() {
        write_cell(out, place, cell);
    }
    for (place, function) in functions.iter().enumerate() {
        if place > 0 || !cells.is_empty() {
            out.push('\n');
        }
        let made = |out: &mut String, value| made(out, FunctionId(place), value);
        write_function(out, place, function, &made);
    }
    match coverage {
        Coverage::Full => {}
        Coverage::Partial => {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str("unknown methods\n");
        }
    }
    text
}

fn write(out: &mut String, text: fmt::Arguments<'_>) {
    out.write_fmt(text).expect("a string takes any text");
}

fn write_cell(out: &mut String, place: usize, cell: &Cell) {
    let Cell { kind, data } = cell;
    let kind = match kind {
        Kind::Ordinary => "",
        Kind::PrunedBranch => "pruned branch ",
        Kind::Library => "library ",
        Kind::MerkleProof => "merkle proof ",
        Kind::MerkleUpdate => "merkle update ",
    };
    write(out, format_args!("cell{place} = {kind}"));
    write_data(out, data);
    out.push('\n');
}

fn write_function(out: &mut String, place: usize, function: &Function, made: Made<'_>) {
    let Function { method, blocks } = function;
    write(out, format_args!("fn f{place}"));
    if let Some(MethodId(number)) = method {
        write(out, format_args!(" = method {number}"));
    }
    out.push_str(" {\n");
    for (place, block) in blocks.iter().enumerate() {
        write_block(out, place, block, made);
    }
    out.push_str("}\n");
}

fn write_block(out: &mut String, place: usize, block: &Block, made: Made<'_>) {
    let Block {
        params,
        body,
        exit,
        handler,
    } = block;
    write(out, format_args!("b{place}("));
    write_list(out, params, |out, value| made(out, *value));
    out.push(')');
    if let Some(handler) = handler {
        out.push_str(" catch ");
        write_target(out, handler);
    }
    out.push_str(":\n");
    for inst in body {
        out.push_str("    ");
        write_inst(out, inst, made);
        out.push('\n');
    }
    out.push_str("    ");
    write_exit(out, exit);
    out.push('\n');
}

fn write_inst(out: &mut String, inst: &Inst, made: Made<'_>) {
    let Inst {
        op,
        args,
        results,
        immediates,
    } = inst;
    if !results.is_empty() {
        write_list(out, results, |out, value| made(out, *value));
        out.push_str(" = ");
    }
    out.push_str(op.name());
    if !args.is_empty() {
        out.push(' ');
        write_values(out, args);
    }
    if !immediates.is_empty() {
        out.push_str(if args.is_empty() { " " } else { ", " });
        write_list(out, immediates, write_immediate);
    }
}

fn write_exit(out: &mut String, exit: &Exit) {
    match exit {
        Exit::Return(values) => write_with(out, "return", " ", values),
        Exit::ReturnOnly(values) => write_with(out, "return only", " ", values),
        Exit::ReturnAlt(values) => write_with(out, "return alt", " ", values),
        Exit::Throw { code, arg } => write_throw(out, *code, arg.as_slice()),
        Exit::Unreachable => out.push_str("unreachable"),
        Exit::Jump(target) => write_way(out, "jump ", target),
        Exit::Branch { condition, yes, no } => {
            write_of(out, "if", *condition, &[]);
            write_fork(out, yes, no);
        }
        Exit::Repeat {
            count,
            again,
            after,
        } => {
            write_of(out, "repeat", *count, &[]);
            write_way(out, " in ", again);
            write_way(out, " then ", after);
        }
        Exit::Either { inst, yes, no } => {
            write_inst(out, inst, &write_value);
            write_fork(out, yes, no);
        }
        Exit::Method {
            number,
            values,
            missing,
        } => {
            write_of(out, "method", *number, values);
            write_way(out, " else ", missing);
        }
        Exit::Run { code, values, then } => write_run(out, *code, values, *then),
        Exit::Unknown { reason, values } => {
            write_reason(out, *reason);
            write_with(out, "", " with ", values);
        }
    }
}

fn write_run(out: &mut String, code: Value, values: &[Value], then: Option<FunctionId>) {
    write_of(out, "run", code, values);
    if let Some(FunctionId(then)) = then {
        write(out, format_args!(" then f{then}"));
    }
}

fn write_throw(out: &mut String, code: ErrorCode, arg: &[Value]) {
    out.push_str("throw ");
    match code {
        ErrorCode::Known(ExitCode(code)) => write(out, format_args!("{code}")),
        ErrorCode::Value(value) => write_value(out, value),
    }
    write_with(out, "", " with ", arg);
}

/// What an exit does with one value, and those that go on with it.
fn write_of(out: &mut String, what: &str, value: Value, others: &[Value]) {
    write(out, format_args!("{what} "));
    write_value(out, value);
    write_with(out, "", " with ", others);
}

fn write_reason(out: &mut String, reason: Reason) {
    match reason {
        Reason::UnknownInstruction => out.push_str("unknown instruction"),
        Reason::UndescribedInstruction(op) => write(out, format_args!("undescribed {}", op.name())),
        Reason::UnknownJump => out.push_str("unknown jump"),
        Reason::EmptyStack => out.push_str("empty stack"),
        Reason::TooLarge => out.push_str("too large"),
    }
}

fn write_fork(out: &mut String, yes: &Target, no: &Target) {
    write_way(out, " then ", yes);
    write_way(out, " else ", no);
}

fn write_way(out: &mut String, before: &str, target: &Target) {
    out.push_str(before);
    write_target(out, target);
}

fn write_target(out: &mut String, target: &Target) {
    let Target {
        block: BlockId(place),
        args,
    } = target;
    write(out, format_args!("b{place}("));
    write_values(out, args);
    out.push(')');
}

/// Puts the values after the text, if there are any.
fn write_with(out: &mut String, text: &str, between: &str, values: &[Value]) {
    out.push_str(text);
    if !values.is_empty() {
        out.push_str(between);
        write_values(out, values);
    }
}

fn write_values(out: &mut String, values: &[Value]) {
    write_list(out, values, |out, value| write_value(out, *value));
}

fn write_value(out: &mut String, Value(number): Value) {
    write(out, format_args!("v{number}"));
}

fn write_immediate(out: &mut String, immediate: &Immediate) {
    match immediate {
        Immediate::Number(number) => write(out, format_args!("{number}")),
        Immediate::Register(Register(number)) => write(out, format_args!("c{number}")),
        Immediate::Slice(data) => write_data(out, data),
        Immediate::Cell(CellId(place)) => write(out, format_args!("cell{place}")),
        Immediate::Function(FunctionId(place)) => write(out, format_args!("f{place}")),
    }
}

/// Bits and then the cells they come with, all as one item of a list.
fn write_data(out: &mut String, data: &Data) {
    let Data { bits, refs } = data;
    write(out, format_args!("{bits}"));
    for CellId(place) in refs {
        write(out, format_args!(" cell{place}"));
    }
}

fn write_list<T>(out: &mut String, items: &[T], write_item: impl Fn(&mut String, &T)) {
    for (place, item) in items.iter().enumerate() {
        if place > 0 {
            out.push_str(", ");
        }
        write_item(out, item);
    }
}

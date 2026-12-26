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
//! Each part of a module has its own function here, such as [`block_text`]
//! for a [`Block`]. Structures are taken apart without `..` and enums are
//! matched without `_`: a new field or variant does not compile until it is
//! printed.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use ltvm_asm::{MethodId, Register};
use ltvm_cell::Kind;

use crate::{
    block::{Block, BlockId, ErrorCode, Exit, ExitCode, Reason, Target, Value},
    data::{Cell, CellId, Data},
    infer::Types,
    inst::{Immediate, Inst},
    module::{Coverage, Draft, Function, FunctionId, Module},
};

/// The text of a value where it is made.
type Made<'a> = &'a dyn Fn(Value) -> String;

/// Shows everything a draft holds, one instruction a line. Never fails.
#[must_use]
pub fn print(draft: &Draft) -> String {
    draft_text(draft, |_, value| value_text(value))
}

/// The same, with the type of every value.
#[must_use]
pub fn print_typed(module: &Module, types: &Types) -> String {
    draft_text(module.draft(), |function, value| {
        format!("{}: {}", value_text(value), types.of(function, value))
    })
}

fn draft_text(draft: &Draft, made: impl Fn(FunctionId, Value) -> String) -> String {
    let Draft {
        functions,
        cells,
        coverage,
    } = draft;
    let mut texts = Vec::new();
    if !cells.is_empty() {
        let lines = cells.iter().enumerate();
        texts.push(lines.map(|(place, cell)| cell_text(place, cell)).collect());
    }
    let functions = functions.iter().enumerate();
    texts.extend(functions.map(|(place, function)| {
        function_text(place, function, &|value| made(FunctionId(place), value))
    }));
    match coverage {
        Coverage::Full => {}
        Coverage::Partial => texts.push(String::from("unknown methods\n")),
    }
    texts.join("\n")
}

fn cell_text(place: usize, cell: &Cell) -> String {
    let Cell { kind, data } = cell;
    let kind = match kind {
        Kind::Ordinary => "",
        Kind::PrunedBranch => "pruned branch ",
        Kind::Library => "library ",
        Kind::MerkleProof => "merkle proof ",
        Kind::MerkleUpdate => "merkle update ",
    };
    format!("cell{place} = {kind}{}\n", data_text(data))
}

fn function_text(place: usize, function: &Function, made: Made<'_>) -> String {
    let Function { method, blocks } = function;
    let number = match method {
        Some(MethodId(number)) => format!(" = method {number}"),
        None => String::new(),
    };
    let body: String = blocks
        .iter()
        .enumerate()
        .map(|(block_place, block)| block_text(block_place, block, made))
        .collect();
    format!("fn f{place}{number} {{\n{body}}}\n")
}

fn block_text(place: usize, block: &Block, made: Made<'_>) -> String {
    let Block {
        params,
        body,
        exit,
        handler,
    } = block;
    let mut text = format!("b{place}({})", made_text(params, made));
    if let Some(handler) = handler {
        text.push_str(" catch ");
        text.push_str(&target_text(handler));
    }
    text.push_str(":\n");
    let insts = body.iter().map(|inst| inst_text(inst, made));
    let lines = insts.chain([exit_text(exit)]);
    for line in lines {
        text.push_str("    ");
        text.push_str(&line);
        text.push('\n');
    }
    text
}

fn inst_text(inst: &Inst, made: Made<'_>) -> String {
    let Inst {
        op,
        args,
        results,
        immediates,
    } = inst;
    let mut text = String::new();
    if !results.is_empty() {
        text.push_str(&made_text(results, made));
        text.push_str(" = ");
    }
    text.push_str(op.name());
    let values = args.iter().copied().map(value_text);
    let constants = immediates.iter().map(immediate_text);
    let inputs = list_text(values.chain(constants));
    if !inputs.is_empty() {
        text.push(' ');
        text.push_str(&inputs);
    }
    text
}

fn exit_text(exit: &Exit) -> String {
    match exit {
        Exit::Return(values) => with_values("return", " ", values),
        Exit::ReturnOnly(values) => with_values("return only", " ", values),
        Exit::ReturnAlt(values) => with_values("return alt", " ", values),
        Exit::Throw { code, arg } => {
            let code = match code {
                ErrorCode::Known(ExitCode(code)) => code.to_string(),
                ErrorCode::Value(value) => value_text(*value),
            };
            with_values(&format!("throw {code}"), " with ", arg.as_slice())
        }
        Exit::Unreachable => String::from("unreachable"),
        Exit::Jump(target) => format!("jump {}", target_text(target)),
        Exit::Branch { condition, yes, no } => {
            fork_text(&format!("if {}", value_text(*condition)), yes, no)
        }
        Exit::Repeat {
            count,
            again,
            after,
        } => format!(
            "repeat {} in {} then {}",
            value_text(*count),
            target_text(again),
            target_text(after)
        ),
        Exit::Either { inst, yes, no } => fork_text(&inst_text(inst, &value_text), yes, no),
        Exit::Method {
            number,
            values,
            missing,
        } => {
            let method = format!("method {}", value_text(*number));
            let method = with_values(&method, " with ", values);
            format!("{method} else {}", target_text(missing))
        }
        Exit::Run { code, values, then } => run_text(*code, values, *then),
        Exit::Unknown { reason, values } => with_values(&reason_text(*reason), " with ", values),
    }
}

fn run_text(code: Value, values: &[Value], then: Option<FunctionId>) -> String {
    let run = with_values(&format!("run {}", value_text(code)), " with ", values);
    match then {
        Some(FunctionId(then)) => format!("{run} then f{then}"),
        None => run,
    }
}

fn reason_text(reason: Reason) -> String {
    match reason {
        Reason::UnknownInstruction => String::from("unknown instruction"),
        Reason::UndescribedInstruction(op) => format!("undescribed {}", op.name()),
        Reason::UnknownJump => String::from("unknown jump"),
        Reason::EmptyStack => String::from("empty stack"),
        Reason::TooLarge => String::from("too large"),
    }
}

fn fork_text(what: &str, yes: &Target, no: &Target) -> String {
    format!("{what} then {} else {}", target_text(yes), target_text(no))
}

fn target_text(target: &Target) -> String {
    let Target {
        block: BlockId(place),
        args,
    } = target;
    format!("b{place}({})", values_text(args))
}

/// Puts the values after the text, if there are any.
fn with_values(text: &str, between: &str, values: &[Value]) -> String {
    if values.is_empty() {
        String::from(text)
    } else {
        format!("{text}{between}{}", values_text(values))
    }
}

fn made_text(values: &[Value], made: Made<'_>) -> String {
    list_text(values.iter().copied().map(made))
}

fn values_text(values: &[Value]) -> String {
    list_text(values.iter().copied().map(value_text))
}

fn value_text(Value(number): Value) -> String {
    format!("v{number}")
}

fn immediate_text(immediate: &Immediate) -> String {
    match immediate {
        Immediate::Number(number) => number.to_string(),
        Immediate::Register(Register(number)) => format!("c{number}"),
        Immediate::Slice(data) => data_text(data),
        Immediate::Cell(CellId(place)) => format!("cell{place}"),
        Immediate::Function(FunctionId(place)) => format!("f{place}"),
    }
}

/// Bits and then the cells they come with, all as one item of a list.
fn data_text(data: &Data) -> String {
    let Data { bits, refs } = data;
    let cells = refs.iter().map(|CellId(place)| format!(" cell{place}"));
    [bits.to_string()].into_iter().chain(cells).collect()
}

fn list_text(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    items.join(", ")
}

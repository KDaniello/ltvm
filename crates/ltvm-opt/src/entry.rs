//! Messages that go to their handler without the table of methods.
//!
//! The network runs a contract with the number 0 for a message from another
//! contract and with -1 for one from outside. Compilers put both into the table,
//! where each step on the way opens a cell. Here the entry asks for these two
//! itself, and what they do lies in it:
//!
//! ```text
//! b0(v0):                      b0(v0, v1, v2):
//!     method v0 else b1            if v2 then b1 else b2(v0, v1)
//!                              b1:
//!                                  v3 = eqint v2, -1
//!                                  if v3 then b7(v0, v1) else b9(v0, v1, v2)
//!                              b9(v20, v21, v22):
//!                                  method v22 with v20, v21 else b10
//! ```
//!
//! For all other numbers this costs two short instructions more.

use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::mem;

use ltvm::{
    Block, BlockId, Draft, Editor, Exit, Function, FunctionId, Immediate, Inst, MethodId, Module,
    Signature, Target, Value,
};
use ltvm_asm::{arithmetic, control};

use crate::names::names_in;

const FROM_INSIDE: MethodId = MethodId(0);
const FROM_OUTSIDE: MethodId = MethodId(-1);

/// The code for one of the two numbers, and how the entry comes to it.
struct Handler<'a> {
    method: MethodId,
    id: FunctionId,
    function: &'a Function,
    /// None if it is written into the entry.
    call: Option<Signature>,
}

impl<'a> Handler<'a> {
    fn new(id: FunctionId, function: &'a Function) -> Option<Self> {
        let numbers = [FROM_INSIDE, FROM_OUTSIDE];
        let method = function.method.filter(|own| numbers.contains(own))?;
        // An error that is caught empties the stack, and a return after that needs
        // code of its own to bring back what the caller had.
        let catches = function.blocks.iter().any(|block| block.handler.is_some());
        let returns = |block: &Block| matches!(block.exit, Exit::Return(_));
        let call = if catches && function.blocks.iter().any(returns) {
            Some(Signature::find(&function.blocks)?)
        } else {
            None
        };
        Some(Self {
            method,
            id,
            function,
            call,
        })
    }

    /// Writes the handler for these values on the stack, and gives the way to it.
    fn write(&self, code: &mut Editor<'_>, given: &[Value]) -> Target {
        let Some(signature) = self.call else {
            return graft(code, self.function, given);
        };
        let (deeper, args) = given.split_at(given.len().saturating_sub(signature.takes));
        let results = (0..signature.gives.unwrap_or(0)).map(|_| code.new_value());
        let results: Vec<Value> = results.collect();
        let left = deeper.iter().chain(&results).copied().collect();
        let block = code.add_block(&[]);
        let inst = Inst {
            op: control::CALLREF,
            args: args.to_vec(),
            results,
            immediates: vec![self.id.into()],
        };
        code.push_inst(block, inst);
        let comes_back = signature.gives.is_some();
        code.end(
            block,
            if comes_back {
                Exit::Return(left)
            } else {
                Exit::Unreachable
            },
        );
        block.with(&[])
    }
}

/// Lets the entry go to the handlers of messages by itself, if all that it does
/// is look for a method.
#[must_use]
pub fn enter_directly(module: Module) -> Draft {
    let mut draft = module.into_draft();
    let named = draft.functions.iter_mut().flat_map(names_in);
    let named: Vec<FunctionId> = named.map(|id| *id).collect();
    let functions = draft.functions.iter().enumerate();
    let functions = functions.map(|(place, function)| (FunctionId(place), function));
    let handlers = functions
        .clone()
        .filter_map(|(id, own)| Handler::new(id, own));
    let mut handlers: Vec<Handler<'_>> = handlers.collect();
    // Most messages come from other contracts, so these are asked for first.
    handlers.sort_by_key(|handler| handler.method != FROM_INSIDE);

    // Nothing asks for a handler by its number any more. One that others call needs
    // the number still.
    let freed = handlers.iter().map(|handler| handler.id);
    let freed: Vec<FunctionId> = freed.filter(|id| !named.contains(id)).collect();
    let mut left = functions.filter(|(id, _)| !freed.contains(id));
    let has_table = left.any(|(_, function)| function.method.is_some());

    let entry = draft.functions.first().filter(|own| own.is_dispatcher());
    let Some(entry) = entry.filter(|_| !handlers.is_empty()) else {
        return draft;
    };
    let mut table = entry.clone();
    let start = table.blocks.first_mut();
    let body = start.map_or(Vec::new(), |block| {
        if let (false, Exit::Method { missing, .. }) = (has_table, &block.exit) {
            block.exit = Exit::Jump(missing.clone());
        }
        mem::take(&mut block.body)
    });
    let entry = write_entry(body, &table, &handlers);
    for (place, function) in draft.functions.iter_mut().enumerate() {
        if freed.contains(&FunctionId(place)) {
            function.method = None;
        }
    }
    if let Some(first) = draft.functions.first_mut() {
        *first = entry;
    }
    draft
}

/// The entry: what it does first, then each handler, then the table.
fn write_entry(body: Vec<Inst>, table: &Function, handlers: &[Handler<'_>]) -> Function {
    let mut entry = Function {
        method: table.method,
        blocks: Vec::new(),
    };
    let mut code = Editor::new(&mut entry);
    let most = handlers.iter().map(|handler| takes(handler.function));
    let most = most.fold(takes(table).saturating_sub(1), usize::max);
    let under: Vec<Value> = (0..most).map(|_| code.new_value()).collect();
    let number = code.new_value();
    let all: Vec<Value> = under.iter().copied().chain([number]).collect();

    let mut here = code.add_block(&all);
    for inst in body {
        code.push_inst(here, inst);
    }
    for handler in handlers {
        let way = handler.write(&mut code, &under);
        let next = code.add_block(&[]);
        let (condition, yes, no) = if handler.method == FROM_INSIDE {
            (number, next.with(&[]), way)
        } else {
            let asked = Immediate::from(i64::from(handler.method.0));
            let [is_asked] = code.push(here, arithmetic::EQINT, &[number], &[asked]);
            (is_asked, way, next.with(&[]))
        };
        code.end(here, Exit::Branch { condition, yes, no });
        here = next;
    }
    let table = graft(&mut code, table, &all);
    code.end(here, Exit::Jump(table));
    entry
}

/// How much of the stack the function works with.
fn takes(function: &Function) -> usize {
    function
        .blocks
        .first()
        .map_or(0, |block| block.params.len())
}

/// Copies the blocks of a function in, and gives the way to them for one who has
/// these values on the stack. That must be no less than the function takes.
fn graft(code: &mut Editor<'_>, function: &Function, given: &[Value]) -> Target {
    let made = function.blocks.iter().flat_map(Block::makes);
    let names: BTreeMap<Value, Value> = made.map(|value| (value, code.new_value())).collect();
    let name = |value: &mut Value| {
        if let Some(own) = names.get(value) {
            *value = *own;
        }
    };
    let mut ids = Vec::new();
    for block in &function.blocks {
        let mut params = block.params.clone();
        params.iter_mut().for_each(name);
        ids.push(code.add_block(&params));
    }
    let deeper = given.len().saturating_sub(takes(function));
    let (deeper, own) = given.split_at(deeper);
    for (id, block) in ids.iter().zip(&function.blocks) {
        let mut block = block.clone();
        block.exit.reads_mut().into_iter().for_each(name);
        leave(&mut block.exit, deeper);
        for way in block.ways_mut() {
            way.target.args.iter_mut().for_each(name);
            if let Some(id) = ids.get(way.target.block.0) {
                way.target.block = *id;
            }
        }
        for mut inst in block.body {
            inst.args.iter_mut().chain(&mut inst.results).for_each(name);
            code.push_inst(*id, inst);
        }
        code.end(*id, block.exit);
        if let Some(handler) = block.handler {
            code.set_handler(*id, handler);
        }
    }
    let first = ids.first().copied().unwrap_or(BlockId(0));
    first.with(own)
}

/// What a function does not take stays under all that it leaves. In a function
/// that takes it, the exit has to name it.
fn leave(exit: &mut Exit, deeper: &[Value]) {
    match exit {
        Exit::Return(values)
        | Exit::ReturnAlt(values)
        | Exit::Method { values, .. }
        | Exit::Run { values, .. }
        | Exit::Unknown { values, .. } => {
            values.splice(0..0, deeper.iter().copied());
        }
        Exit::ReturnOnly(_)
        | Exit::Throw { .. }
        | Exit::Jump(_)
        | Exit::Branch { .. }
        | Exit::Repeat { .. }
        | Exit::Either { .. }
        | Exit::Unreachable => {}
    }
}

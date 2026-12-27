//! A module of functions becomes the code of a contract.
//!
//! Each function goes through four steps, and each step is a file:
//!
//! | Step                         | What it does                                 |
//! |------------------------------|----------------------------------------------|
//! | [`loops`](crate::loops)      | gives every loop one way in                  |
//! | [`native`](crate::native)    | finds those that the machine can turn itself |
//! | [`place`](crate::place)      | puts values on the stack                     |
//! | [`shape`](crate::shape)      | puts blocks into pieces of code              |
//!
//! The order matters. A loop can keep a hidden value on the stack, so the loops
//! must be known before the values get their places.
//!
//! # Where a function lies
//!
//! One that is called by its number lies in the table of methods. One that is
//! called by its code stands right there if it is short or nobody else calls it.
//! Otherwise it has a cell, and every call and the table lead to the same one.
//!
//! # Errors and the caller
//!
//! An error that is caught has emptied the whole stack, even what the caller
//! had there. A function that must bring that back runs as code that sees only
//! its own values, and the caller of a function that does not brings it back
//! itself:
//!
//! ```text
//! pushcont {the function}, callxargs 2          two parameters
//! preparedict 5, callxargs_1 3, 1               two values and the number
//! ```

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Block, BlockId, Coverage, Draft, Exit, Function, FunctionId, Immediate, Module};
use ltvm_asm::{
    Body, BodyId, Code, Command, End, Method, Methods, Operand, Register, cell, control,
};

use crate::{
    command::{call_with, pushes_code},
    error::Error,
    graph::Graph,
    loops::prepare,
    module::Cells,
    native::Natives,
    place::{Callee, KEY_BITS, Layouts, Placer, Subject, jump_by_table},
    shape::{Bodies, COPIED_BITS_MAX, shape},
    stack::Moves,
};

/// How often a function is written anew to get a better order on the stack.
const TRIES: usize = 8;
/// A function called from one place saves the way to its cell there with each run. To
/// keep a bit for years costs as much as to run it a few times.
const ONCE_CALLED_BITS_MAX: usize = 300;
/// The least and the greatest number that a key of the table holds.
const NUMBERS: core::ops::RangeInclusive<i32> = -(1 << 18)..=(1 << 18) - 1;

/// Writes the commands of a whole contract. The first function is the entry.
pub fn emit(module: &Module) -> Result<Code, Error> {
    let Draft {
        functions,
        cells,
        coverage,
    } = module.draft();
    if *coverage == Coverage::Partial {
        return Err(Error::MissingMethods);
    }
    let mut cells = Cells::new(cells);
    let mut bodies = Bodies::new(find_standing(functions));
    let moves = Moves::new();
    let callees: Vec<Callee> = functions.iter().map(Callee::new).collect();
    for id in callees_first(functions) {
        let function = functions
            .get(id.0)
            .expect("the order is of these functions");
        let body = emit_function(id, function, &callees, &moves, &mut cells, &mut bodies)?;
        bodies.set(id, body);
    }
    // A call can go through the entry if it only looks for a method: `c3` holds
    // it from the start.
    let is_dispatched = functions.first().is_some_and(Function::is_dispatcher);
    let has_methods = functions.iter().any(|function| function.method.is_some());
    if functions.iter().any(calls) && has_methods && !is_dispatched {
        set_dispatcher(&mut bodies);
    }
    let methods = find_methods(functions, &mut bodies)?;
    Ok(Code {
        cells: cells.builder.into_cells(),
        bodies: bodies.list,
        entry: BodyId(0),
        methods,
    })
}

/// How long the code of each function may be to stand where it is called. If that is
/// the only place and the table does not have it, no second copy is made.
fn find_standing(functions: &[Function]) -> Vec<usize> {
    let called: Vec<FunctionId> = functions.iter().flat_map(called_by_code).collect();
    let numbered = functions.iter().zip((0..).map(FunctionId));
    let lengths = numbered.map(|(function, id)| {
        let calls = called.iter().filter(|own| **own == id).count();
        match (calls, function.method) {
            (1, None) => usize::MAX,
            (1, Some(_)) => ONCE_CALLED_BITS_MAX,
            (_, _) => COPIED_BITS_MAX,
        }
    });
    lengths.collect()
}

/// Every place where the function calls another one by its code.
fn called_by_code(function: &Function) -> impl Iterator<Item = FunctionId> {
    let insts = function.blocks.iter().flat_map(|block| &block.body);
    let calls = insts.filter(|inst| inst.op == control::CALLREF);
    let named = calls.flat_map(|inst| &inst.immediates);
    named.filter_map(|immediate| match immediate {
        Immediate::Function(id) => Some(*id),
        Immediate::Number(_)
        | Immediate::Register(_)
        | Immediate::Slice(_)
        | Immediate::Cell(_) => None,
    })
}

/// All functions, each after those that it calls by their code. How they are called
/// depends on how long they have become.
fn callees_first(functions: &[Function]) -> Vec<FunctionId> {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for place in 0..functions.len() {
        let mut left = vec![FunctionId(place)];
        while let Some(id) = left.last().copied() {
            let is_new = seen.insert(id);
            let called = functions.get(id.0).into_iter().flat_map(called_by_code);
            let below = called.filter(|id| is_new && !seen.contains(id));
            let below: Vec<FunctionId> = below.collect();
            if below.is_empty() {
                left.pop();
                if !order.contains(&id) {
                    order.push(id);
                }
            } else {
                left.extend(below);
            }
        }
    }
    order
}

fn emit_function(
    id: FunctionId,
    function: &Function,
    callees: &[Callee],
    moves: &Moves,
    cells: &mut Cells,
    bodies: &mut Bodies,
) -> Result<Body, Error> {
    let is_unknown = |block: &Block| matches!(block.exit, Exit::Unknown { .. });
    if let Some(place) = function.blocks.iter().position(is_unknown) {
        let block = BlockId(place);
        return Err(Error::UnknownCode {
            function: id,
            block,
        });
    }
    let blocks = prepare(function.blocks.clone());
    let graph = Graph::new(&blocks);
    let natives = Natives::find(&blocks, &graph);
    let subject = Subject {
        id,
        blocks: &blocks,
        graph: &graph,
        natives: &natives,
        callees,
    };
    // The orders of all blocks change at once, so a try can be worse than the one
    // before, and the next one better than both.
    let mut tried = vec![Layouts::new()];
    let mut best = Placer::new(&subject, moves, cells, &Layouts::new())?.place()?;
    let mut wishes = best.wishes.clone();
    while tried.len() <= TRIES && !tried.contains(&wishes) {
        let next = Placer::new(&subject, moves, cells, &wishes)?.place();
        tried.push(wishes);
        // An order that suits all ways can still be too deep somewhere.
        let Ok(next) = next else { break };
        wishes = next.wishes.clone();
        if next.gas < best.gas {
            best = next;
        }
    }
    let body = shape(&graph, &natives, &best.blocks, bodies);
    if is_caller_lost(&blocks, &graph) {
        return enclose(id, function, body, bodies);
    }
    Ok(body)
}

/// Makes the function run as code that sees only its own values.
fn enclose(
    id: FunctionId,
    function: &Function,
    body: Body,
    bodies: &mut Bodies,
) -> Result<Body, Error> {
    let loses_all = |block: &Block| {
        matches!(
            block.exit,
            Exit::ReturnOnly(_) | Exit::ReturnAlt(_) | Exit::Method { .. } | Exit::Run { .. }
        )
    };
    if function.blocks.iter().any(loses_all) {
        return Err(Error::WrongReturn { function: id });
    }
    let params = function.blocks.first().map(|block| block.params.len());
    let calls = call_with(params.unwrap_or(0), None);
    let push = Command {
        op: cell::PUSHCONT_SHORT,
        operands: vec![Operand::Code(bodies.add(body))],
    };
    let mut commands = vec![push];
    commands.extend(calls.ok_or(Error::StackTooDeep { function: id })?);
    Ok(Body {
        commands,
        end: End::Finished,
    })
}

/// Whether a caught error may empty the stack on the way to a return that has
/// to leave there what the caller had.
fn is_caller_lost(blocks: &[Block], graph: &Graph) -> bool {
    let handlers = graph.order.iter().filter_map(|id| blocks.get(id.0));
    let handlers = handlers.filter_map(|block| block.handler.as_ref());
    let mut left: Vec<BlockId> = handlers.map(|target| target.block).collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = left.pop() {
        if seen.insert(id) {
            left.extend(graph.after.get(&id).into_iter().flatten());
        }
    }
    let mut reached = seen.iter().filter_map(|id| blocks.get(id.0));
    reached.any(|block| {
        matches!(
            block.exit,
            Exit::Return(_) | Exit::ReturnAlt(_) | Exit::Run { .. }
        )
    })
}

/// The table of methods. One that is also called by its code lies in a cell of its
/// own, and the table leads there: a second copy would be longer than that way is
/// dear, for only those outside go by the table then.
fn find_methods(functions: &[Function], bodies: &mut Bodies) -> Result<Methods, Error> {
    let commands = bodies.list.iter().flat_map(|body| &body.commands);
    let calls = commands.filter(|command| command.op == control::CALLREF);
    let operands = calls.flat_map(|command| command.operands.clone());
    let called: Vec<Operand> = operands.collect();
    let mut methods = BTreeMap::new();
    for (place, function) in functions.iter().enumerate() {
        let Some(number) = function.method else {
            continue;
        };
        if !NUMBERS.contains(&number.0) {
            let function = FunctionId(place);
            return Err(Error::WrongMethod { function });
        }
        let mut body = BodyId(place);
        if called.contains(&Operand::Code(body)) {
            body = bodies.add(Body {
                commands: vec![],
                end: End::Next(body),
            });
        }
        methods.insert(number, Method { number, body });
    }
    if methods.is_empty() {
        return Ok(Methods::Absent);
    }
    Ok(Methods::Found {
        key_bits: KEY_BITS,
        methods: methods.into_values().collect(),
        unread: vec![],
    })
}

/// Whether the function calls another one by its number, or reads the code that
/// finds it.
fn calls(function: &Function) -> bool {
    let insts = function.blocks.iter().flat_map(|block| &block.body);
    let mut insts = insts.filter(|inst| !pushes_code(inst) && inst.op != control::CALLREF);
    insts.any(|inst| {
        let reads = inst.op == control::PUSHCTR;
        inst.immediates.iter().any(|immediate| match immediate {
            Immediate::Function(_) => true,
            Immediate::Register(register) => reads && *register == Register(3),
            Immediate::Number(_) | Immediate::Slice(_) | Immediate::Cell(_) => false,
        })
    })
}

/// Puts code that only looks for a method into `c3` before all the rest.
fn set_dispatcher(bodies: &mut Bodies) {
    let dispatcher = bodies.add(Body {
        commands: jump_by_table().to_vec(),
        end: End::Finished,
    });
    let push = Command {
        op: cell::PUSHCONT_SHORT,
        operands: vec![Operand::Code(dispatcher)],
    };
    let set = Command {
        op: control::POPCTR,
        operands: vec![Operand::Register(Register(3))],
    };
    if let Some(entry) = bodies.list.first_mut() {
        entry.commands.splice(0..0, [push, set]);
    }
}

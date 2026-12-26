//! A module of functions becomes the code of a contract.
//!
//! Each function goes through three steps, and each step is a file:
//!
//! | Step                         | What it does                                 |
//! |------------------------------|----------------------------------------------|
//! | [`loops`](crate::loops)      | gives every loop one way in                  |
//! | [`place`](crate::place)      | puts values on the stack                     |
//! | [`shape`](crate::shape)      | puts blocks into pieces of code              |
//!
//! The order matters. A loop keeps a hidden value on the stack, so the loops
//! must be known before the values get their places.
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
    Body, BodyId, Code, Command, End, Method, Methods, Operand, Register, cell, context, control,
};

use crate::{
    command::{call_with, pushes_code},
    error::Error,
    graph::Graph,
    loops::prepare,
    module::Cells,
    place::{Callee, KEY_BITS, Placer, Subject, jump_by_table},
    shape::{Bodies, shape},
    stack::Moves,
};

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
    let mut bodies = Bodies::new(functions.len());
    let moves = Moves::new();
    let callees: Vec<Callee> = functions.iter().map(Callee::new).collect();
    for (place, function) in functions.iter().enumerate() {
        let id = FunctionId(place);
        let body = emit_function(id, function, &callees, &moves, &mut cells, &mut bodies)?;
        if let Some(own) = bodies.list.get_mut(place) {
            *own = body;
        }
    }
    if functions.iter().any(calls) && !functions.first().is_some_and(is_dispatcher) {
        set_dispatcher(&mut bodies);
    }
    Ok(Code {
        cells: cells.builder.into_cells(),
        bodies: bodies.list,
        entry: BodyId(0),
        methods: find_methods(functions)?,
    })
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
    let subject = Subject {
        id,
        blocks: &blocks,
        graph: &graph,
        callees,
    };
    let placed = Placer::new(&subject, moves, cells)?.place()?;
    let body = shape(&graph, &placed, bodies);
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

fn find_methods(functions: &[Function]) -> Result<Methods, Error> {
    let mut methods = BTreeMap::new();
    for (place, function) in functions.iter().enumerate() {
        let Some(number) = function.method else {
            continue;
        };
        let body = BodyId(place);
        if !NUMBERS.contains(&number.0) {
            let function = FunctionId(place);
            return Err(Error::WrongMethod { function });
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
    let mut insts = insts.filter(|inst| !pushes_code(inst));
    insts.any(|inst| {
        let reads = inst.op == control::PUSHCTR;
        inst.immediates.iter().any(|immediate| match immediate {
            Immediate::Function(_) => true,
            Immediate::Register(register) => reads && *register == Register(3),
            Immediate::Number(_) | Immediate::Slice(_) | Immediate::Cell(_) => false,
        })
    })
}

/// Whether the function does nothing before it goes to a method. Then a call
/// can go through it, for `c3` holds it from the start.
fn is_dispatcher(entry: &Function) -> bool {
    let [Block { body, exit, .. }, ..] = entry.blocks.as_slice() else {
        return false;
    };
    let Exit::Method { number, values, .. } = exit else {
        return false;
    };
    let params = entry.blocks.first().map(|block| &block.params);
    let is_whole = params.is_some_and(|params| {
        let given = values.iter().chain([number]);
        params.iter().eq(given)
    });
    is_whole && body.iter().all(|inst| inst.op == context::SETCP)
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

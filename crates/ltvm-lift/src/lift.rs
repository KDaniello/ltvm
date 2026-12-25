//! A contract taken apart into commands becomes a module of functions.
//!
//! A command speaks of places on the stack, an instruction of the IR speaks of
//! values. Lifting runs the commands over a stack of names and writes down
//! which value each of them takes and gives:
//!
//! ```text
//! command         stack after     instruction
//!                 v0 v1
//! sub             v2              v2 = sub v0, v1
//! pushint_4 1     v2 v3           v3 = pushint_4 1
//! add             v4              v4 = add v2, v3
//!                                 return v4
//! ```
//!
//! Code on the stack is not a value but a place to go, and `ifelse` with two
//! of them forks the block. Each way is followed to its end:
//!
//! ```text
//! command             stack after       block ends with
//!                     v0
//! pushcont A          v0 A
//! pushcont B          v0 A B
//! ifelse                                if v0 then b1() else b2()
//! ```
//!
//! The bytecode does not say how many values a function gets. It is lifted as
//! if it got none, and each time it takes more than there is, again with so
//! many more.
//!
//! Nothing here fails. Where the code is not understood, the block ends with
//! [`Exit::Unknown`](ltvm::Exit::Unknown), and all the other blocks stay.

use alloc::{collections::BTreeSet, vec::Vec};

use ltvm::{Block, BlockId, Coverage, Function, FunctionId, Module, Value};
use ltvm_asm::{Code, Methods};

use crate::{
    contract::{Contract, Halt, Lifted, Signature},
    conts::{Kind, Registers},
    draft::{Below, Draft, Reach, State},
    path::Path,
    stack::{Slot, Stack},
    tidy::tidy,
};

/// The function that every run of the contract starts with.
const ENTRY: FunctionId = FunctionId(0);
/// As deep as one command can reach, a few times over.
const PARAMS_MAX: usize = 1024;

/// Names the values of every function: first the code that every run starts
/// with, then the methods in the order of the table, then code that is only
/// used as a value.
#[must_use]
pub fn lift(code: &Code) -> Module {
    let coverage = match &code.methods {
        Methods::Absent => Coverage::Full,
        Methods::Found { unread, .. } if unread.is_empty() => Coverage::Full,
        Methods::Found { .. } | Methods::Unknown => Coverage::Partial,
    };
    let mut contract = Contract::new(code);
    loop {
        let mut next = ENTRY;
        // Lifting a function may add new ones.
        while next.0 < contract.sources.len() {
            lift_with_called(&mut contract, next);
            next.0 += 1;
        }
        // It is known better now what `c3` holds in the methods. That can turn
        // out only twice: to be some code, and to be unknown.
        if contract.has_assumed_right() {
            break;
        }
        contract.start_again();
    }
    let lifted = contract.lifted.into_values();
    Module {
        functions: lifted.map(|lifted| lifted.function).collect(),
        cells: contract.cells.finish(),
        coverage,
    }
}

/// Lifts a function and, before it, those that it calls.
fn lift_with_called(contract: &mut Contract<'_>, id: FunctionId) {
    let mut order: Vec<FunctionId> = [id].into();
    let mut waiting = BTreeSet::from([id]);
    while let Some(id) = order.last().copied() {
        if contract.lifted.contains_key(&id) {
            order.pop();
            waiting.remove(&id);
            continue;
        }
        match lift_function(contract, id) {
            Ok(lifted) => {
                contract.lifted.insert(id, lifted);
            }
            Err(called) if waiting.insert(called) => order.push(called),
            Err(called) => {
                contract.recursive.insert(called);
            }
        }
    }
}

/// Gives the function that must be lifted before this one, if there is one.
fn lift_function(contract: &mut Contract<'_>, id: FunctionId) -> Result<Lifted, FunctionId> {
    let source = contract.source(id);
    contract.start_function();
    let mut params = 0;
    loop {
        let mut draft = Draft::default();
        if params == PARAMS_MAX {
            draft.reach = Reach::Deepest;
        }
        match lift_blocks(contract, &mut draft, id, params) {
            Ok(blocks) => {
                let blocks = tidy(blocks);
                let signature = Signature::find(&blocks);
                return Ok(Lifted {
                    signature: signature.filter(|_| !draft.leaks),
                    function: Function {
                        method: source.method,
                        blocks,
                    },
                    changed: draft.changed,
                });
            }
            Err(Halt::Needs(called)) => return Err(called),
            Err(Halt::Lack(more)) => params = PARAMS_MAX.min(params + more),
            Err(Halt::Stop(_)) => unreachable!("a block ends where it is stopped"),
        }
    }
}

fn lift_blocks(
    contract: &mut Contract<'_>,
    draft: &mut Draft,
    id: FunctionId,
    params: usize,
) -> Result<Vec<Block>, Halt> {
    let state = first_state(contract, id, params);
    draft.target(state);
    let mut blocks = Vec::new();
    while let Some(state) = draft.state(BlockId(blocks.len())).cloned() {
        blocks.push(Path::new(contract, draft, state).block()?);
    }
    Ok(blocks)
}

fn first_state(contract: &mut Contract<'_>, id: FunctionId, params: usize) -> State {
    let source = contract.source(id);
    let start = Kind::Code {
        body: source.start,
        at: 0,
    };
    let c3 = if id == ENTRY {
        // The machine puts the whole contract there before it starts.
        contract.conts.plain(start)
    } else if source.method.is_some() {
        contract.assume_dispatcher()
    } else {
        contract.conts.plain(Kind::Unknown)
    };
    let kinds = [Kind::Return, Kind::ReturnAlt, Kind::Fail];
    let [c0, c1, c2] = kinds.map(|kind| contract.conts.plain(kind));
    State {
        at: contract.conts.plain(start),
        registers: Registers([c0, c1, c2, c3]),
        stack: Stack::new((0..params).map(|_| Slot::Value(Value(0))).collect()),
        kept: Vec::new(),
        below: Below::Caller,
    }
}

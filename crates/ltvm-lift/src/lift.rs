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
//! The same code can be reached from many places, for equal cells are one cell. It is
//! lifted once and is a function, and wherever the machine comes to it, that is a
//! call:
//!
//! ```text
//! callref C, mul, ifref C         v2 = callref v1, f5
//!                                 v3 = mul v0, v2
//! ```
//!
//! Code that cannot be called stands in each of the places: if it does not always
//! leave equally many values, or leaves other registers than it has found.
//!
//! Nothing here fails. Where the code is not understood, the block ends with
//! [`Exit::Unknown`](ltvm::Exit::Unknown), and all the other blocks stay.

use alloc::{collections::BTreeMap, vec::Vec};

use ltvm::{Below, Block, BlockId, Coverage, Draft, Function, FunctionId, Signature, Value};
use ltvm_asm::{BodyId, Code, Methods, Origins};

use crate::{
    contract::{Assumed, Contract, Halt, Lifted, guess},
    conts::{Kind, Registers},
    leg::Leg,
    map::Map,
    path::Path,
    sketch::{Reach, Sketch, State},
    stack::{Slot, Stack},
    tidy::tidy,
    unused::drop_unused,
};

/// The function that every run of the contract starts with.
pub(crate) const ENTRY: FunctionId = FunctionId(0);
/// As deep as one command can reach, a few times over.
const PARAMS_MAX: usize = 1024;

/// How many times a function that calls itself is lifted before it is given up.
const TRIES_MAX: usize = 6;

/// A function that is being lifted.
struct Waiting {
    id: FunctionId,
    /// Those that it calls and that were not looked at yet.
    called: Vec<FunctionId>,
    tries: usize,
}

impl Waiting {
    fn new(contract: &mut Contract<'_>, id: FunctionId) -> Self {
        Self {
            id,
            called: contract.called_by(id),
            tries: 0,
        }
    }

    /// Tells what to assume next, if the function is not what was assumed of it.
    /// Nothing known is always right to assume, for then no call relies on it.
    /// That is where it ends after too many tries.
    fn next_guess(&mut self, contract: &Contract<'_>, lifted: &Lifted) -> Option<Assumed> {
        let assumed = contract.assumed_of.get(&self.id)?;
        let is_true = assumed.signature.is_some()
            && lifted.signature == assumed.signature
            && lifted.changed == assumed.changed;
        let is_guessed = lifted.guess.is_some() && self.tries < TRIES_MAX;
        self.tries += 1;
        if is_guessed && !is_true {
            return Some(Assumed {
                signature: lifted.guess,
                changed: lifted.changed.clone(),
            });
        }
        (!is_true && assumed.signature.is_some()).then(Assumed::default)
    }
}

/// Names the values of every function: first the code that every run starts
/// with, then the methods in the order of the table, then code that is reached from
/// several places or is only used as a value.
#[must_use]
pub fn lift(code: &Code) -> Draft {
    let (draft, ..) = lift_code(code);
    draft
}

/// The same, and what every command has become. The map is only good for this
/// draft, checked but not changed.
#[must_use]
pub fn lift_with_map(code: &Code, origins: &Origins) -> (Draft, Map) {
    let (draft, functions, dispatcher) = lift_code(code);
    let map = Map::new(&draft, functions, &dispatcher, origins);
    (draft, map)
}

/// The draft, the legs of its functions and the commands that find a method.
fn lift_code(code: &Code) -> (Draft, Vec<Vec<Leg>>, Vec<(BodyId, usize)>) {
    let coverage = match &code.methods {
        Methods::Absent => Coverage::Full,
        Methods::Found { unread, .. } if unread.is_empty() => Coverage::Full,
        Methods::Found { .. } | Methods::Unknown => Coverage::Partial,
    };
    let mut contract = Contract::new(code);
    loop {
        // Lifting a function may add new ones, and may forget some that relied on
        // a wrong guess.
        while contract.lifted.len() < contract.sources.len() {
            for next in (0..contract.sources.len()).map(FunctionId) {
                if !contract.lifted.contains_key(&next) {
                    lift_with_called(&mut contract, next);
                }
            }
        }
        // It is known better now what `c3` holds in the methods. That can turn
        // out only twice: to be some code, and to be unknown.
        if contract.has_assumed_right() {
            break;
        }
        contract.start_again();
    }
    let dispatcher = contract.dispatcher();
    let lifted = contract.lifted.into_values();
    let (functions, legs): (Vec<_>, Vec<_>) =
        lifted.map(|lifted| (lifted.function, lifted.legs)).unzip();
    let (functions, kept) = drop_unused(functions);
    let mut legs: BTreeMap<FunctionId, Vec<Leg>> = (0..).map(FunctionId).zip(legs).collect();
    let kept = kept.iter().filter_map(|id| legs.remove(id)).collect();
    let draft = Draft {
        functions,
        cells: contract.cells.finish(),
        coverage,
    };
    (draft, kept, dispatcher)
}

/// Lifts a function and, before it, those that it calls.
///
/// A function that calls itself is lifted several times. First nothing is known
/// of the call, and the ways without it tell how many values the function takes
/// and gives. Then this is assumed of the call too. If the function turns out
/// to be what was assumed, it is so for every depth of calls: the deepest one
/// makes no more of them, and each of the others only relies on a deeper one.
fn lift_with_called(contract: &mut Contract<'_>, id: FunctionId) {
    let mut order: Vec<Waiting> = [Waiting::new(contract, id)].into();
    while let Some(Waiting { id, called, .. }) = order.last_mut() {
        let id = *id;
        if contract.lifted.contains_key(&id) {
            order.pop();
            continue;
        }
        if let Some(called) = called.pop() {
            let is_waiting = order.iter().any(|waiting| waiting.id == called);
            if !is_waiting && !contract.lifted.contains_key(&called) {
                order.push(Waiting::new(contract, called));
            }
            continue;
        }
        match lift_function(contract, id) {
            Ok(lifted) => {
                let waiting = order.last_mut().expect("the function is there");
                let Some(next) = waiting.next_guess(contract, &lifted) else {
                    contract.lifted.insert(id, lifted);
                    continue;
                };
                // All that relied on the old guess is lifted again.
                contract
                    .lifted
                    .retain(|_, lifted| !lifted.relies_on.contains(&id));
                let is_waiting = |id: &FunctionId| order.iter().any(|waiting| waiting.id == *id);
                contract.assumed_of.retain(|id, _| is_waiting(id));
                contract.assumed_of.insert(id, next);
            }
            Err(called) if order.iter().any(|waiting| waiting.id == called) => {
                contract.assumed_of.insert(called, Assumed::default());
            }
            Err(called) => order.push(Waiting::new(contract, called)),
        }
    }
}

/// Gives the function that must be lifted before this one, if there is one.
fn lift_function(contract: &mut Contract<'_>, id: FunctionId) -> Result<Lifted, FunctionId> {
    let source = contract.source(id);
    contract.start_function(id);
    let mut params = 0;
    loop {
        let mut sketch = Sketch::default();
        if params == PARAMS_MAX {
            sketch.reach = Reach::Deepest;
        }
        match lift_blocks(contract, &mut sketch, id, params) {
            Ok((blocks, mut legs)) => {
                let blocks = tidy(blocks, &mut legs);
                let is_kept = |_: &Signature| !sketch.leaks;
                return Ok(Lifted {
                    signature: Signature::find(&blocks).filter(is_kept),
                    guess: guess(&blocks).filter(is_kept),
                    function: Function {
                        method: source.method,
                        blocks,
                    },
                    legs,
                    changed: sketch.changed,
                    relies_on: contract.relies_on.clone(),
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
    sketch: &mut Sketch,
    id: FunctionId,
    params: usize,
) -> Result<(Vec<Block>, Vec<Leg>), Halt> {
    let state = first_state(contract, id, params);
    sketch.target(state);
    let (mut blocks, mut legs) = (Vec::new(), Vec::new());
    while let Some(state) = sketch.state(BlockId(blocks.len())).cloned() {
        let (block, commands) = Path::new(contract, sketch, state).block()?;
        legs.push(Leg::new(&block, commands));
        blocks.push(block);
    }
    Ok((blocks, legs))
}

fn first_state(contract: &mut Contract<'_>, id: FunctionId, params: usize) -> State {
    let source = contract.source(id);
    let c3 = if id == ENTRY {
        // The machine puts the whole contract there before it starts.
        source.at
    } else if source.knows_methods {
        contract.assume_dispatcher()
    } else {
        contract.conts.plain(Kind::Unknown)
    };
    let kinds = [Kind::ReturnAlt, Kind::Fail];
    let [c1, c2] = kinds.map(|kind| contract.conts.plain(kind));
    State {
        at: source.at,
        registers: Registers([source.back, c1, c2, c3]),
        stack: Stack::new((0..params).map(|_| Slot::Value(Value(0))).collect()),
        kept: Vec::new(),
        below: Below::Caller,
    }
}

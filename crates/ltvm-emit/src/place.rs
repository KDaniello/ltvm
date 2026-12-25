//! Values to places: every block gets the commands that keep its values on the
//! stack.
//!
//! A block is written from its first instruction to its last with the stack
//! at hand. Before an instruction its arguments are brought to the top: moved
//! if nobody needs them later, copied if somebody does.
//!
//! ```text
//! v2 = leq v1, v0     push2 s0 s1, leq      v0 v1 v2    both are needed below
//! throwifnot v2, 100  throwifnot 100        v0 v1       v2 is on top already
//! v3 = sub v0, v1     sub                   v3          and so are these
//! ```
//!
//! Where several ways meet, all of them must leave the stack in one order. The
//! first way that is written chooses it.
//!
//! # Hidden values
//!
//! A loop of the machine takes `c0`, the return of the function, for itself.
//! So the function keeps the old `c0` on the stack while it is in a loop, and
//! puts it back on every way out. A handler of errors takes `c2` in the same
//! way. Such a value has a name here like any other, and nobody sees it
//! outside of this file.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{
    Block, BlockId, ErrorCode, Exit, Function, FunctionId, Immediate, Inst, Made, MethodId, Target,
    Value,
};
use ltvm_asm::{
    Command, Data, Op, Operand, arithmetic, cell, control, dictionary, stack as moves_of,
};

use crate::{
    command::{bare, call_with, give, numbered, push_number, registered},
    error::Error,
    graph::Graph,
    live::Live,
    module::Cells,
    stack::{Moves, Stack, TooDeep},
};

/// How long the keys of the method table are. The compilers write no others.
pub(crate) const KEY_BITS: usize = 19;

/// A step of the code that is written.
#[derive(Clone, Debug)]
pub(crate) enum Step {
    Command(Command),
    /// Pushes code that is not written yet.
    Push(Code),
}

/// Code by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Code {
    Block(BlockId),
    Function(FunctionId),
    Nothing,
}

/// The way from a block to another one: what is done on it, and where it leads.
#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub(crate) steps: Vec<Step>,
    pub(crate) to: BlockId,
}

/// How the code of a block ends.
#[derive(Clone, Debug)]
pub(crate) enum Leave {
    Return,
    /// The last command does not go on.
    Never,
    Goto(Edge),
    /// Takes a number from the top.
    Fork {
        yes: Edge,
        no: Edge,
    },
}

pub(crate) struct Placed {
    pub(crate) steps: Vec<Step>,
    pub(crate) leave: Leave,
}

/// What is known of a function while its blocks are written.
pub(crate) struct Placer<'a> {
    id: FunctionId,
    blocks: &'a [Block],
    graph: &'a Graph,
    live: Live,
    moves: &'a Moves,
    cells: &'a mut Cells,
    /// The method number of each function that can be called.
    callees: &'a [Callee],
    /// How the stack looks where a block starts.
    layouts: BTreeMap<BlockId, Vec<Value>>,
    /// The old `c0` of each loop.
    returns: BTreeMap<BlockId, Value>,
    /// The old `c2` of each handler, by the block of the handler and what it is
    /// given.
    handlers: Vec<(Target, Value)>,
    next_name: u32,
    /// What a `repeat` has left of a count, and so is surely a right one.
    checked: BTreeSet<Value>,
}

/// The stack inside one block.
struct Path {
    block: BlockId,
    stack: Stack,
    steps: Vec<Step>,
}

/// What one block needs to know of a function.
/// What a caller must know of a function.
pub(crate) struct Callee {
    number: Option<i32>,
    /// Whether nothing but the results may be left on the stack after it.
    empties: bool,
}

pub(crate) struct Subject<'a> {
    pub(crate) id: FunctionId,
    pub(crate) blocks: &'a [Block],
    pub(crate) graph: &'a Graph,
    pub(crate) callees: &'a [Callee],
}

impl Callee {
    pub(crate) fn new(function: &Function) -> Self {
        let mut exits = function.blocks.iter().map(|block| &block.exit);
        Self {
            number: function.method.map(|MethodId(number)| number),
            empties: exits.any(|exit| matches!(exit, Exit::ReturnOnly(_))),
        }
    }
}

impl<'a> Placer<'a> {
    pub(crate) fn new(
        subject: &Subject<'a>,
        moves: &'a Moves,
        cells: &'a mut Cells,
    ) -> Result<Self, Error> {
        let Subject {
            id,
            blocks,
            graph,
            callees,
        } = *subject;
        let made = blocks.iter().flat_map(Block::makes);
        let mut placer = Self {
            id,
            blocks,
            graph,
            live: Live::new(blocks, graph),
            moves,
            cells,
            callees,
            layouts: BTreeMap::new(),
            returns: BTreeMap::new(),
            handlers: Vec::new(),
            next_name: made.map(|value| value.0 + 1).max().unwrap_or(0),
            checked: find_checked(blocks, graph),
        };
        placer.hide_registers()?;
        Ok(placer)
    }

    fn block(&self, id: BlockId) -> &'a Block {
        let blocks = self.blocks;
        blocks.get(id.0).expect("a way leads to a block")
    }

    fn new_name(&mut self) -> Value {
        let value = Value(self.next_name);
        self.next_name += 1;
        value
    }

    /// Names the registers that loops and handlers keep, and keeps them alive
    /// all over their blocks.
    fn hide_registers(&mut self) -> Result<(), Error> {
        for (first, body) in &self.graph.loops {
            let value = Value(self.next_name);
            self.next_name += 1;
            self.returns.insert(*first, value);
            for id in body {
                self.live.keep(*id, value);
            }
        }
        for id in &self.graph.order {
            for target in self.handlers_of(*id)? {
                let known = self.handlers.iter().find(|(own, _)| *own == target);
                let value = known.map_or_else(|| Value(self.next_name), |(_, value)| *value);
                if value.0 == self.next_name {
                    self.next_name += 1;
                    self.handlers.push((target, value));
                }
                self.live.keep(*id, value);
            }
        }
        Ok(())
    }

    /// The handlers around a block, from the outer one in. An error in a handler
    /// goes to the handler of its own block.
    fn handlers_of(&self, id: BlockId) -> Result<Vec<Target>, Error> {
        let mut found: Vec<Target> = Vec::new();
        let mut next = self.block(id).handler.as_ref();
        while let Some(target) = next {
            let is_loop = found.iter().any(|known| known.block == target.block);
            if is_loop
                || self
                    .graph
                    .loops
                    .get(&target.block)
                    .is_some_and(|body| body.contains(&id))
            {
                return Err(Error::EndlessHandler { function: self.id });
            }
            found.push(target.clone());
            next = self.block(target.block).handler.as_ref();
        }
        found.reverse();
        Ok(found)
    }

    /// Writes the blocks in their order, so that every way is written after the
    /// block it starts in.
    pub(crate) fn place(mut self) -> Result<BTreeMap<BlockId, Placed>, Error> {
        let first = self.block(BlockId(0));
        self.layouts.insert(BlockId(0), first.params.clone());
        let mut placed = BTreeMap::new();
        for id in &self.graph.order {
            placed.insert(*id, self.place_block(*id)?);
        }
        Ok(placed)
    }

    fn place_block(&mut self, id: BlockId) -> Result<Placed, Error> {
        let block = self.block(id);
        let layout = self.layouts.get(&id).cloned();
        let slots = layout.expect("a way to the block is written before it");
        let mut path = Path {
            block: id,
            stack: Stack { slots },
            steps: Vec::new(),
        };
        // What is read after the last instruction.
        let mut later: BTreeSet<Value> = block.exit.reads().into_iter().collect();
        later.extend(self.hidden_in(id)?);
        for way in block.ways() {
            later.extend(self.live.before(way.target.block));
            later.extend(&way.target.args);
        }
        let mut reads: BTreeMap<Value, usize> = BTreeMap::new();
        for value in block.body.iter().flat_map(|inst| &inst.args) {
            *reads.entry(*value).or_default() += 1;
        }
        for inst in &block.body {
            for value in &inst.args {
                *reads.entry(*value).or_default() -= 1;
            }
            let is_needed = |value: Value| {
                later.contains(&value) || reads.get(&value).is_some_and(|left| *left > 0)
            };
            self.bring(&mut path, &inst.args, is_needed)?;
            self.write_inst(&mut path, inst)?;
            path.stack.slots.extend(&inst.results);
            let clean = path.stack.clean(is_needed);
            path.steps.extend(clean.into_iter().map(Step::Command));
        }
        let leave = self.leave(&mut path, &block.exit)?;
        let steps = path.steps;
        Ok(Placed { steps, leave })
    }

    /// The registers that the loops and the handlers around a block have kept.
    /// Any way out may need them.
    fn hidden_in(&self, id: BlockId) -> Result<Vec<Value>, Error> {
        let loops = self.graph.loops_of(id);
        let returns = loops.iter().filter_map(|first| self.returns.get(first));
        let handlers = self.handlers_of(id)?;
        let handlers = handlers.iter().map(|target| self.old_handler(target));
        Ok(returns.copied().chain(handlers).collect())
    }

    fn bring(
        &self,
        path: &mut Path,
        args: &[Value],
        is_kept: impl Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let commands = path.stack.bring(self.moves, args, is_kept);
        self.write(path, commands)
    }

    fn arrange(&self, path: &mut Path, wanted: &[Value]) -> Result<(), Error> {
        let commands = path.stack.arrange(self.moves, wanted);
        self.write(path, commands)
    }

    fn write(&self, path: &mut Path, commands: Result<Vec<Command>, TooDeep>) -> Result<(), Error> {
        let commands = commands.map_err(|TooDeep| Error::StackTooDeep { function: self.id })?;
        path.steps.extend(commands.into_iter().map(Step::Command));
        Ok(())
    }

    /// The instruction itself. Its arguments are on top, and are gone after it.
    fn write_inst(&mut self, path: &mut Path, inst: &Inst) -> Result<(), Error> {
        let left = path.stack.slots.len() - inst.args.len();
        path.stack.slots.truncate(left);
        let step = match inst.immediates.as_slice() {
            [Immediate::Function(id)] if inst.op == cell::PUSHCONT => {
                Step::Push(Code::Function(*id))
            }
            [Immediate::Function(id)] => {
                let calls = self.call(*id, inst)?;
                path.steps.extend(calls.into_iter().map(Step::Command));
                return Ok(());
            }
            immediates => {
                let operands = immediates.iter().map(|part| self.operand(part));
                let operands: Option<Vec<Operand>> = operands.collect();
                Step::Command(Command {
                    op: inst.op,
                    operands: operands.ok_or(Error::WrongInst { op: inst.op })?,
                })
            }
        };
        path.steps.push(step);
        Ok(())
    }

    /// A number that is too great for `calldict`, or negative, goes to `c3` over
    /// the stack.
    fn call(&self, id: FunctionId, inst: &Inst) -> Result<Vec<Command>, Error> {
        let callee = self.callees.get(id.0);
        let callee = callee.filter(|callee| callee.number.is_some());
        let callee = callee.ok_or(Error::WrongCall { function: id })?;
        let number = callee.number.unwrap_or_default();
        let is_short = (0..=0x3FFF).contains(&number);
        let find = match number {
            0..=0xFF if !callee.empties => return Ok(vec![numbered(control::CALLDICT, number)]),
            _ if is_short && !callee.empties => {
                return Ok(vec![numbered(control::CALLDICT_LONG, number)]);
            }
            _ if is_short => vec![numbered(control::PREPAREDICT, number)],
            _ => vec![push_number(number), registered(control::PUSHCTR, 3)],
        };
        let call = if callee.empties {
            // The method finds its number above its values.
            let calls = call_with(inst.args.len() + 1, Some(inst.results.len()));
            calls.ok_or(Error::StackTooDeep { function: self.id })?
        } else {
            vec![bare(control::EXECUTE)]
        };
        Ok(find.into_iter().chain(call).collect())
    }

    fn operand(&self, immediate: &Immediate) -> Option<Operand> {
        match immediate {
            Immediate::Number(number) => Some(Operand::Number(*number)),
            Immediate::Register(register) => Some(Operand::Register(*register)),
            Immediate::Slice(data) => {
                let refs = data.refs.iter().map(|id| self.cells.find(*id));
                Some(Operand::Slice(Data {
                    bits: data.bits.clone(),
                    refs: refs.collect::<Option<_>>()?,
                }))
            }
            Immediate::Cell(id) => Some(Operand::Cell(self.cells.find(*id)?)),
            Immediate::Function(_) => None,
        }
    }

    fn leave(&mut self, path: &mut Path, exit: &Exit) -> Result<Leave, Error> {
        match exit {
            Exit::Return(values) | Exit::ReturnOnly(values) => {
                self.leave_all(path, values)?;
                Ok(Leave::Return)
            }
            Exit::ReturnAlt(values) => {
                self.leave_all(path, values)?;
                path.steps.push(plain(control::RETALT));
                Ok(Leave::Never)
            }
            Exit::Throw { code, arg } => self.throw(path, *code, *arg),
            Exit::Unreachable => Ok(Leave::Never),
            Exit::Jump(target) => Ok(Leave::Goto(self.edge(path, target, &[])?)),
            Exit::Branch { condition, yes, no } => self.fork(path, *condition, yes, no),
            Exit::Repeat {
                count,
                again,
                after,
            } => self.repeat(path, *count, again, after),
            Exit::Either { inst, yes, no } => self.either(path, inst, yes, no),
            Exit::Method {
                number,
                values,
                missing,
            } => self.enter_method(path, *number, values, missing),
            Exit::Run { code, values, then } => {
                let wanted: Vec<Value> = values.iter().copied().chain([*code]).collect();
                self.leave_all(path, &wanted)?;
                if let Some(then) = then {
                    path.steps.push(plain(control::EXECUTE));
                    path.steps.push(Step::Push(Code::Function(*then)));
                }
                path.steps.push(plain(control::JMPX));
                Ok(Leave::Never)
            }
            Exit::Unknown { .. } => Err(Error::UnknownCode {
                function: self.id,
                block: path.block,
            }),
        }
    }

    fn fork(
        &mut self,
        path: &mut Path,
        condition: Value,
        yes: &Target,
        no: &Target,
    ) -> Result<Leave, Error> {
        let later = self.needed_on(path.block, &[yes, no])?;
        self.bring(path, &[condition], |value| later.contains(&value))?;
        path.stack.slots.pop();
        let yes = self.edge(path, yes, &[])?;
        let no = self.edge(path, no, &[])?;
        Ok(Leave::Fork { yes, no })
    }

    /// Each way finds the values that the instruction leaves on it. The flag
    /// above them is taken by the fork.
    fn either(
        &mut self,
        path: &mut Path,
        inst: &Inst,
        yes: &Target,
        no: &Target,
    ) -> Result<Leave, Error> {
        let later = self.needed_on(path.block, &[yes, no])?;
        self.bring(path, &inst.args, |value| later.contains(&value))?;
        self.write_inst(path, inst)?;
        let mut edge = |target: &Target| {
            let count = self.block(target.block).params.len() - target.args.len();
            let made: Vec<Value> = (0..count).map(|_| self.new_name()).collect();
            let mut way = path.fork();
            way.stack.slots.extend(&made);
            self.edge(&way, target, &made)
        };
        let (yes, no) = (edge(yes)?, edge(no)?);
        Ok(Leave::Fork { yes, no })
    }

    /// Everything that the ways need from the block.
    fn needed_on(&self, id: BlockId, targets: &[&Target]) -> Result<BTreeSet<Value>, Error> {
        let mut needed: BTreeSet<Value> = self.hidden_in(id)?.into_iter().collect();
        for target in targets {
            needed.extend(self.live.before(target.block));
            needed.extend(&target.args);
        }
        Ok(needed)
    }

    fn throw(
        &mut self,
        path: &mut Path,
        code: ErrorCode,
        arg: Option<Value>,
    ) -> Result<Leave, Error> {
        let args: Vec<Value> = match code {
            ErrorCode::Known(_) => arg.into_iter().collect(),
            ErrorCode::Value(value) => arg.into_iter().chain([value]).collect(),
        };
        // The stack is emptied, so it does not matter what is lost here.
        self.bring(path, &args, |_| false)?;
        let step = match (code, arg) {
            (ErrorCode::Known(code), None) => with_number(control::THROW, i64::from(code.0)),
            (ErrorCode::Known(code), Some(_)) => with_number(control::THROWARG, i64::from(code.0)),
            (ErrorCode::Value(_), None) => plain(control::THROWANY),
            (ErrorCode::Value(_), Some(_)) => plain(control::THROWARGANY),
        };
        path.steps.push(step);
        Ok(Leave::Never)
    }

    /// Puts back the registers of all loops and handlers, and leaves only the
    /// values on the stack.
    fn leave_all(&mut self, path: &mut Path, values: &[Value]) -> Result<(), Error> {
        let loops = self.graph.loops_of(path.block);
        let handlers = self.handlers_of(path.block)?;
        self.put_back(path, loops.first().copied(), handlers.first(), |value| {
            values.contains(&value)
        })?;
        self.arrange(path, values)
    }

    /// Puts back the registers that the outermost loop and handler on a way out
    /// have kept.
    fn put_back(
        &mut self,
        path: &mut Path,
        left_loop: Option<BlockId>,
        left_handler: Option<&Target>,
        is_needed: impl Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let old_c0 = left_loop.and_then(|first| self.returns.get(&first).copied());
        let old_c2 = left_handler.map(|target| self.old_handler(target));
        for (register, value) in [(0, old_c0), (2, old_c2)] {
            let Some(value) = value else { continue };
            self.bring(path, &[value], |other| {
                if other == value {
                    return false;
                }
                is_needed(other) || Some(other) == old_c2
            })?;
            path.steps.push(with_register(control::POPCTR, register));
            path.stack.slots.pop();
        }
        Ok(())
    }

    fn old_handler(&self, target: &Target) -> Value {
        let known = self.handlers.iter().find(|(own, _)| own == target);
        known.expect("every handler has its name").1
    }

    /// The way to another block. `made` are the values that the exit has just
    /// put on top for the parameters that the target does not name.
    fn edge(&mut self, path: &Path, target: &Target, made: &[Value]) -> Result<Edge, Error> {
        let mut way = path.fork();
        let to = target.block;
        let args = self.args_of(target, made);
        let live = self.live.before(to);
        let hidden = self.hidden_in(path.block)?;
        let is_needed = |value: Value| {
            live.contains(&value) || args.contains(&value) || hidden.contains(&value)
        };

        let (from_loops, to_loops) = (self.graph.loops_of(path.block), self.graph.loops_of(to));
        let from_handlers = self.handlers_of(path.block)?;
        let to_handlers = self.handlers_of(to)?;
        let around: Vec<BlockId> = from_loops
            .iter()
            .copied()
            .filter(|first| to_loops.contains(first))
            .collect();
        let left_loop = from_loops.iter().find(|first| !to_loops.contains(first));
        let left_handler = from_handlers
            .iter()
            .find(|target| !to_handlers.contains(target));
        self.put_back(&mut way, left_loop.copied(), left_handler, is_needed)?;

        for first in to_loops.iter().filter(|first| !from_loops.contains(first)) {
            way.steps.push(with_register(control::PUSHCTR, 0));
            let old_c0 = self.returns.get(first).copied();
            way.stack.slots.extend(old_c0);
        }
        for handler in to_handlers
            .iter()
            .filter(|target| !from_handlers.contains(target))
        {
            self.set_handler(&mut way, handler, &around)?;
        }
        self.meet(&mut way, to, &args)?;
        let steps = way.steps;
        Ok(Edge { steps, to })
    }

    /// A value for each parameter of the target.
    fn args_of(&self, target: &Target, made: &[Value]) -> Vec<Value> {
        let params = self.block(target.block).params.len();
        let is_counted = self.graph.counted.contains(&target.block);
        let (first, last) = if is_counted && target.args.len() < params {
            (made, target.args.as_slice())
        } else {
            (target.args.as_slice(), made)
        };
        first.iter().chain(last).copied().collect()
    }

    /// Puts a handler into `c2`. It is code with all that it reads written into
    /// it, for the stack is empty when it runs, and with the registers as they
    /// are now.
    fn set_handler(
        &mut self,
        way: &mut Path,
        handler: &Target,
        around: &[BlockId],
    ) -> Result<(), Error> {
        let live: Vec<Value> = self.live.before(handler.block).into_iter().collect();
        let taken: Vec<Value> = live.iter().chain(&handler.args).copied().collect();
        self.bring(way, &taken, |_| true)?;
        let base = way.stack.slots.len() - taken.len();
        way.steps.push(Step::Push(Code::Block(handler.block)));
        if !taken.is_empty() {
            let gives = give(taken.len()).ok_or(Error::StackTooDeep { function: self.id })?;
            way.steps.extend(gives.into_iter().map(Step::Command));
        }
        way.stack.slots.truncate(base);
        self.write_registers(way, handler, around)?;
        let params = self.block(handler.block).params.iter().copied();
        let layout: Vec<Value> = live.into_iter().chain(params).collect();
        self.layouts.insert(handler.block, layout);
        Ok(())
    }

    /// Writes `c0` and `c2` into the code of a handler, which is on top, and puts
    /// it into `c2`. The old `c2` stays on the stack.
    fn write_registers(
        &mut self,
        way: &mut Path,
        handler: &Target,
        around: &[BlockId],
    ) -> Result<(), Error> {
        // If the handler is outside of a loop, it must return as before the loop.
        let handler_loops = self.graph.loops_of(handler.block);
        let left = around.iter().find(|first| !handler_loops.contains(first));
        if let Some(old_c0) = left.and_then(|first| self.returns.get(first).copied()) {
            let code = self.new_name();
            way.stack.slots.push(code);
            self.bring(way, &[old_c0, code], |value| value != code)?;
            way.stack.slots.truncate(way.stack.slots.len() - 2);
        } else {
            way.steps.push(with_register(control::PUSHCTR, 0));
            way.steps.push(plain(moves_of::SWAP));
        }
        way.steps.extend([
            with_register(control::SETCONTCTR, 0),
            with_register(control::PUSHCTR, 2),
            plain(moves_of::TUCK),
            plain(moves_of::SWAP),
            with_register(control::SETCONTCTR, 2),
            with_register(control::POPCTR, 2),
        ]);
        way.stack.slots.push(self.old_handler(handler));
        Ok(())
    }

    /// Leaves the stack as the block expects it, or tells the block how it is.
    fn meet(&mut self, way: &mut Path, to: BlockId, args: &[Value]) -> Result<(), Error> {
        let block = self.block(to);
        if let Some(layout) = self.layouts.get(&to) {
            let arg_of = |name: &Value| {
                let place = block.params.iter().position(|param| param == name);
                place.and_then(|place| args.get(place)).copied()
            };
            let wanted = layout.iter().map(|name| arg_of(name).unwrap_or(*name));
            let wanted: Vec<Value> = wanted.collect();
            return self.arrange(way, &wanted);
        }
        let mut layout = self.first_layout(way, to, args);
        let old_c0 = self.returns.get(&to);
        if let Some(place) = layout.iter().position(|(name, _)| Some(name) == old_c0) {
            // The deepest place is the best one for what is read only on the way
            // out. The value that was there takes the place of it.
            layout.swap(0, place);
        }
        let (names, wanted): (Vec<Value>, Vec<Value>) = layout.into_iter().unzip();
        self.arrange(way, &wanted)?;
        self.layouts.insert(to, names);
        Ok(())
    }

    /// The values in the order in which they lie now, each with the name by
    /// which the block knows it.
    fn first_layout(&self, way: &Path, to: BlockId, args: &[Value]) -> Vec<(Value, Value)> {
        let live = self.live.before(to);
        // If no other way leads there, what is not needed is dropped later.
        let is_only = self.graph.is_reached_once(to);
        let params = self.block(to).params.iter().copied();
        let mut left: Vec<(Value, Value)> = params.zip(args.iter().copied()).collect();
        let mut seen = BTreeSet::new();
        let mut layout = Vec::new();
        for slot in &way.stack.slots {
            if live.contains(slot) && seen.insert(*slot) {
                layout.push((*slot, *slot));
            } else if let Some(place) = left.iter().position(|(_, arg)| arg == slot) {
                layout.push(left.remove(place));
            } else if is_only {
                layout.push((*slot, *slot));
            }
        }
        layout.extend(left);
        layout
    }

    /// The count is checked as `REPEAT` checks it, and compared with zero.
    fn repeat(
        &mut self,
        path: &mut Path,
        count: Value,
        again: &Target,
        after: &Target,
    ) -> Result<Leave, Error> {
        let later = self.needed_on(path.block, &[again, after])?;
        self.bring(path, &[count], |value| later.contains(&value))?;
        path.stack.slots.pop();
        path.steps.push(plain(moves_of::DUP));
        path.steps.push(with_number(arithmetic::GTINT, 0));
        let is_checked = self.checked.contains(&count);
        // An empty loop fails on a wrong count, and does nothing on a right one.
        let check = [Step::Push(Code::Nothing), plain(control::REPEAT)];
        let left = self.new_name();
        let no = self.edge(path, after, &[])?;
        path.stack.slots.push(left);
        let yes = self.edge(path, again, &[left])?;
        // For the empty loop not to turn, it gets the count upside down: `-n-1`
        // is below zero, and takes 32 bits when `n` does.
        let copy = [plain(moves_of::DUP), plain(arithmetic::NOT)];
        let copy = copy.into_iter().chain(check.clone());
        let next = [plain(arithmetic::DEC)];
        let first = copy.filter(|_| !is_checked).chain(next);
        let yes = before(first, yes);
        let no = if is_checked {
            before([plain(moves_of::DROP)], no)
        } else {
            before(check, no)
        };
        Ok(Leave::Fork { yes, no })
    }

    /// The jump by the method table. The number is on top, and is put back if
    /// there is no such method.
    fn enter_method(
        &mut self,
        path: &mut Path,
        number: Value,
        values: &[Value],
        missing: &Target,
    ) -> Result<Leave, Error> {
        let is_plain =
            self.graph.loops_of(path.block).is_empty() && self.handlers_of(path.block)?.is_empty();
        if !is_plain {
            return Err(Error::WrongEntry { function: self.id });
        }
        let wanted: Vec<Value> = values.iter().copied().chain([number]).collect();
        self.arrange(path, &wanted)?;
        path.steps.extend(jump_by_table().map(Step::Command));
        Ok(Leave::Goto(self.edge(path, missing, &[])?))
    }
}

impl Path {
    /// The same stack for a way of its own.
    fn fork(&self) -> Self {
        Self {
            block: self.block,
            stack: self.stack.clone(),
            steps: Vec::new(),
        }
    }
}

/// Does some steps before those of a way.
fn before(steps: impl IntoIterator<Item = Step>, way: Edge) -> Edge {
    Edge {
        steps: steps.into_iter().chain(way.steps).collect(),
        to: way.to,
    }
}

/// The first parameters of blocks that get there nothing but what a `repeat` has
/// left, maybe through other blocks.
fn find_checked(blocks: &[Block], graph: &Graph) -> BTreeSet<Value> {
    let mut found = BTreeSet::new();
    if graph.counted.is_empty() {
        return found;
    }
    // What the first parameter gets on each way. None if a `repeat` makes it.
    let mut firsts: BTreeMap<BlockId, Vec<Option<Value>>> = BTreeMap::new();
    for way in blocks.iter().flat_map(Block::ways) {
        let args = way.target.args.first().copied();
        let first = args.filter(|_| way.made != Made::First);
        firsts.entry(way.target.block).or_default().push(first);
    }
    let mut is_changed = true;
    while is_changed {
        is_changed = false;
        for (id, firsts) in &firsts {
            let is_reached = graph.counted.contains(id) || firsts.iter().all(Option::is_some);
            let is_right = firsts
                .iter()
                .all(|first| first.is_none_or(|first| found.contains(&first)));
            if is_reached
                && is_right
                && let Some(param) = blocks.get(id.0).and_then(|block| block.params.first())
            {
                is_changed |= found.insert(*param);
            }
        }
    }
    found
}

pub(crate) fn jump_by_table() -> [Command; 2] {
    let length = i64::try_from(KEY_BITS).expect("19 is small");
    [
        Command {
            op: dictionary::DICTPUSHCONST,
            operands: vec![Operand::Methods, Operand::Number(length.into())],
        },
        Command {
            op: dictionary::DICTIGETJMPZ,
            operands: vec![],
        },
    ]
}

pub(crate) fn plain(op: Op) -> Step {
    Step::Command(bare(op))
}

fn with_number(op: Op, number: i64) -> Step {
    let operands = vec![Operand::Number(number.into())];
    Step::Command(Command { op, operands })
}

pub(crate) fn with_register(op: Op, register: u8) -> Step {
    Step::Command(registered(op, register))
}

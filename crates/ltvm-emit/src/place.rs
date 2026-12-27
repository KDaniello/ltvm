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
//! Where several ways meet, all of them must leave the stack in one order. At
//! first the way that is written first chooses it. Then it is known how the stack
//! comes there by each of them, and the function is written once more with the
//! order that suits them all. A turn of a loop has the most to say.
//!
//! # Hidden values
//!
//! A loop of the machine takes `c0`, the return of the function, for itself, and
//! puts it back only where it ends by itself. If there are other ways out, the
//! function keeps the old `c0` on the stack and puts it back on each of them. A
//! handler of errors takes `c2` in the same way. Such a value has a name here like
//! any other, and nobody sees it outside of this file.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use core::cmp::Reverse;

use ltvm::{
    Below, Block, BlockId, ErrorCode, Exit, Function, FunctionId, Immediate, Inst, Made, MethodId,
    Signature, Target, Value,
};
use ltvm_asm::{
    Command, Data, Op, Operand, arithmetic, control, dictionary, stack as moves_of, tuple,
};

use crate::{
    command::{
        GAS_PER_COMMAND, bare, call_with, gas_of, give, mirrored, numbered, push_number,
        pushes_code, registered,
    },
    error::Error,
    graph::Graph,
    late::Late,
    live::Live,
    module::Cells,
    native::{Native, Natives},
    stack::{GAS_PER_LEFTOVER, Moves, Stack, TooDeep},
};

/// How long the keys of the method table are. The compilers write no others.
pub(crate) const KEY_BITS: usize = 19;

/// How many turns of a loop are reckoned with, and for how many loops in each other.
const TURNS: usize = 8;
const LOOPS_WEIGHED: usize = 3;
/// With more values than this on the stack, those that nobody needs are dropped at
/// once. No command reaches deeper than twice as far.
const CROWDED: usize = 128;
/// Of all the ways to a block, so many are asked for the order that suits them.
const PROPOSALS_MAX: usize = 8;

/// A step of the code that is written.
#[derive(Clone, Debug)]
pub(crate) enum Step {
    Command(Command),
    /// Pushes code that is not written yet.
    Push(Code),
    /// Calls a function by its code and not by its number.
    Call(FunctionId),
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

/// A function that is written, and what can be learned from it for a better try.
pub(crate) struct Placement {
    pub(crate) blocks: BTreeMap<BlockId, Placed>,
    /// What it costs, if every way is taken once and every loop turns a few times.
    pub(crate) gas: usize,
    /// In what order the values should lie where several ways meet.
    pub(crate) wishes: Layouts,
}

/// The names of the values on the stack where blocks start.
pub(crate) type Layouts = BTreeMap<BlockId, Vec<Value>>;

/// How the stack comes to a block by one way.
struct Arrival {
    from: BlockId,
    stack: Stack,
    args: Vec<Value>,
}

/// What is known of a function while its blocks are written.
pub(crate) struct Placer<'a> {
    id: FunctionId,
    blocks: &'a [Block],
    graph: &'a Graph,
    natives: &'a Natives,
    live: Live,
    moves: &'a Moves,
    cells: &'a mut Cells,
    /// The method number of each function that can be called.
    callees: &'a [Callee],
    /// How the stack looks where a block starts.
    layouts: Layouts,
    /// How it should look, if that is known.
    wishes: &'a Layouts,
    arrivals: BTreeMap<BlockId, Vec<Arrival>>,
    /// The old `c0` of each loop that something may leave on its own.
    returns: BTreeMap<BlockId, Value>,
    /// The old `c2` of each handler, by the block of the handler and what it is
    /// given.
    handlers: Vec<(Target, Value)>,
    next_name: u32,
    /// What a `repeat` has left of a count, and so is surely a right one.
    checked: BTreeSet<Value>,
}

/// What a block is given on one way: its parameters, and the values for them.
struct Given<'a> {
    params: &'a [Value],
    args: &'a [Value],
}

/// The stack inside one block.
struct Path {
    block: BlockId,
    stack: Stack,
    steps: Vec<Step>,
}

/// What a caller must know of a function.
pub(crate) struct Callee {
    number: Option<i32>,
    /// Whether nothing but the results may be left on the stack after it.
    empties: bool,
}

/// The function whose blocks are written.
pub(crate) struct Subject<'a> {
    pub(crate) id: FunctionId,
    pub(crate) blocks: &'a [Block],
    pub(crate) graph: &'a Graph,
    pub(crate) natives: &'a Natives,
    pub(crate) callees: &'a [Callee],
}

impl Callee {
    pub(crate) fn new(function: &Function) -> Self {
        let signature = Signature::find(&function.blocks);
        Self {
            number: function.method.map(|MethodId(number)| number),
            empties: signature.is_some_and(|signature| signature.leaves == Below::Nothing),
        }
    }
}

impl<'a> Placer<'a> {
    pub(crate) fn new(
        subject: &Subject<'a>,
        moves: &'a Moves,
        cells: &'a mut Cells,
        wishes: &'a Layouts,
    ) -> Result<Self, Error> {
        let Subject {
            id,
            blocks,
            graph,
            natives,
            callees,
        } = *subject;
        let made = blocks.iter().flat_map(Block::makes);
        let mut placer = Self {
            id,
            blocks,
            graph,
            natives,
            live: Live::new(blocks, graph),
            moves,
            cells,
            callees,
            layouts: BTreeMap::new(),
            wishes,
            arrivals: BTreeMap::new(),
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
            if !self.natives.keeps_return(*first) {
                continue;
            }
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
    pub(crate) fn place(mut self) -> Result<Placement, Error> {
        let first = self.block(BlockId(0));
        self.layouts.insert(BlockId(0), first.params.clone());
        let mut blocks = BTreeMap::new();
        let mut gas = 0;
        for id in &self.graph.order {
            let placed = self.place_block(*id)?;
            gas += self.weight_of(*id) * placed.gas();
            blocks.insert(*id, placed);
        }
        let arrivals = self.arrivals.iter().filter(|(_, ways)| ways.len() > 1);
        let wishes = arrivals.filter_map(|(id, ways)| Some((*id, self.wish(*id, ways)?)));
        Ok(Placement {
            blocks,
            gas,
            wishes: wishes.collect(),
        })
    }

    /// How often a block is run, as far as it can be told: a loop turns a few
    /// times.
    fn weight_of(&self, id: BlockId) -> usize {
        let depth = self.graph.depth_of(id).min(LOOPS_WEIGHED);
        TURNS.pow(u32::try_from(depth).unwrap_or(0))
    }

    /// The order that costs the ways to a block least. Each of them proposes the
    /// one in which it brings the values. What nobody needs any more can stay on the
    /// stack if every way brings it: then it is dropped once, with all the rest.
    fn wish(&self, to: BlockId, ways: &[Arrival]) -> Option<Vec<Value>> {
        let layout = self.layouts.get(&to)?;
        let live = self.live.before(to);
        let is_named = |value: &Value| {
            let is_param = self.block(to).params.contains(value);
            is_param || live.contains(value)
        };
        let names: Vec<Value> = layout.iter().copied().filter(is_named).collect();
        let is_common = |value: &&Value| ways.iter().all(|way| way.stack.slots.contains(value));
        let brought = ways.first()?.stack.slots.iter();
        let useless = brought.filter(is_common).filter(|value| !is_named(value));
        let with_useless: Vec<Value> = names.iter().chain(useless).copied().collect();

        let weights = ways.iter().map(|way| self.weight_of(way.from));
        let mut ways: Vec<(usize, &Arrival)> = weights.zip(ways).collect();
        ways.sort_by_key(|(weight, _)| Reverse(*weight));
        let mut proposals = BTreeSet::from([layout.clone()]);
        for names in [names, with_useless] {
            let ways = ways.iter().take(PROPOSALS_MAX);
            proposals.extend(ways.map(|(_, way)| self.propose(to, way, &names)));
        }
        let place = self.weight_of(to) * GAS_PER_LEFTOVER;
        let mut best: Option<(usize, Vec<Value>)> = None;
        for order in proposals {
            let most = best.as_ref().map_or(usize::MAX, |(cost, _)| *cost);
            let useless = order.iter().filter(|value| !is_named(value)).count();
            if let Some(cost) =
                self.cost_of(to, &ways, &order, most.saturating_sub(useless * place))
            {
                best = Some((cost + useless * place, order));
            }
        }
        best.map(|(_, order)| order)
    }

    /// What it costs all the ways to bring the values in this order. None if that
    /// is not less than the most that it may be, or cannot be done.
    fn cost_of(
        &self,
        to: BlockId,
        ways: &[(usize, &Arrival)],
        order: &[Value],
        most: usize,
    ) -> Option<usize> {
        let mut cost = 0;
        for (weight, way) in ways {
            let seen = self.names_on(to, way.from, order);
            let wanted = self.wanted_at(to, &seen, &way.args);
            let commands = way.stack.clone().arrange(self.moves, &wanted).ok()?;
            cost += weight * commands.iter().map(gas_of).sum::<usize>();
            if cost >= most {
                return None;
            }
        }
        Some(cost)
    }

    /// These names in the order in which the way brings them.
    fn propose(&self, to: BlockId, way: &Arrival, names: &[Value]) -> Vec<Value> {
        let brought = self.wanted_at(to, names, &way.args);
        let settled = way.stack.settled(&brought);
        let count = self.count_of(to);
        let mut order: Vec<(Value, Value)> = names.iter().copied().zip(brought).collect();
        order.sort_by_key(|(name, value)| {
            let place = settled.iter().position(|slot| slot == value);
            (Some(*name) == count, place.unwrap_or(usize::MAX))
        });
        order.into_iter().map(|(name, _)| name).collect()
    }

    /// The count of a loop that the machine counts itself.
    fn count_of(&self, first: BlockId) -> Option<Value> {
        match self.natives.of(first) {
            Some(Native::Repeat { count, .. }) => Some(count),
            Some(Native::Until { .. } | Native::While { .. }) | None => None,
        }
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
        let later = self.read_after(id, block)?;
        let mut reads = count_reads(block);
        self.clear(&mut path, |value| {
            later.contains(value) || reads.contains_key(value)
        })?;
        let mut late = Late::default();
        for inst in &block.body {
            if late.take_in(inst) {
                continue;
            }
            for value in &inst.args {
                *reads.entry(*value).or_default() -= 1;
            }
            let is_needed = |value: Value| {
                later.contains(&value) || reads.get(&value).is_some_and(|left| *left > 0)
            };
            self.write_best(&mut path, &mut late, inst, &is_needed)?;
            path.stack.slots.extend(&inst.results);
            let clean = path.stack.clean(is_needed);
            path.steps.extend(clean.into_iter().map(Step::Command));
        }
        for (value, inst) in late.waiting() {
            if later.contains(&value) {
                self.write_inst(&mut path, inst)?;
                path.stack.slots.push(value);
            }
        }
        let leave = self.leave(&mut path, &block.exit)?;
        let steps = path.steps;
        Ok(Placed { steps, leave })
    }

    /// Drops all that is not needed, wherever it lies, if there is too much of it.
    fn clear(&self, path: &mut Path, is_needed: impl Fn(&Value) -> bool) -> Result<(), Error> {
        if path.stack.slots.len() <= CROWDED {
            return Ok(());
        }
        let slots = path.stack.slots.iter().copied();
        let needed: Vec<Value> = slots.filter(is_needed).collect();
        let settled = path.stack.settled(&needed);
        self.arrange(path, &settled)
    }

    /// What is read after the last instruction of a block.
    fn read_after(&self, id: BlockId, block: &Block) -> Result<BTreeSet<Value>, Error> {
        let mut later: BTreeSet<Value> = block.exit.reads().into_iter().collect();
        later.extend(self.hidden_in(id)?);
        for way in block.ways() {
            later.extend(self.live.before(way.target.block));
            later.extend(&way.target.args);
        }
        Ok(later)
    }

    /// The instruction with its arguments, in the cheaper order of them if there
    /// are two.
    fn write_best(
        &mut self,
        path: &mut Path,
        late: &mut Late<'a>,
        inst: &Inst,
        is_needed: &dyn Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let mut best = (path.fork(), late.clone());
        self.write_with_args(&mut best.0, &mut best.1, inst, is_needed)?;
        if let (Some(op), [one, other]) = (mirrored(inst.op), inst.args.as_slice()) {
            let turned = Inst {
                op,
                args: vec![*other, *one],
                ..inst.clone()
            };
            let mut next = (path.fork(), late.clone());
            self.write_with_args(&mut next.0, &mut next.1, &turned, is_needed)?;
            if next.0.gas() < best.0.gas() {
                best = next;
            }
        }
        let (way, left) = best;
        path.stack = way.stack;
        path.steps.extend(way.steps);
        *late = left;
        Ok(())
    }

    /// Brings the arguments to the top, and pushes the constants that come last
    /// among them right where they are wanted.
    fn write_with_args(
        &mut self,
        path: &mut Path,
        late: &mut Late<'a>,
        inst: &Inst,
        is_needed: &dyn Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let (first, last) = loop {
            // One that others read too is pushed for each of them if that is cheap.
            let is_last = |value: &&Value| {
                let waits = late.find(**value).is_some();
                waits && (!is_needed(**value) || late.is_cheap(**value))
            };
            let count = inst.args.iter().rev().take_while(is_last).count();
            let (first, last) = inst.args.split_at(inst.args.len() - count);
            // One that lies deeper is put on the stack like any other value.
            let Some((value, own)) = first.iter().find_map(|value| late.take(*value)) else {
                break (first, last);
            };
            self.write_inst(path, own)?;
            path.stack.slots.push(value);
        };
        self.bring(path, first, is_needed)?;
        for value in last {
            if let Some(own) = late.find(*value) {
                self.write_inst(path, own)?;
                path.stack.slots.push(*value);
            }
        }
        self.write_inst(path, inst)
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
            [Immediate::Function(id)] if pushes_code(inst) => Step::Push(Code::Function(*id)),
            [Immediate::Function(id)] if inst.op == control::CALLREF => {
                let steps = self.call_code(*id, inst)?;
                path.steps.extend(steps);
                return Ok(());
            }
            [Immediate::Function(id)] => {
                let calls = self.call(*id, inst)?;
                path.steps.extend(calls.into_iter().map(Step::Command));
                return Ok(());
            }
            immediates => {
                let operands = immediates.iter().map(|part| self.operand(part));
                Step::Command(Command {
                    op: inst.op,
                    operands: operands.collect(),
                })
            }
        };
        path.steps.push(step);
        Ok(())
    }

    /// Code that may empty the stack is called with no more than it takes.
    fn call_code(&self, id: FunctionId, inst: &Inst) -> Result<Vec<Step>, Error> {
        let callee = self.callees.get(id.0);
        if callee.is_none_or(|callee| !callee.empties) {
            return Ok(vec![Step::Call(id)]);
        }
        let calls = call_with(inst.args.len(), Some(inst.results.len()));
        let calls = calls.ok_or(Error::StackTooDeep { function: self.id })?;
        let push = Step::Push(Code::Function(id));
        let calls = calls.into_iter().map(Step::Command);
        Ok([push].into_iter().chain(calls).collect())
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

    fn operand(&self, immediate: &Immediate) -> Operand {
        match immediate {
            Immediate::Number(number) => Operand::Number(*number),
            Immediate::Register(register) => Operand::Register(*register),
            Immediate::Slice(data) => Operand::Slice(Data {
                bits: data.bits.clone(),
                refs: data.refs.iter().map(|id| self.cells.find(*id)).collect(),
            }),
            Immediate::Cell(id) => Operand::Cell(self.cells.find(*id)),
            Immediate::Function(_) => unreachable!("a function stands alone"),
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
            Exit::Branch { condition, yes, no } => self.branch(path, *condition, yes, no),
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

    fn branch(
        &mut self,
        path: &mut Path,
        condition: Value,
        yes: &Target,
        no: &Target,
    ) -> Result<Leave, Error> {
        match self.natives.ended_by(path.block) {
            Some((first, Native::Until { .. })) => self.until(path, condition, [yes, no], first),
            Some((_, Native::While { .. } | Native::Repeat { .. })) | None => {
                self.fork(path, condition, yes, no)
            }
        }
    }

    /// The end of a loop that looks after each turn. Both ways find the same
    /// stack, and that is the one that the loop starts with.
    fn until(
        &mut self,
        path: &mut Path,
        condition: Value,
        ways: [&Target; 2],
        first: BlockId,
    ) -> Result<Leave, Error> {
        let turn = ways.iter().find(|way| way.block == first);
        let turn = turn.expect("the last block of such a loop leads back");
        let args = self.args_of(turn, &[]);
        self.note(path, first, &args);
        let layout = self.layouts.get(&first).cloned();
        let layout = layout.expect("a loop is entered before it ends");
        let mut wanted = self.wanted_at(first, &layout, &args);
        wanted.push(condition);
        self.arrange(path, &wanted)?;
        path.stack.slots.pop();
        let mut edge = |way: &Target| {
            if way.block == first {
                let steps = Vec::new();
                Ok(Edge { steps, to: first })
            } else {
                self.edge(path, way, &[])
            }
        };
        let [yes, no] = ways;
        let (yes, no) = (edge(yes)?, edge(no)?);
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
        // Where the machine ends a loop, it has put back `c0` as well.
        let ended = self.natives.ended_by(path.block).map(|(first, _)| first);
        let mut left_loops = from_loops.iter().filter(|first| !to_loops.contains(first));
        let left_loop = left_loops.find(|first| Some(**first) != ended);
        let pairs = from_handlers.iter().zip(&to_handlers);
        let kept = pairs.take_while(|(own, other)| own == other).count();
        let left_handler = from_handlers.get(kept);
        self.put_back(&mut way, left_loop.copied(), left_handler, is_needed)?;

        for first in to_loops.iter().filter(|first| !from_loops.contains(first)) {
            if let Some(old_c0) = self.returns.get(first).copied() {
                way.steps.push(with_register(control::PUSHCTR, 0));
                way.stack.slots.push(old_c0);
            }
        }
        // The handler is told in the names of the block, and is set before it.
        let names = Given {
            params: &self.block(to).params,
            args: &args,
        };
        for handler in to_handlers.iter().skip(kept) {
            self.set_handler(&mut way, handler, &around, &names)?;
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
        names: &Given<'_>,
    ) -> Result<(), Error> {
        let live: Vec<Value> = self.live.before(handler.block).into_iter().collect();
        let taken = live.iter().chain(&handler.args);
        let taken: Vec<Value> = taken.map(|value| names.outside(*value)).collect();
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
        // The machine keeps the count of such a loop itself from the first turn on.
        let count = self.count_of(to);
        self.note(way, to, args);
        if let Some(layout) = self.layouts.get(&to) {
            let seen = self.names_on(to, way.block, layout);
            return self.meet_at(way, to, &seen, args);
        }
        if let Some(wish) = self.wishes.get(&to) {
            self.meet_at(way, to, wish, args)?;
            self.layouts.insert(to, wish.clone());
            return Ok(());
        }
        let mut layout = self.first_layout(way, to, args);
        let old_c0 = self.returns.get(&to);
        if let Some(place) = layout.iter().position(|(name, _)| Some(name) == old_c0) {
            // The deepest place is the best one for what is read only on the way
            // out. The value that was there takes the place of it.
            layout.swap(0, place);
        }
        if let Some(place) = layout.iter().position(|(name, _)| Some(*name) == count) {
            let count = layout.remove(place);
            layout.push(count);
        }
        let (names, wanted): (Vec<Value>, Vec<Value>) = layout.into_iter().unzip();
        self.arrange(way, &wanted)?;
        self.layouts.insert(to, names);
        Ok(())
    }

    /// Leaves the stack so. A value that nobody needs may be asked for where it is
    /// gone already, and then anything will do.
    fn meet_at(
        &self,
        way: &mut Path,
        to: BlockId,
        names: &[Value],
        args: &[Value],
    ) -> Result<(), Error> {
        let live = self.live.before(to);
        let wanted = self.wanted_at(to, names, args);
        for (name, value) in names.iter().zip(&wanted) {
            let is_useless = !live.contains(name) && !self.block(to).params.contains(name);
            if is_useless && !way.stack.slots.contains(value) {
                way.steps.push(plain(tuple::PUSHNULL));
                way.stack.slots.push(*value);
            }
        }
        self.arrange(way, &wanted)
    }

    /// Remembers how the stack comes to a block where ways meet.
    fn note(&mut self, way: &Path, to: BlockId, args: &[Value]) {
        if !self.graph.is_reached_once(to) {
            self.arrivals.entry(to).or_default().push(Arrival {
                from: way.block,
                stack: way.stack.clone(),
                args: args.to_vec(),
            });
        }
    }

    /// The names that a way has to bring. What is left of a count is not among
    /// them: the machine holds it from the first turn on.
    fn names_on(&self, to: BlockId, from: BlockId, names: &[Value]) -> Vec<Value> {
        let body = self.graph.loops.get(&to);
        let is_turn = body.is_some_and(|body| body.contains(&from));
        let count = self.count_of(to).filter(|_| is_turn);
        let brought = names.iter().filter(|name| Some(**name) != count);
        brought.copied().collect()
    }

    /// What has to lie where the block expects these names.
    fn wanted_at(&self, to: BlockId, names: &[Value], args: &[Value]) -> Vec<Value> {
        let params = &self.block(to).params;
        let arg_of = |name: &Value| {
            let place = params.iter().position(|param| param == name);
            place.and_then(|place| args.get(place)).copied()
        };
        let wanted = names.iter().map(|name| arg_of(name).unwrap_or(*name));
        wanted.collect()
    }

    /// The values in the order in which they lie now, each with the name by
    /// which the block knows it.
    fn first_layout(&self, way: &Path, to: BlockId, args: &[Value]) -> Vec<(Value, Value)> {
        let live = self.live.before(to);
        // If no other way leads there, what is not needed is dropped later.
        let is_only = self.graph.is_reached_once(to);
        let params = self.block(to).params.iter().copied();
        let left = params.zip(args.iter().copied());
        let mut left: Vec<(Value, Value)> = left
            .filter(|(name, _)| !self.natives.hides(*name))
            .collect();
        let mut seen = BTreeSet::new();
        let mut layout = Vec::new();
        let slots = if is_only {
            way.stack.slots.clone()
        } else {
            let args = left.iter().map(|(_, arg)| *arg);
            let wanted = live.iter().copied().chain(args);
            let wanted = wanted.filter(|value| way.stack.slots.contains(value));
            way.stack.settled(&wanted.collect::<Vec<Value>>())
        };
        for slot in &slots {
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
        if self.natives.of(path.block).is_some() {
            let left = self.new_name();
            let yes = self.edge(path, again, &[left])?;
            let no = self.edge(path, after, &[])?;
            return Ok(Leave::Fork { yes, no });
        }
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

impl Placed {
    fn gas(&self) -> usize {
        let ways: Vec<&Edge> = match &self.leave {
            Leave::Return | Leave::Never => vec![],
            Leave::Goto(edge) => vec![edge],
            Leave::Fork { yes, no } => vec![yes, no],
        };
        let steps = ways.into_iter().flat_map(|edge| &edge.steps);
        gas_of_steps(self.steps.iter().chain(steps))
    }
}

impl Given<'_> {
    /// The value that has this name in the block, by its name on the way there.
    fn outside(&self, value: Value) -> Value {
        let place = self.params.iter().position(|param| *param == value);
        let arg = place.and_then(|place| self.args.get(place));
        arg.copied().unwrap_or(value)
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

    fn gas(&self) -> usize {
        gas_of_steps(self.steps.iter())
    }
}

fn gas_of_steps<'s>(steps: impl Iterator<Item = &'s Step>) -> usize {
    let gas = steps.map(|step| match step {
        Step::Command(command) => gas_of(command),
        // It is the same however long the code is.
        Step::Push(_) | Step::Call(_) => GAS_PER_COMMAND,
    });
    gas.sum()
}

/// Does some steps before those of a way.
fn before(steps: impl IntoIterator<Item = Step>, way: Edge) -> Edge {
    Edge {
        steps: steps.into_iter().chain(way.steps).collect(),
        to: way.to,
    }
}

/// How often the instructions of a block read each value.
fn count_reads(block: &Block) -> BTreeMap<Value, usize> {
    let mut reads = BTreeMap::new();
    for value in block.body.iter().flat_map(|inst| &inst.args) {
        *reads.entry(*value).or_default() += 1;
    }
    reads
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

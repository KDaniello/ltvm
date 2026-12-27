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
//! order that suits them all. A turn of a loop has the most to say. Blocks that this
//! does not touch stay as they were: see [`trace`](crate::trace).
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
    rc::Rc,
    vec,
    vec::Vec,
};
use core::{cmp::Reverse, mem::take};

use ltvm::{BlockId, ErrorCode, Exit, FunctionId, Inst, Target, Value};
use ltvm_asm::{Command, Op, Operand, arithmetic, control, dictionary, stack as moves_of, tuple};

use crate::{
    command::{GAS_PER_COMMAND, bare, gas_of, give, registered},
    error::Error,
    late::Late,
    native::Native,
    stack::{GAS_PER_LEFTOVER, Moves, Shift, Stack, TooDeep},
    subject::{HandlerId, Subject, Written},
    trace::{Arrival, Layout, Layouts, Trace, Trail, Wanted},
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
    Command(Rc<Command>),
    /// Moves values to other places.
    Shift(Shift),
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
    pub(crate) blocks: BTreeMap<BlockId, Rc<Trace>>,
    /// What it costs, if every way is taken once and every loop turns a few times.
    pub(crate) gas: usize,
    /// In what order the values should lie where several ways meet.
    pub(crate) wishes: Layouts,
    layouts: Layouts,
    arrivals: Arrivals,
}

/// How the stack comes to each block, way by way.
type Arrivals = BTreeMap<BlockId, Vec<Rc<Arrival>>>;

/// What is known of a function while its blocks are written.
pub(crate) struct Placer<'a> {
    subject: &'a Subject<'a>,
    moves: &'a Moves,
    /// How the stack looks where a block starts.
    layouts: Layouts,
    /// How it should look, if that is known.
    wishes: &'a Layouts,
    /// The try before this one.
    last: Option<&'a Placement>,
    arrivals: Arrivals,
    next_name: u32,
    /// What the block that is being written has looked at and left.
    trail: Trail,
    /// Empty but for the time when moves are looked for.
    made: Vec<Shift>,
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

/// An instruction with its arguments in an order in which they can be given.
#[derive(Clone, Copy)]
struct Order<'w> {
    args: &'w [Value],
    steps: &'w Result<Vec<Step>, Error>,
}

impl<'a> Placer<'a> {
    pub(crate) fn new(
        subject: &'a Subject<'a>,
        moves: &'a Moves,
        wishes: &'a Layouts,
        last: Option<&'a Placement>,
    ) -> Self {
        Self {
            subject,
            moves,
            layouts: BTreeMap::new(),
            wishes,
            last,
            arrivals: BTreeMap::new(),
            next_name: subject.next_name,
            trail: Trail::default(),
            made: Vec::new(),
        }
    }

    fn new_name(&mut self) -> Value {
        let value = Value(self.next_name);
        self.next_name += 1;
        value
    }

    /// Writes the blocks in their order, so that every way is written after the
    /// block it starts in.
    pub(crate) fn place(mut self) -> Result<Placement, Error> {
        let first = self.subject.block(BlockId(0));
        let params = Layout::from(first.params.as_slice());
        self.layouts.insert(BlockId(0), params);
        let mut blocks = BTreeMap::new();
        for id in &self.subject.graph.order {
            let start = self.layouts.get(id).cloned();
            let start = start.expect("a way to the block is written before it");
            let trace = match self.take_same(*id, &start) {
                Some(trace) => trace,
                None => Rc::new(self.trace_block(*id, start)?),
            };
            blocks.insert(*id, trace);
        }
        let arrivals = self.arrivals.iter().filter(|(_, ways)| ways.len() > 1);
        let wishes = arrivals.filter_map(|(id, ways)| {
            let known = self.known_wish(*id, ways);
            Some((*id, known.or_else(|| self.wish(*id, ways))?))
        });
        Ok(Placement {
            gas: blocks.values().map(|trace| trace.gas).sum(),
            blocks,
            wishes: wishes.collect(),
            layouts: self.layouts,
            arrivals: self.arrivals,
        })
    }

    /// The block as it was written in the try before, if it would be the same now.
    fn take_same(&mut self, id: BlockId, start: &Layout) -> Option<Rc<Trace>> {
        let trace = self.last?.blocks.get(&id)?;
        if !trace.is_same(start, |to| self.wanted_by(to)) {
            return None;
        }
        self.next_name += trace.names;
        for (to, layout) in &trace.trail.laid {
            self.layouts.insert(*to, Rc::clone(layout));
        }
        for (to, arrival) in &trace.trail.arrivals {
            let ways = self.arrivals.entry(*to).or_default();
            ways.push(Rc::clone(arrival));
        }
        Some(Rc::clone(trace))
    }

    fn trace_block(&mut self, id: BlockId, start: Layout) -> Result<Trace, Error> {
        let first_name = self.next_name;
        self.trail = Trail::default();
        let placed = self.place_block(id, start.to_vec())?;
        Ok(Trace {
            gas: self.weight_of(id) * placed.gas(),
            placed,
            start,
            names: self.next_name - first_name,
            trail: take(&mut self.trail),
        })
    }

    /// In which order the block wants the stack now.
    fn wanted_by(&self, id: BlockId) -> Wanted {
        if let Some(layout) = self.layouts.get(&id) {
            return Wanted::Laid(Rc::clone(layout));
        }
        let wish = self.wishes.get(&id);
        wish.map_or(Wanted::Anything, |wish| Wanted::Wished(Rc::clone(wish)))
    }

    /// Chooses the order for a block that no way has come to yet.
    fn lay(&mut self, id: BlockId, layout: Layout) {
        self.trail.laid.push((id, Rc::clone(&layout)));
        self.layouts.insert(id, layout);
    }

    /// What was best in the try before, if all the ways have come so there too.
    fn known_wish(&self, to: BlockId, ways: &[Rc<Arrival>]) -> Option<Layout> {
        let last = self.last?;
        let known = last.arrivals.get(&to)?;
        let mut pairs = known.iter().zip(ways);
        let is_same = known.len() == ways.len()
            && pairs.all(|(known, way)| Rc::ptr_eq(known, way))
            && last.layouts.get(&to) == self.layouts.get(&to);
        last.wishes.get(&to).filter(|_| is_same).cloned()
    }

    /// How often a block is run, as far as it can be told: a loop turns a few
    /// times.
    fn weight_of(&self, id: BlockId) -> usize {
        let depth = self.subject.graph.depth_of(id).min(LOOPS_WEIGHED);
        TURNS.pow(u32::try_from(depth).unwrap_or(0))
    }

    /// The order that costs the ways to a block least. Each of them proposes the
    /// one in which it brings the values. What nobody needs any more can stay on the
    /// stack if every way brings it: then it is dropped once, with all the rest.
    fn wish(&self, to: BlockId, ways: &[Rc<Arrival>]) -> Option<Layout> {
        let layout = self.layouts.get(&to)?;
        let live = self.subject.live_before(to);
        let params = &self.subject.block(to).params;
        let is_named = |value: &Value| params.contains(value) || live.contains(*value);
        let names: Vec<Value> = layout.iter().copied().filter(is_named).collect();
        let is_common = |value: &&Value| ways.iter().all(|way| way.stack.slots.contains(value));
        let brought = ways.first()?.stack.slots.iter();
        let useless = brought.filter(is_common).filter(|value| !is_named(value));
        let with_useless: Vec<Value> = names.iter().chain(useless).copied().collect();

        let weights = ways.iter().map(|way| self.weight_of(way.from));
        let ways = weights.zip(ways.iter().map(|way| &**way));
        let mut ways: Vec<(usize, &Arrival)> = ways.collect();
        ways.sort_by_key(|(weight, _)| Reverse(*weight));
        let mut proposals = BTreeSet::from([layout.to_vec()]);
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
        best.map(|(_, order)| order.into())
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
            let brought = self.names_on(to, way.from, order);
            let wanted = self.wanted_at(to, brought, &way.args);
            let mut made = Vec::new();
            let mut stack = way.stack.clone();
            stack.arrange(self.moves, &wanted, &mut made).ok()?;
            cost += weight * made.iter().map(|shift| shift.gas()).sum::<usize>();
            if cost >= most {
                return None;
            }
        }
        Some(cost)
    }

    /// These names in the order in which the way brings them.
    fn propose(&self, to: BlockId, way: &Arrival, names: &[Value]) -> Vec<Value> {
        let brought = self.wanted_at(to, names.iter().copied(), &way.args);
        let settled = way.stack.settled(&brought);
        let count = self.count_of(to);
        let order = names.iter().zip(brought).map(|(name, value)| {
            let place = settled.iter().position(|slot| *slot == value);
            ((Some(*name) == count, place.unwrap_or(usize::MAX)), *name)
        });
        let mut order: Vec<((bool, usize), Value)> = order.collect();
        order.sort_by_key(|(place, _)| *place);
        order.into_iter().map(|(_, name)| name).collect()
    }

    /// The count of a loop that the machine counts itself.
    fn count_of(&self, first: BlockId) -> Option<Value> {
        match self.subject.natives.of(first) {
            Some(Native::Repeat { count, .. }) => Some(count),
            Some(Native::Until { .. } | Native::While { .. }) | None => None,
        }
    }

    fn place_block(&mut self, id: BlockId, slots: Vec<Value>) -> Result<Placed, Error> {
        let block = self.subject.block(id);
        let mut path = Path {
            block: id,
            stack: Stack { slots },
            steps: Vec::new(),
        };
        let reads = self.subject.reads_of(id);
        self.clear(&mut path, |value| reads.contains(*value))?;
        let mut late = Late::default();
        for (place, written) in self.subject.insts_of(id).iter().enumerate() {
            if late.take_in(written) {
                continue;
            }
            let is_needed = |value: Value| reads.is_read_after(value, place);
            self.write_best(&mut path, &mut late, written, &is_needed)?;
            path.stack.slots.extend(&written.inst.results);
            path.stack.clean(is_needed, &mut self.made);
            path.steps.extend(self.made.drain(..).map(Step::Shift));
        }
        for (value, written) in late.waiting() {
            if reads.is_read_after(value, block.body.len()) {
                path.write_inst(&written.steps, 0)?;
                path.stack.slots.push(value);
            }
        }
        let leave = self.leave(&mut path, &block.exit)?;
        let steps = path.steps;
        Ok(Placed { steps, leave })
    }

    /// Drops all that is not needed, wherever it lies, if there is too much of it.
    fn clear(&mut self, path: &mut Path, is_needed: impl Fn(&Value) -> bool) -> Result<(), Error> {
        if path.stack.slots.len() <= CROWDED {
            return Ok(());
        }
        let slots = path.stack.slots.iter().copied();
        let needed: Vec<Value> = slots.filter(is_needed).collect();
        let settled = path.stack.settled(&needed);
        self.arrange(path, &settled)
    }

    /// The instruction with its arguments, in the cheaper order of them if there
    /// are two.
    fn write_best(
        &mut self,
        path: &mut Path,
        late: &mut Late<'a>,
        written: &Written<'_>,
        is_needed: &dyn Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let order = Order {
            args: &written.inst.args,
            steps: &written.steps,
        };
        let (Some(steps), [one, other]) = (&written.turned, order.args) else {
            return self.write_with_args(path, late, order, is_needed);
        };
        let turned = [*other, *one];
        let turned = Order {
            args: &turned,
            steps,
        };
        let mut best = (path.fork(), late.clone());
        self.write_with_args(&mut best.0, &mut best.1, order, is_needed)?;
        let mut next = (path.fork(), late.clone());
        self.write_with_args(&mut next.0, &mut next.1, turned, is_needed)?;
        if next.0.gas() < best.0.gas() {
            best = next;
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
        order: Order<'_>,
        is_needed: &dyn Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let Order { args, steps } = order;
        let (first, last) = loop {
            // One that others read too is pushed for each of them if that is cheap.
            let is_last = |value: &&Value| {
                let waits = late.find(**value).is_some();
                waits && (!is_needed(**value) || late.is_cheap(**value))
            };
            let count = args.iter().rev().take_while(is_last).count();
            let (first, last) = args.split_at(args.len() - count);
            // One that lies deeper is put on the stack like any other value.
            let Some((value, own)) = first.iter().find_map(|value| late.take(*value)) else {
                break (first, last);
            };
            path.write_inst(&own.steps, 0)?;
            path.stack.slots.push(value);
        };
        self.bring(path, first, is_needed)?;
        for value in last {
            if let Some(own) = late.find(*value) {
                path.write_inst(&own.steps, 0)?;
                path.stack.slots.push(*value);
            }
        }
        path.write_inst(steps, args.len())
    }

    fn bring(
        &mut self,
        path: &mut Path,
        args: &[Value],
        is_kept: impl Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let made = &mut self.made;
        let is_done = path.stack.bring(self.moves, args, is_kept, made);
        self.write(path, is_done)
    }

    fn arrange(&mut self, path: &mut Path, wanted: &[Value]) -> Result<(), Error> {
        let is_done = path.stack.arrange(self.moves, wanted, &mut self.made);
        self.write(path, is_done)
    }

    fn write(&mut self, path: &mut Path, is_done: Result<(), TooDeep>) -> Result<(), Error> {
        let function = self.subject.id;
        is_done.map_err(|TooDeep| Error::StackTooDeep { function })?;
        path.steps.extend(self.made.drain(..).map(Step::Shift));
        Ok(())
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
                function: self.subject.id,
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
        let (subject, block) = (self.subject, path.block);
        self.bring(path, &[condition], |value| {
            subject.is_needed_on(block, [yes, no], value)
        })?;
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
        match self.subject.natives.ended_by(path.block) {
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
        let wanted = self.wanted_by(first);
        self.trail.ask(first, &wanted);
        let Wanted::Laid(layout) = wanted else {
            unreachable!("a loop is entered before it ends");
        };
        let mut wanted = self.wanted_at(first, layout.iter().copied(), &args);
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
        let (subject, block) = (self.subject, path.block);
        self.bring(path, &inst.args, |value| {
            subject.is_needed_on(block, [yes, no], value)
        })?;
        path.write_inst(&subject.last_of(block).steps, inst.args.len())?;
        let mut edge = |target: &Target| {
            let count = self.subject.block(target.block).params.len() - target.args.len();
            let made: Vec<Value> = (0..count).map(|_| self.new_name()).collect();
            let mut way = path.fork();
            way.stack.slots.extend(&made);
            self.edge(&way, target, &made)
        };
        let (yes, no) = (edge(yes)?, edge(no)?);
        Ok(Leave::Fork { yes, no })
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
        let loops = self.subject.graph.loops_of(path.block);
        let handlers = self.subject.handlers_around(path.block);
        let (left_loop, left_handler) = (loops.first().copied(), handlers.first().copied());
        self.put_back(path, left_loop, left_handler, |value| {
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
        left_handler: Option<HandlerId>,
        is_needed: impl Fn(Value) -> bool,
    ) -> Result<(), Error> {
        let old_c0 = left_loop.and_then(|first| self.subject.old_return(first));
        let old_c2 = left_handler.map(|handler| self.subject.old_handler(handler));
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

    /// The way to another block. `made` are the values that the exit has just
    /// put on top for the parameters that the target does not name.
    fn edge(&mut self, path: &Path, target: &Target, made: &[Value]) -> Result<Edge, Error> {
        let mut way = path.fork();
        let to = target.block;
        let args = self.args_of(target, made);
        let subject = self.subject;
        let live = subject.live_before(to);
        let hidden = subject.hidden_in(path.block);
        let is_needed =
            |value: Value| live.contains(value) || args.contains(&value) || hidden.contains(&value);

        let from_loops = subject.graph.loops_of(path.block);
        let to_loops = subject.graph.loops_of(to);
        let from_handlers = subject.handlers_around(path.block);
        let to_handlers = subject.handlers_around(to);
        // Where the machine ends a loop, it has put back `c0` as well.
        let ended = subject.natives.ended_by(path.block);
        let ended = ended.map(|(first, _)| first);
        let mut left_loops = from_loops.iter().filter(|first| !to_loops.contains(first));
        let left_loop = left_loops.find(|first| Some(**first) != ended);
        let pairs = from_handlers.iter().zip(to_handlers);
        let kept = pairs.take_while(|(own, other)| own == other).count();
        let left_handler = from_handlers.get(kept).copied();
        self.put_back(&mut way, left_loop.copied(), left_handler, is_needed)?;

        for first in to_loops.iter().filter(|first| !from_loops.contains(first)) {
            if let Some(old_c0) = subject.old_return(*first) {
                way.steps.push(with_register(control::PUSHCTR, 0));
                way.stack.slots.push(old_c0);
            }
        }
        let around = from_loops.iter().filter(|first| to_loops.contains(first));
        let around: Vec<BlockId> = around.copied().collect();
        // The handler is told in the names of the block, and is set before it.
        let names = Given {
            params: &subject.block(to).params,
            args: &args,
        };
        for handler in to_handlers.iter().skip(kept) {
            self.set_handler(&mut way, *handler, &around, &names)?;
        }
        self.meet(&mut way, to, &args)?;
        let steps = way.steps;
        Ok(Edge { steps, to })
    }

    /// A value for each parameter of the target.
    fn args_of(&self, target: &Target, made: &[Value]) -> Vec<Value> {
        let params = self.subject.block(target.block).params.len();
        let is_counted = self.subject.graph.counted.contains(&target.block);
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
        id: HandlerId,
        around: &[BlockId],
        names: &Given<'_>,
    ) -> Result<(), Error> {
        let handler = self.subject.handler(id);
        let live: Vec<Value> = self.subject.live_before(handler.block).iter().collect();
        let taken = live.iter().chain(&handler.args);
        let taken: Vec<Value> = taken.map(|value| names.outside(*value)).collect();
        self.bring(way, &taken, |_| true)?;
        let base = way.stack.slots.len() - taken.len();
        way.steps.push(Step::Push(Code::Block(handler.block)));
        if !taken.is_empty() {
            let gives = give(taken.len()).ok_or(Error::StackTooDeep {
                function: self.subject.id,
            })?;
            way.steps.extend(gives.into_iter().map(Step::from));
        }
        way.stack.slots.truncate(base);
        self.write_registers(way, id, around)?;
        let params = self.subject.block(handler.block).params.iter().copied();
        let layout: Vec<Value> = live.into_iter().chain(params).collect();
        self.lay(handler.block, layout.into());
        Ok(())
    }

    /// Writes `c0` and `c2` into the code of a handler, which is on top, and puts
    /// it into `c2`. The old `c2` stays on the stack.
    fn write_registers(
        &mut self,
        way: &mut Path,
        id: HandlerId,
        around: &[BlockId],
    ) -> Result<(), Error> {
        let handler = self.subject.handler(id);
        // If the handler is outside of a loop, it must return as before the loop.
        let handler_loops = self.subject.graph.loops_of(handler.block);
        let left = around.iter().find(|first| !handler_loops.contains(first));
        if let Some(old_c0) = left.and_then(|first| self.subject.old_return(*first)) {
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
        way.stack.slots.push(self.subject.old_handler(id));
        Ok(())
    }

    /// Leaves the stack as the block expects it, or tells the block how it is.
    fn meet(&mut self, way: &mut Path, to: BlockId, args: &[Value]) -> Result<(), Error> {
        // The machine keeps the count of such a loop itself from the first turn on.
        let count = self.count_of(to);
        self.note(way, to, args);
        let wanted = self.wanted_by(to);
        self.trail.ask(to, &wanted);
        match wanted {
            Wanted::Laid(layout) => {
                let seen: Vec<Value> = self.names_on(to, way.block, &layout).collect();
                return self.meet_at(way, to, &seen, args);
            }
            Wanted::Wished(wish) => {
                self.meet_at(way, to, &wish, args)?;
                self.lay(to, wish);
                return Ok(());
            }
            Wanted::Anything => {}
        }
        let mut layout = self.first_layout(way, to, args);
        let old_c0 = self.subject.old_return(to);
        if let Some(place) = layout.iter().position(|(name, _)| Some(*name) == old_c0) {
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
        self.lay(to, names.into());
        Ok(())
    }

    /// Leaves the stack so. A value that nobody needs may be asked for where it is
    /// gone already, and then anything will do.
    fn meet_at(
        &mut self,
        way: &mut Path,
        to: BlockId,
        names: &[Value],
        args: &[Value],
    ) -> Result<(), Error> {
        let live = self.subject.live_before(to);
        let wanted = self.wanted_at(to, names.iter().copied(), args);
        for (name, value) in names.iter().zip(&wanted) {
            let is_useless = !live.contains(*name) && !self.subject.block(to).params.contains(name);
            if is_useless && !way.stack.slots.contains(value) {
                way.steps.push(plain(tuple::PUSHNULL));
                way.stack.slots.push(*value);
            }
        }
        self.arrange(way, &wanted)
    }

    /// Remembers how the stack comes to a block where ways meet.
    fn note(&mut self, way: &Path, to: BlockId, args: &[Value]) {
        if !self.subject.graph.is_reached_once(to) {
            let arrival = Rc::new(Arrival {
                from: way.block,
                stack: way.stack.clone(),
                args: args.to_vec(),
            });
            self.trail.arrivals.push((to, Rc::clone(&arrival)));
            self.arrivals.entry(to).or_default().push(arrival);
        }
    }

    /// The names that a way has to bring. What is left of a count is not among
    /// them: the machine holds it from the first turn on.
    fn names_on(&self, to: BlockId, from: BlockId, names: &[Value]) -> impl Iterator<Item = Value> {
        let body = self.subject.graph.loops.get(&to);
        let is_turn = body.is_some_and(|body| body.contains(&from));
        let count = self.count_of(to).filter(|_| is_turn);
        let brought = names.iter().copied();
        brought.filter(move |name| Some(*name) != count)
    }

    /// What has to lie where the block expects these names.
    fn wanted_at(
        &self,
        to: BlockId,
        names: impl Iterator<Item = Value>,
        args: &[Value],
    ) -> Vec<Value> {
        let params = &self.subject.block(to).params;
        let arg_of = |name: Value| {
            let place = params.iter().position(|param| *param == name);
            place.and_then(|place| args.get(place)).copied()
        };
        names.map(|name| arg_of(name).unwrap_or(name)).collect()
    }

    /// The values in the order in which they lie now, each with the name by
    /// which the block knows it.
    fn first_layout(&self, way: &Path, to: BlockId, args: &[Value]) -> Vec<(Value, Value)> {
        let live = self.subject.live_before(to);
        // If no other way leads there, what is not needed is dropped later.
        let is_only = self.subject.graph.is_reached_once(to);
        let params = self.subject.block(to).params.iter().copied();
        let left = params.zip(args.iter().copied());
        let mut left: Vec<(Value, Value)> = left
            .filter(|(name, _)| !self.subject.natives.hides(*name))
            .collect();
        let mut layout: Vec<(Value, Value)> = Vec::new();
        let slots = if is_only {
            way.stack.slots.clone()
        } else {
            let args = left.iter().map(|(_, arg)| *arg);
            let wanted = live.iter().chain(args);
            let wanted = wanted.filter(|value| way.stack.slots.contains(value));
            way.stack.settled(&wanted.collect::<Vec<Value>>())
        };
        for slot in &slots {
            let is_new = !layout.iter().any(|(name, _)| name == slot);
            if is_new && live.contains(*slot) {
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
        let (subject, block) = (self.subject, path.block);
        self.bring(path, &[count], |value| {
            subject.is_needed_on(block, [again, after], value)
        })?;
        path.stack.slots.pop();
        if self.subject.natives.of(path.block).is_some() {
            let left = self.new_name();
            let yes = self.edge(path, again, &[left])?;
            let no = self.edge(path, after, &[])?;
            return Ok(Leave::Fork { yes, no });
        }
        path.steps.push(plain(moves_of::DUP));
        path.steps.push(with_number(arithmetic::GTINT, 0));
        let is_checked = self.subject.is_checked(count);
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
        let is_plain = self.subject.graph.loops_of(path.block).is_empty()
            && self.subject.handlers_around(path.block).is_empty();
        if !is_plain {
            return Err(Error::WrongEntry {
                function: self.subject.id,
            });
        }
        let wanted: Vec<Value> = values.iter().copied().chain([number]).collect();
        self.arrange(path, &wanted)?;
        path.steps.extend(jump_by_table().map(Step::from));
        Ok(Leave::Goto(self.edge(path, missing, &[])?))
    }
}

impl From<Command> for Step {
    fn from(command: Command) -> Self {
        Self::Command(Rc::new(command))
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

    /// The instruction itself. So many arguments are on top, and are gone after it.
    fn write_inst(&mut self, steps: &Result<Vec<Step>, Error>, takes: usize) -> Result<(), Error> {
        self.stack.slots.truncate(self.stack.slots.len() - takes);
        match steps {
            Ok(steps) => self.steps.extend(steps.iter().cloned()),
            Err(error) => return Err(*error),
        }
        Ok(())
    }
}

fn gas_of_steps<'s>(steps: impl Iterator<Item = &'s Step>) -> usize {
    let gas = steps.map(|step| match step {
        Step::Command(command) => gas_of(command),
        Step::Shift(shift) => shift.gas(),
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
    Step::from(bare(op))
}

fn with_number(op: Op, number: i64) -> Step {
    let operands = vec![Operand::Number(number.into())];
    Step::from(Command { op, operands })
}

pub(crate) fn with_register(op: Op, register: u8) -> Step {
    Step::from(registered(op, register))
}

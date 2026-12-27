//! A function before its values get places: all that is the same however they are laid.
//!
//! A function is written several times to find a good order for its stack. What its
//! blocks read, what its instructions become and which registers it has to keep does
//! not change on the way, so it is found out once.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    vec::Vec,
};

use ltvm::{
    Below, Block, BlockId, Exit, Function, FunctionId, Immediate, Inst, Made, MethodId, Op,
    Signature, Target, Value,
};
use ltvm_asm::{Command, Data, Operand, control};

use crate::{
    command::{bare, call_with, mirrored, numbered, push_number, pushes_code, registered},
    error::Error,
    graph::Graph,
    live::{Live, Values},
    module::Cells,
    native::Natives,
    place::{Code, Step},
};

pub(crate) struct Subject<'a> {
    pub(crate) id: FunctionId,
    pub(crate) blocks: &'a [Block],
    pub(crate) graph: &'a Graph,
    pub(crate) natives: &'a Natives,
    live: Live,
    /// The instructions of each block.
    insts: Vec<Vec<Written<'a>>>,
    /// Those that end a block, for they give different values as they go well or not.
    last: BTreeMap<BlockId, Written<'a>>,
    reads: Vec<Reads>,
    /// The old `c0` of each loop that something may leave on its own.
    returns: BTreeMap<BlockId, Value>,
    /// The old `c2` of each handler, by the block of the handler and what it is
    /// given.
    handlers: Vec<(Target, Value)>,
    /// The handlers around each block, from the outer one in.
    around: Vec<Vec<HandlerId>>,
    /// The registers that the loops and the handlers around each block have kept.
    hidden: Vec<Vec<Value>>,
    /// Above all names that the function has.
    pub(crate) next_name: u32,
    /// What a `repeat` has left of a count, and so is surely a right one.
    checked: BTreeSet<Value>,
}

/// The place of a handler in the list of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HandlerId(usize);

/// An instruction and the steps that it becomes. Its arguments are on top then.
pub(crate) struct Written<'a> {
    pub(crate) inst: &'a Inst,
    pub(crate) steps: Result<Vec<Step>, Error>,
    /// The steps that do the same with its two arguments the other way round.
    pub(crate) turned: Option<Result<Vec<Step>, Error>>,
}

/// What is read in a block and after it, each with the place of the last instruction
/// that does so. Of what is read after all of them that is the greatest one.
pub(crate) struct Reads(Vec<(Value, usize)>);

/// What a caller must know of a function.
pub(crate) struct Callee {
    number: Option<i32>,
    /// Whether nothing but the results may be left on the stack after it.
    empties: bool,
}

/// What the instructions of a function speak of.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub(crate) id: FunctionId,
    pub(crate) callees: &'a [Callee],
    pub(crate) cells: &'a Cells,
}

impl<'a> Subject<'a> {
    pub(crate) fn new(
        blocks: &'a [Block],
        graph: &'a Graph,
        natives: &'a Natives,
        around: Around<'a>,
    ) -> Result<Self, Error> {
        let made = blocks.iter().flat_map(Block::makes);
        let insts = blocks.iter().map(|block| {
            let insts = block.body.iter().map(|inst| Written::new(inst, around));
            insts.collect()
        });
        let mut subject = Self {
            id: around.id,
            blocks,
            graph,
            natives,
            live: Live::new(blocks, graph),
            insts: insts.collect(),
            last: find_last(blocks, around),
            reads: Vec::new(),
            returns: BTreeMap::new(),
            handlers: Vec::new(),
            around: Vec::new(),
            hidden: Vec::new(),
            next_name: made.map(|value| value.0 + 1).max().unwrap_or(0),
            checked: find_checked(blocks, graph),
        };
        subject.hide_returns();
        subject.hide_handlers()?;
        let ids = (0..blocks.len()).map(BlockId);
        subject.hidden = ids.clone().map(|id| subject.find_hidden(id)).collect();
        subject.reads = ids.map(|id| subject.find_reads(id)).collect();
        Ok(subject)
    }

    /// Names the old `c0` of the loops that keep it, and keeps it alive all over their
    /// blocks.
    fn hide_returns(&mut self) {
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
    }

    /// The same for the old `c2` of the handlers.
    fn hide_handlers(&mut self) -> Result<(), Error> {
        self.around = self.blocks.iter().map(|_| Vec::new()).collect();
        for id in &self.graph.order {
            let mut around = Vec::new();
            for target in self.handlers_of(*id)? {
                let known = self.handlers.iter().position(|(own, _)| own == target);
                let place = known.unwrap_or(self.handlers.len());
                if known.is_none() {
                    let value = Value(self.next_name);
                    self.handlers.push((target.clone(), value));
                    self.next_name += 1;
                }
                let handler = HandlerId(place);
                self.live.keep(*id, self.old_handler(handler));
                around.push(handler);
            }
            if let Some(own) = self.around.get_mut(id.0) {
                *own = around;
            }
        }
        Ok(())
    }

    /// The handlers around a block, from the outer one in. An error in a handler
    /// goes to the handler of its own block.
    fn handlers_of(&self, id: BlockId) -> Result<Vec<&'a Target>, Error> {
        let mut found: Vec<&Target> = Vec::new();
        let mut next = self.block(id).handler.as_ref();
        while let Some(target) = next {
            let is_met = found.iter().any(|known| known.block == target.block);
            let body = self.graph.loops.get(&target.block);
            if is_met || body.is_some_and(|body| body.contains(&id)) {
                return Err(Error::EndlessHandler { function: self.id });
            }
            found.push(target);
            next = self.block(target.block).handler.as_ref();
        }
        found.reverse();
        Ok(found)
    }

    fn find_hidden(&self, id: BlockId) -> Vec<Value> {
        let loops = self.graph.loops_of(id).iter();
        let returns = loops.filter_map(|first| self.old_return(*first));
        let handlers = self.handlers_around(id).iter();
        let handlers = handlers.map(|handler| self.old_handler(*handler));
        returns.chain(handlers).collect()
    }

    fn find_reads(&self, id: BlockId) -> Reads {
        let block = self.block(id);
        let hidden = self.hidden_in(id).iter().copied();
        let handed = block.ways().flat_map(|way| {
            let args = way.target.args.iter().copied();
            self.live.before(way.target.block).iter().chain(args)
        });
        let later = block.exit.reads().into_iter().chain(hidden).chain(handed);
        let insts = block.body.iter().enumerate();
        let own = insts.flat_map(|(place, inst)| inst.args.iter().map(move |arg| (*arg, place)));
        Reads::new(later.map(|value| (value, usize::MAX)).chain(own).collect())
    }

    pub(crate) fn block(&self, id: BlockId) -> &'a Block {
        self.blocks.get(id.0).expect("a way leads to a block")
    }

    pub(crate) fn insts_of(&self, id: BlockId) -> &[Written<'a>] {
        self.insts.get(id.0).map_or(&[], Vec::as_slice)
    }

    /// The instruction that such a block ends with.
    pub(crate) fn last_of(&self, id: BlockId) -> &Written<'a> {
        let last = self.last.get(&id);
        last.expect("the block ends with an instruction")
    }

    pub(crate) fn reads_of(&self, id: BlockId) -> &Reads {
        self.reads.get(id.0).expect("every block has its reads")
    }

    /// What must be there as the block starts, without its parameters.
    pub(crate) fn live_before(&self, id: BlockId) -> &Values {
        self.live.before(id)
    }

    pub(crate) fn handlers_around(&self, id: BlockId) -> &[HandlerId] {
        self.around.get(id.0).map_or(&[], Vec::as_slice)
    }

    /// Any way out of the block may need them.
    pub(crate) fn hidden_in(&self, id: BlockId) -> &[Value] {
        self.hidden.get(id.0).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn handler(&self, HandlerId(place): HandlerId) -> &Target {
        let (target, _) = self.handlers.get(place).expect("the handler is listed");
        target
    }

    pub(crate) fn old_handler(&self, HandlerId(place): HandlerId) -> Value {
        let (_, value) = self.handlers.get(place).expect("the handler is listed");
        *value
    }

    pub(crate) fn old_return(&self, first: BlockId) -> Option<Value> {
        self.returns.get(&first).copied()
    }

    pub(crate) fn is_checked(&self, count: Value) -> bool {
        self.checked.contains(&count)
    }

    /// Whether some of the ways need the value from the block.
    pub(crate) fn is_needed_on(&self, id: BlockId, ways: [&Target; 2], value: Value) -> bool {
        let needs = |target: &&Target| {
            self.live.before(target.block).contains(value) || target.args.contains(&value)
        };
        self.hidden_in(id).contains(&value) || ways.iter().any(needs)
    }
}

impl<'a> Written<'a> {
    fn new(inst: &'a Inst, around: Around<'_>) -> Self {
        let turned = mirrored(inst.op).filter(|_| inst.args.len() == 2);
        Self {
            inst,
            steps: around.steps_of(inst, inst.op),
            turned: turned.map(|op| around.steps_of(inst, op)),
        }
    }
}

impl Reads {
    /// Of several places of a value the last one counts.
    fn new(mut reads: Vec<(Value, usize)>) -> Self {
        reads.sort_unstable_by(|one, other| other.cmp(one));
        reads.dedup_by_key(|(value, _)| *value);
        reads.reverse();
        Self(reads)
    }

    pub(crate) fn is_read_after(&self, value: Value, place: usize) -> bool {
        let found = self.0.binary_search_by_key(&value, |(own, _)| *own);
        let last = found.ok().and_then(|found| self.0.get(found));
        last.is_some_and(|(_, last)| *last > place)
    }

    /// Whether anything from the block on reads it.
    pub(crate) fn contains(&self, value: Value) -> bool {
        self.0.binary_search_by_key(&value, |(own, _)| *own).is_ok()
    }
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

impl Around<'_> {
    /// What the instruction becomes, or another one in its place that takes the same.
    pub(crate) fn steps_of(self, inst: &Inst, op: Op) -> Result<Vec<Step>, Error> {
        match inst.immediates.as_slice() {
            [Immediate::Function(id)] if pushes_code(inst) => {
                Ok([Step::Push(Code::Function(*id))].into())
            }
            [Immediate::Function(id)] if inst.op == control::CALLREF => self.call_code(*id, inst),
            [Immediate::Function(id)] => {
                let calls = self.call(*id, inst)?;
                Ok(calls.into_iter().map(Step::from).collect())
            }
            immediates => {
                let operands = immediates.iter().map(|part| self.operand(part));
                let operands = operands.collect();
                Ok([Step::Command(Rc::new(Command { op, operands }))].into())
            }
        }
    }

    /// Code that may empty the stack is called with no more than it takes.
    fn call_code(self, id: FunctionId, inst: &Inst) -> Result<Vec<Step>, Error> {
        let callee = self.callees.get(id.0);
        if callee.is_none_or(|callee| !callee.empties) {
            return Ok([Step::Call(id)].into());
        }
        let calls = call_with(inst.args.len(), Some(inst.results.len()));
        let calls = calls.ok_or(Error::StackTooDeep { function: self.id })?;
        let push = Step::Push(Code::Function(id));
        let calls = calls.into_iter().map(Step::from);
        Ok([push].into_iter().chain(calls).collect())
    }

    /// A number that is too great for `calldict`, or negative, goes to `c3` over
    /// the stack.
    fn call(self, id: FunctionId, inst: &Inst) -> Result<Vec<Command>, Error> {
        let callee = self.callees.get(id.0);
        let callee = callee.filter(|callee| callee.number.is_some());
        let callee = callee.ok_or(Error::WrongCall { function: id })?;
        let number = callee.number.unwrap_or_default();
        let is_short = (0..=0x3FFF).contains(&number);
        let find = match number {
            0..=0xFF if !callee.empties => return Ok([numbered(control::CALLDICT, number)].into()),
            _ if is_short && !callee.empties => {
                return Ok([numbered(control::CALLDICT_LONG, number)].into());
            }
            _ if is_short => [numbered(control::PREPAREDICT, number)].to_vec(),
            _ => [push_number(number), registered(control::PUSHCTR, 3)].to_vec(),
        };
        let call = if callee.empties {
            // The method finds its number above its values.
            let calls = call_with(inst.args.len() + 1, Some(inst.results.len()));
            calls.ok_or(Error::StackTooDeep { function: self.id })?
        } else {
            [bare(control::EXECUTE)].into()
        };
        Ok(find.into_iter().chain(call).collect())
    }

    fn operand(self, immediate: &Immediate) -> Operand {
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
}

/// The instructions that end blocks.
fn find_last<'a>(blocks: &'a [Block], around: Around<'_>) -> BTreeMap<BlockId, Written<'a>> {
    let last = (0..).map(BlockId).zip(blocks);
    let last = last.filter_map(|(id, block)| match &block.exit {
        Exit::Either { inst, .. } => Some((id, Written::new(inst, around))),
        Exit::Return(_)
        | Exit::ReturnOnly(_)
        | Exit::ReturnAlt(_)
        | Exit::Throw { .. }
        | Exit::Jump(_)
        | Exit::Branch { .. }
        | Exit::Repeat { .. }
        | Exit::Method { .. }
        | Exit::Run { .. }
        | Exit::Unreachable
        | Exit::Unknown { .. } => None,
    });
    last.collect()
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

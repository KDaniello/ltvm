//! Of what kind the values of a module are.
//!
//! The bytecode does not tell it, and the machine finds out only as it runs. But
//! most values come from an instruction that gives one kind and no other, so the
//! kind can be followed from there:
//!
//! ```text
//! b0(v0):                    v0: cell       this is what every caller gives
//!     v1 = ctos v0           v1: slice
//!     v2, v3 = ldu v1, 32    v2: int, v3: slice
//!     jump b1(v2)
//! b1(v4):                    v4: int        all that ever comes here
//! ```
//!
//! # What to rely on
//!
//! A type tells every kind that the value can be of. It may name one that never
//! comes, but never leaves out one that does. So `any` means that nothing is
//! known, and not that something is wrong.
//!
//! A type follows from where the value comes from, not from what is done with
//! it: `add v5, v6` does not make `v5` a number. The contract may look first
//! whether `v5` is null, and add only if it is not.
//!
//! # What never runs
//!
//! Nothing comes after an instruction that is sure to fail. In the branch for a
//! key that is not in the dictionary the flag is zero, and so all after
//! `throwifnot` is left out. What is left out has no type at all.
//!
//! # Who runs a function
//!
//! Only runs that the network makes count:
//!
//! | Function                                     | What it gets               |
//! |----------------------------------------------|----------------------------|
//! | the entry, and methods 0 and -1 through it   | what a message brings      |
//! | method -2                                    | what the clock brings      |
//! | a method that nobody calls inside            | anything: it is asked      |
//! | an entry that does more than find a method   | anything, and a number     |
//! | code that becomes a value                    | anything                   |
//! | the others                                   | what the calls inside give |
//!
//! Where the contract runs code that is not known, that code can call any method
//! and write any global variable. Then these can be anything.
//!
//! # Global variables
//!
//! One holds null until it is written, and what is written to it anywhere in the
//! contract after that. Most contracts read their storage into them first, so it
//! is also followed which of them are sure to be written:
//!
//! ```text
//! setglob v5, 1       v5: int
//! v6 = getglob 1      v6: int              and not `int or null`
//! ```

use alloc::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm_asm::{Change, Control, Effect, Op, Register, Type, context, control};

use crate::{
    block::{Block, BlockId, ErrorCode, Exit, Made, Reason, Target, Value, Way},
    fault::{InstId, Place, Spot},
    flow::Flow,
    inst::{Immediate, Inst},
    module::{Coverage, Draft, Function, FunctionId, Module},
    places::Places,
    shape::{Shape, tuple_results},
};

/// What a message brings: the balance, the coins of the message, the message
/// and its body.
const BY_MESSAGE: [Type; 4] = [Type::INT, Type::INT, Type::CELL, Type::SLICE];
/// What the clock brings: the balance, the address as a number, and whether it
/// is the end of the block.
const BY_CLOCK: [Type; 3] = [Type::INT, Type::INT, Type::INT];

/// These read a field of the tuple that the machine puts into `c7`, whatever is
/// there.
const FROM_CONTEXT: [Op; 29] = [
    context::NOW,
    context::BLOCKLT,
    context::LTIME,
    context::PREVBLOCKSINFOTUPLE,
    context::PREVMCBLOCKS,
    context::PREVKEYBLOCK,
    context::PREVMCBLOCKS_100,
    context::MYADDR,
    context::MYCODE,
    context::BALANCE,
    context::STORAGEFEES,
    context::DUEPAYMENT,
    context::GETPRECOMPILEDGAS,
    context::INCOMINGVALUE,
    context::INMSGPARAMS,
    context::INMSG_BOUNCE,
    context::INMSG_BOUNCED,
    context::INMSG_SRC,
    context::INMSG_FWDFEE,
    context::INMSG_LT,
    context::INMSG_UTIME,
    context::INMSG_ORIGVALUE,
    context::INMSG_VALUE,
    context::INMSG_VALUEEXTRA,
    context::INMSG_STATEINIT,
    context::CONFIGROOT,
    context::CONFIGDICT,
    context::UNPACKEDCONFIGTUPLE,
    context::RANDSEED,
];

/// The type of every value of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Types {
    functions: Vec<Facts>,
}

/// An instruction or an exit that fails whenever it runs: a value it takes is
/// never of the right kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clash {
    pub place: Place,
    /// Which of the values that are read there.
    pub index: usize,
    pub wants: Type,
    pub gets: Type,
}

/// What is known of one function.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Facts {
    places: Places,
    values: Vec<Shape>,
    /// The blocks that are ever reached.
    reached: BTreeMap<BlockId, Reached>,
    /// None if it never comes back.
    returns: Option<Returns>,
    /// What was written as `c7` was put into a value.
    saved: BTreeMap<Value, Written>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reached {
    /// The step at which it stops: an instruction that is sure to fail, or the
    /// exit, which is the last one.
    stop: usize,
    /// As the block starts.
    written: Written,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Returns {
    values: Vec<Shape>,
    written: Written,
}

/// The global variables that are sure to be written, one bit for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Written(u32);

/// The facts as they grow from nothing until all that flows is in them.
struct Search<'a> {
    draft: &'a Draft,
    /// For each function, its blocks as they are reached.
    orders: &'a [Vec<BlockId>],
    facts: Vec<Facts>,
    globals: Globals,
    is_open: bool,
    /// The functions whose facts may still grow.
    left: BTreeSet<FunctionId>,
    callers: BTreeMap<FunctionId, BTreeSet<FunctionId>>,
}

/// What the tuple in `c7` holds.
enum Globals {
    /// The context of the run in the first place, and in the others what
    /// `setglob` puts there or null.
    Kept(BTreeMap<i64, Shape>),
    /// Anything: it is written in ways that are not followed.
    Lost,
}

/// A function that is gone over.
struct Subject<'a> {
    id: FunctionId,
    blocks: &'a [Block],
    /// When each block has its turn. None if it is never reached.
    turns: Vec<Option<usize>>,
}

/// A way through one block.
struct Walk {
    id: FunctionId,
    written: Written,
    /// What was written at any time on this way. An error can come at each.
    least: Written,
    /// The numbers that the block itself has pushed.
    numbers: BTreeMap<Value, i64>,
}

/// What an instruction gives.
enum Gives {
    Shapes(Vec<Shape>),
    /// What the table tells.
    AsWritten,
    /// It calls a function that does not come back.
    Nothing,
}

/// Whether the machine goes on after a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Next,
    /// It never does, or it is not known yet that it can.
    Nothing,
}

impl Types {
    #[must_use]
    pub fn find(module: &Module) -> Self {
        let draft = module.draft();
        let orders = draft.functions.iter().map(|function| {
            let flow = Flow::new(&function.blocks);
            flow.order().to_vec()
        });
        let orders: Vec<Vec<BlockId>> = orders.collect();
        let mut search = Search::new(draft, &orders);
        search.start();
        loop {
            while let Some(id) = search.left.pop_first() {
                search.follow(id);
            }
            search.ask_unreached();
            if search.left.is_empty() {
                break;
            }
        }
        Self {
            functions: search.facts,
        }
    }

    /// Every kind that the value can be of. [`Type::NEVER`] if there is no such
    /// value, or if nothing ever comes to where it is made.
    #[must_use]
    pub fn of(&self, function: FunctionId, value: Value) -> Type {
        let facts = self.functions.get(function.0);
        facts.map_or(Type::NEVER, |facts| facts.kind(value))
    }

    /// Everything that is reached and then sure to fail. The module is still
    /// right: a contract may fail on purpose.
    #[must_use]
    pub fn clashes(&self, module: &Module) -> Vec<Clash> {
        let mut clashes = Vec::new();
        for ((id, function), facts) in functions(module.draft()).zip(&self.functions) {
            for (block, Reached { stop, .. }) in &facts.reached {
                let Some(Block { body, exit, .. }) = function.blocks.get(block.0) else {
                    continue;
                };
                let (spot, args, wants) = match body.get(*stop) {
                    Some(inst) => (Spot::Inst(InstId(*stop)), inst.args.clone(), wants_of(inst)),
                    None => (Spot::Exit, exit.reads(), exit_wants(exit)),
                };
                let place = Place::Block(id, *block, spot);
                clashes.extend(facts.clashes(place, &args, &wants));
            }
        }
        clashes
    }
}

impl Facts {
    /// Nothing is known yet.
    fn new(function: &Function) -> Self {
        let places = Places::new(&function.blocks);
        Self {
            values: vec![Shape::NEVER; places.count()],
            places,
            reached: BTreeMap::new(),
            returns: None,
            saved: BTreeMap::new(),
        }
    }

    fn shape(&self, value: Value) -> &Shape {
        let place = self.places.of(value);
        let shape = place.and_then(|place| self.values.get(place));
        shape.unwrap_or(&Shape::NEVER)
    }

    fn kind(&self, value: Value) -> Type {
        self.shape(value).kind()
    }

    /// Whether that is anything new.
    fn raise(&mut self, value: Value, shape: &Shape) -> bool {
        let place = self.places.of(value);
        let own = place.and_then(|place| self.values.get_mut(place));
        own.is_some_and(|own| own.join(shape))
    }

    /// Whether every value can be of a kind that is wanted. Not so either if
    /// nothing is known to come there yet.
    fn fit(&self, args: &[Value], wants: &[Type]) -> bool {
        let fits = |(arg, wants): (&Value, &Type)| self.kind(*arg).and(*wants) != Type::NEVER;
        args.iter().zip(wants).all(fits)
    }

    fn clashes(&self, place: Place, args: &[Value], wants: &[Type]) -> Vec<Clash> {
        let clash = |(index, (arg, wants)): (usize, (&Value, &Type))| {
            let (gets, wants) = (self.kind(*arg), *wants);
            (gets.and(wants) == Type::NEVER).then_some(Clash {
                place,
                index,
                wants,
                gets,
            })
        };
        let pairs = args.iter().zip(wants).enumerate();
        pairs.filter_map(clash).collect()
    }
}

impl Written {
    const NOTHING: Self = Self(0);

    fn with(self, index: i64) -> Self {
        Self(self.0 | Self::bit(index))
    }

    fn has(self, index: i64) -> bool {
        self.0 & Self::bit(index) != 0
    }

    /// What is written on the one way and on the other.
    fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// No instruction names a variable over 31.
    fn bit(index: i64) -> u32 {
        let index = u32::try_from(index).ok();
        index.and_then(|index| 1u32.checked_shl(index)).unwrap_or(0)
    }
}

impl<'a> Search<'a> {
    fn new(draft: &'a Draft, orders: &'a [Vec<BlockId>]) -> Self {
        let mut callers: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (id, function) in functions(draft) {
            for called in insts(function).filter_map(Inst::called) {
                callers.entry(called).or_default().insert(id);
            }
        }
        let is_lost = draft.functions.iter().any(loses_globals);
        Self {
            draft,
            orders,
            facts: draft.functions.iter().map(Facts::new).collect(),
            globals: if is_lost {
                Globals::Lost
            } else {
                Globals::Kept(BTreeMap::new())
            },
            is_open: false,
            left: BTreeSet::new(),
            callers,
        }
    }

    /// Gives every function what comes to it from outside.
    fn start(&mut self) {
        let draft = self.draft;
        if draft.coverage == Coverage::Partial {
            self.open();
        }
        let entry = draft.functions.first();
        let dispatches = entry.is_some_and(Function::is_dispatcher);
        let entry = if dispatches { &BY_MESSAGE[..] } else { &[] };
        self.run(FunctionId(0), &[entry, &[Type::INT]].concat());
        for (id, function) in functions(draft) {
            match function.method.map(|method| method.0) {
                Some(0 | -1) if dispatches => self.run(id, &BY_MESSAGE),
                Some(-2) if dispatches => {
                    self.run(id, &BY_CLOCK);
                    self.run(FunctionId(0), &[&BY_CLOCK[..], &[Type::INT]].concat());
                }
                // The entry hands on to them what it gets.
                Some(-2..=0) | None => {}
                Some(_) if self.callers.contains_key(&id) => {}
                Some(_) => self.run(id, &[]),
            }
        }
    }

    /// A method that is called only where nothing ever comes can still be asked.
    fn ask_unreached(&mut self) {
        for (id, function) in functions(self.draft) {
            let is_reached = self
                .facts
                .get(id.0)
                .is_some_and(|facts| !facts.reached.is_empty());
            if function.method.is_some() && !is_reached {
                self.run(id, &[]);
            }
        }
    }

    /// Code runs that is not here. It can do whatever the machine lets it.
    fn open(&mut self) {
        if self.is_open {
            return;
        }
        self.is_open = true;
        self.globals = Globals::Lost;
        for (id, function) in functions(self.draft) {
            if function.method.is_some() || id == FunctionId(0) {
                self.run(id, &[]);
            }
            self.left.insert(id);
        }
    }

    /// Runs a function from outside, where only kinds are known.
    fn run(&mut self, id: FunctionId, kinds: &[Type]) {
        let shapes: Vec<Shape> = kinds.iter().copied().map(Shape::new).collect();
        self.give(id, &shapes, Written::NOTHING);
    }

    /// Runs a function with these values, the last one on top. What lies under
    /// them can be anything.
    fn give(&mut self, id: FunctionId, shapes: &[Shape], written: Written) {
        let draft = self.draft;
        let blocks = draft.functions.get(id.0).map(|function| &function.blocks);
        let Some(first) = blocks.and_then(|blocks| blocks.first()) else {
            return;
        };
        let mut is_new = self.reach(id, BlockId(0), written);
        let unknown = Shape::new(Type::ANY);
        let shapes = shapes.iter().rev().chain(core::iter::repeat(&unknown));
        for (param, shape) in first.params.iter().rev().zip(shapes) {
            is_new |= self.raise(id, *param, shape);
        }
        if is_new {
            self.left.insert(id);
        }
    }

    /// Goes over the reached blocks of a function once. A block has its turn
    /// after all that lead to it, so only a way back asks for one more time.
    fn follow(&mut self, id: FunctionId) {
        let (draft, orders) = (self.draft, self.orders);
        let function = draft.functions.get(id.0);
        let Some((function, order)) = function.zip(orders.get(id.0)) else {
            return;
        };
        let mut turns = vec![None; function.blocks.len()];
        for (turn, block) in order.iter().enumerate() {
            if let Some(own) = turns.get_mut(block.0) {
                *own = Some(turn);
            }
        }
        let blocks = &function.blocks;
        let subject = Subject { id, blocks, turns };
        for place in order {
            self.follow_block(&subject, *place);
        }
    }

    fn follow_block(&mut self, subject: &Subject<'_>, place: BlockId) {
        let id = subject.id;
        let reached = self
            .facts
            .get(id.0)
            .and_then(|facts| facts.reached.get(&place));
        let Some((block, reached)) = subject.blocks.get(place.0).zip(reached.copied()) else {
            return;
        };
        let mut walk = Walk {
            id,
            written: reached.written,
            least: reached.written,
            numbers: BTreeMap::new(),
        };
        let mut insts = block.body.iter();
        let stop = insts.position(|inst| self.follow_inst(&mut walk, inst) == After::Nothing);
        self.stop_at(id, place, stop.unwrap_or(block.body.len()));
        if stop.is_none() && self.fit(id, &block.exit.reads(), &exit_wants(&block.exit)) {
            self.follow_exit(&walk, &block.exit);
            for way in block.exit_ways() {
                self.follow_way(subject, place, &way, walk.written);
            }
        }
        if let Some(target) = &block.handler {
            let made = Made::Last;
            self.follow_way(subject, place, &Way { target, made }, walk.least);
        }
    }

    fn follow_inst(&mut self, walk: &mut Walk, inst: &Inst) -> After {
        let id = walk.id;
        let top = inst
            .args
            .last()
            .and_then(|top| walk.numbers.get(top))
            .copied();
        if !self.fit(id, &inst.args, &wants_of(inst)) || is_failure(inst, top) {
            return After::Nothing;
        }
        if let ([result], Some(number)) = (inst.results.as_slice(), inst.pushed_number()) {
            walk.numbers.insert(*result, number);
        }
        self.run_code(walk, inst);
        match self.gives(walk, inst, top) {
            Gives::Shapes(shapes) => {
                for (result, shape) in inst.results.iter().zip(&shapes) {
                    self.raise(id, *result, shape);
                }
            }
            Gives::AsWritten => {
                for (result, kind) in inst.results.iter().zip(&*gives_of(inst)) {
                    self.raise(id, *result, &Shape::new(*kind));
                }
            }
            Gives::Nothing => return After::Nothing,
        }
        self.write(walk, inst);
        walk.least = walk.least.and(walk.written);
        After::Next
    }

    /// Runs the functions that the instruction names, now or at any time later.
    fn run_code(&mut self, walk: &Walk, inst: &Inst) {
        if let Some(called) = inst.called() {
            let shapes = self.shapes(walk.id, &inst.args);
            self.give(called, &shapes, walk.written);
            return;
        }
        for constant in &inst.immediates {
            if let Immediate::Function(used) = constant {
                self.run(*used, &[]);
            }
        }
    }

    /// Follows what the instruction does to `c7`.
    fn write(&mut self, walk: &mut Walk, inst: &Inst) {
        let id = walk.id;
        let is_tuple = register_type(inst) == Type::TUPLE;
        if let Some(called) = inst.called() {
            let returns = self
                .facts
                .get(called.0)
                .and_then(|facts| facts.returns.as_ref());
            let written = returns.map_or(Written::NOTHING, |returns| returns.written);
            walk.written = walk.written.or(written);
        } else if let ([value], Some(index)) = (inst.args.as_slice(), written_global(inst)) {
            let shape = self.shape(id, *value);
            self.write_global(index, &shape);
            walk.written = walk.written.with(index);
        } else if let ([value], true) = (inst.results.as_slice(), is_tuple) {
            if let Some(facts) = self.facts.get_mut(id.0) {
                facts.saved.insert(*value, walk.written);
            }
        } else if let ([value], true) = (inst.args.as_slice(), is_tuple) {
            let facts = self.facts.get(id.0);
            let saved = facts.and_then(|facts| facts.saved.get(value).copied());
            // It was saved after the function had started.
            let start = facts.and_then(|facts| facts.reached.get(&BlockId(0)));
            let start = start.map_or(Written::NOTHING, |start| start.written);
            walk.written = saved.unwrap_or(start);
        }
    }

    /// What the instruction gives, as far as it is known by now.
    fn gives(&self, walk: &Walk, inst: &Inst, top: Option<i64>) -> Gives {
        let results = inst.results.len();
        if let Globals::Lost = self.globals
            && FROM_CONTEXT.contains(&inst.op)
        {
            return Gives::Shapes(vec![Shape::new(Type::ANY); results]);
        }
        if let Some(called) = inst.called() {
            let facts = self.facts.get(called.0);
            let returns = facts.and_then(|facts| facts.returns.as_ref());
            return returns.map_or(Gives::Nothing, |returns| {
                Gives::Shapes(returns.values.clone())
            });
        }
        if let Some(index) = read_global(inst) {
            return Gives::Shapes(vec![self.read_global(index, walk.written)]);
        }
        if let [_, one, other] = inst.args.as_slice()
            && [control::CONDSEL, control::CONDSELCHK].contains(&inst.op)
        {
            let mut either = self.shape(walk.id, *one);
            either.join(&self.shape(walk.id, *other));
            return Gives::Shapes(vec![either]);
        }
        let index = match inst.immediates.as_slice() {
            [Immediate::Number(index)] => index.to_i64(),
            _ => top,
        };
        let index = index.and_then(|index| usize::try_from(index).ok());
        let args = || self.shapes(walk.id, &inst.args);
        let known = tuple_results(inst.op, args, index, results);
        known.map_or(Gives::AsWritten, Gives::Shapes)
    }

    fn follow_exit(&mut self, walk: &Walk, exit: &Exit) {
        match exit {
            Exit::Return(values) | Exit::ReturnOnly(values) => self.give_back(walk, values),
            Exit::Method { values, .. } => self.give_methods(walk, values),
            Exit::Run { then, .. } => {
                self.open();
                if let Some(then) = then {
                    self.run(*then, &[]);
                }
            }
            Exit::Unknown { reason, .. } => match reason {
                // Nothing comes after it: it fails.
                Reason::EmptyStack => {}
                Reason::UnknownInstruction
                | Reason::UndescribedInstruction(_)
                | Reason::UnknownJump
                | Reason::TooLarge => self.open(),
            },
            Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Jump(_)
            | Exit::Branch { .. }
            | Exit::Repeat { .. }
            | Exit::Either { .. }
            | Exit::Unreachable => {}
        }
    }

    fn give_back(&mut self, walk: &Walk, values: &[Value]) {
        let id = walk.id;
        let mut returns = Returns {
            values: self.shapes(id, values),
            written: walk.written,
        };
        let Some(facts) = self.facts.get_mut(id.0) else {
            return;
        };
        if let Some(known) = &facts.returns {
            for (shape, known) in returns.values.iter_mut().zip(&known.values) {
                shape.join(known);
            }
            returns.written = returns.written.and(known.written);
        }
        let returns = Some(returns);
        if facts.returns != returns {
            facts.returns = returns;
            let callers = self.callers.get(&id).into_iter().flatten();
            self.left.extend(callers);
        }
    }

    /// Any method may be the one. That of an entry that does nothing else is
    /// told by who runs it.
    fn give_methods(&mut self, walk: &Walk, values: &[Value]) {
        let draft = self.draft;
        let entry = draft.functions.first();
        if walk.id == FunctionId(0) && entry.is_some_and(Function::is_dispatcher) {
            return;
        }
        let shapes = self.shapes(walk.id, values);
        for (method, function) in functions(draft) {
            if function.method.is_some() {
                self.give(method, &shapes, walk.written);
            }
        }
    }

    /// Gives the parameters of a block what comes to them on one way.
    fn follow_way(
        &mut self,
        subject: &Subject<'_>,
        from: BlockId,
        way: &Way<&Target>,
        written: Written,
    ) {
        let Subject { id, blocks, turns } = subject;
        let Way { target, made } = way;
        let Some((from_block, block)) = blocks.get(from.0).zip(blocks.get(target.block.0)) else {
            return;
        };
        let mut shapes = self.shapes(*id, &target.args);
        match made {
            Made::Nothing => {}
            Made::First => shapes.insert(0, Shape::new(Type::INT)),
            Made::Last => shapes.extend(made_by(from_block, target).into_iter().map(Shape::new)),
        }
        let mut is_new = self.reach(*id, target.block, written);
        for (param, shape) in block.params.iter().zip(&shapes) {
            is_new |= self.raise(*id, *param, shape);
        }
        if is_new && turns.get(target.block.0) <= turns.get(from.0) {
            self.left.insert(*id);
        }
    }

    fn read_global(&self, index: i64, written: Written) -> Shape {
        let Globals::Kept(known) = &self.globals else {
            return Shape::new(Type::ANY);
        };
        let mut shape = known.get(&index).cloned().unwrap_or(Shape::NEVER);
        if !written.has(index) {
            shape.join(&Shape::new(Type::NULL));
        }
        shape
    }

    fn write_global(&mut self, index: i64, shape: &Shape) {
        let Globals::Kept(known) = &mut self.globals else {
            return;
        };
        if known.entry(index).or_insert(Shape::NEVER).join(shape) {
            let reads =
                |function: &Function| insts(function).any(|inst| read_global(inst) == Some(index));
            let readers = functions(self.draft).filter(|(_, function)| reads(function));
            self.left.extend(readers.map(|(id, _)| id));
        }
    }

    fn fit(&self, id: FunctionId, args: &[Value], wants: &[Type]) -> bool {
        self.facts
            .get(id.0)
            .is_some_and(|facts| facts.fit(args, wants))
    }

    fn shape(&self, id: FunctionId, value: Value) -> Shape {
        self.facts
            .get(id.0)
            .map_or(Shape::NEVER, |facts| facts.shape(value).clone())
    }

    fn shapes(&self, id: FunctionId, values: &[Value]) -> Vec<Shape> {
        values.iter().map(|value| self.shape(id, *value)).collect()
    }

    /// Whether that is anything new.
    fn reach(&mut self, id: FunctionId, block: BlockId, written: Written) -> bool {
        let Some(facts) = self.facts.get_mut(id.0) else {
            return false;
        };
        let known = facts.reached.get(&block).copied();
        let reached = Reached {
            stop: known.map_or(0, |known| known.stop),
            written: known.map_or(written, |known| known.written.and(written)),
        };
        facts.reached.insert(block, reached) != Some(reached)
    }

    fn stop_at(&mut self, id: FunctionId, block: BlockId, stop: usize) {
        let facts = self.facts.get_mut(id.0);
        if let Some(reached) = facts.and_then(|facts| facts.reached.get_mut(&block)) {
            reached.stop = stop;
        }
    }

    /// Whether that is anything new.
    fn raise(&mut self, id: FunctionId, value: Value, shape: &Shape) -> bool {
        let facts = self.facts.get_mut(id.0);
        facts.is_some_and(|facts| facts.raise(value, shape))
    }
}

fn functions(draft: &Draft) -> impl Iterator<Item = (FunctionId, &Function)> {
    let functions = draft.functions.iter().enumerate();
    functions.map(|(place, function)| (FunctionId(place), function))
}

fn insts(function: &Function) -> impl Iterator<Item = &Inst> {
    function.blocks.iter().flat_map(|block| &block.body)
}

/// Whether the function writes `c7` in a way that is not followed. To put back
/// what was there before is no such way: that is how a contract undoes what it
/// did until an error, and it brings no new values.
fn loses_globals(function: &Function) -> bool {
    insts(function).any(|inst| {
        let is_other = |value: &Value| !is_saved_tuple(function, *value);
        inst.op == context::SETGLOBVAR
            || inst.op == control::POPCTR
                && register_type(inst) == Type::TUPLE
                && inst.args.iter().any(is_other)
    })
}

/// Whether the value is `c7` as it was at some time before, on every way it can
/// come.
fn is_saved_tuple(function: &Function, value: Value) -> bool {
    let mut seen = BTreeSet::new();
    let mut left = vec![value];
    while let Some(value) = left.pop() {
        if !seen.insert(value) {
            continue;
        }
        let maker = insts(function).find(|inst| inst.results.contains(&value));
        if maker.is_some_and(|inst| inst.op == control::PUSHCTR) {
            continue;
        }
        let Some(comes) = comes_from(function, value) else {
            return false;
        };
        left.extend(comes);
    }
    true
}

/// All that a parameter of a block gets on the ways to it. None if it is no such
/// value, or if the caller or an exit makes it.
fn comes_from(function: &Function, value: Value) -> Option<Vec<Value>> {
    let mut blocks = function.blocks.iter().enumerate().skip(1);
    let place = |block: &Block| block.params.iter().position(|param| *param == value);
    let (home, index) = blocks.find_map(|(home, block)| Some((home, place(block)?)))?;
    let ways = function.blocks.iter().flat_map(Block::ways);
    let ways = ways.filter(|way| way.target.block == BlockId(home));
    ways.map(|way| {
        let named = match way.made {
            Made::Nothing | Made::Last => Some(index),
            Made::First => index.checked_sub(1),
        };
        way.target.args.get(named?).copied()
    })
    .collect()
}

/// Whether the instruction looks only at a number, and that number makes it
/// fail.
fn is_failure(inst: &Inst, top: Option<i64>) -> bool {
    let throws_if = inst.throws_if().zip(top);
    throws_if.is_some_and(|(throws_if, top)| throws_if == (top != 0))
}

fn read_global(inst: &Inst) -> Option<i64> {
    inst.number_of(context::GETGLOB)
}

fn written_global(inst: &Inst) -> Option<i64> {
    inst.number_of(context::SETGLOB)
}

/// What the register holds that the instruction names. The machine lets nothing
/// else into it.
fn register_type(inst: &Inst) -> Type {
    match inst.immediates.as_slice() {
        [Immediate::Register(Register(0..=3))] => Type::CONT,
        [Immediate::Register(Register(4 | 5))] => Type::CELL,
        [Immediate::Register(Register(7))] => Type::TUPLE,
        _ => Type::ANY,
    }
}

/// What a way gives to the last parameters of the block it leads to.
fn made_by(from: &Block, target: &Target) -> Vec<Type> {
    let is_handler = from
        .handler
        .as_ref()
        .is_some_and(|handler| core::ptr::eq(handler, target));
    if is_handler {
        // What was thrown, and the code of the error.
        return vec![Type::ANY, Type::INT];
    }
    let Exit::Either { inst, yes, .. } = &from.exit else {
        return Vec::new();
    };
    let Effect::Either {
        yes: more,
        no: less,
        ..
    } = inst.op.effect()
    else {
        return Vec::new();
    };
    let is_yes = core::ptr::eq(yes, target);
    if is_yes { more } else { less }.to_vec()
}

/// What an instruction gives, by the table alone.
fn gives_of(inst: &Inst) -> Cow<'static, [Type]> {
    let results = inst.results.len();
    let gives = match inst.op.effect() {
        Effect::Fixed { gives, .. } | Effect::Gathered { gives, .. } => return gives.into(),
        Effect::Counted { gives, .. } => vec![gives.each; results],
        Effect::Control(Control::PushRegister) => vec![register_type(inst)],
        Effect::Control(Control::PushDictionary) => vec![Type::CELL, Type::INT],
        Effect::Control(
            Control::PushCode(_) | Control::Change(Change::WriteRegister | Change::Join(_)),
        ) => vec![Type::CONT],
        Effect::Control(_)
        | Effect::Either { .. }
        | Effect::Nulls { .. }
        | Effect::Moves(_)
        | Effect::Undescribed => vec![Type::ANY; results],
    };
    gives.into()
}

/// What an instruction takes. Of a call nothing is told: the function may never
/// look at what it gets.
fn wants_of(inst: &Inst) -> Cow<'static, [Type]> {
    let wants = match inst.op.effect() {
        Effect::Fixed { takes, .. } | Effect::Either { takes, .. } => return takes.into(),
        Effect::Counted { takes, .. } => vec![takes.each; inst.args.len()],
        Effect::Gathered { under, each, .. } => {
            let count = inst.args.len().saturating_sub(under.len() + 1);
            [under, &vec![each; count], &[Type::INT]].concat()
        }
        Effect::Control(Control::PopRegister) => vec![register_type(inst)],
        Effect::Control(Control::Change(Change::WriteRegister)) => {
            vec![register_type(inst), Type::CONT]
        }
        Effect::Control(Control::Change(Change::Join(_))) => vec![Type::CONT, Type::CONT],
        Effect::Control(_) | Effect::Nulls { .. } | Effect::Moves(_) | Effect::Undescribed => {
            Vec::new()
        }
    };
    wants.into()
}

/// The same for all that an exit reads.
fn exit_wants(exit: &Exit) -> Cow<'static, [Type]> {
    let after = |values: &[Value], last| {
        let mut wants = vec![Type::ANY; values.len()];
        wants.push(last);
        wants
    };
    let wants = match exit {
        Exit::Branch { .. } | Exit::Repeat { .. } => vec![Type::INT],
        Exit::Either { inst, .. } => return wants_of(inst),
        Exit::Method { values, .. } => after(values, Type::INT),
        Exit::Run { values, .. } => after(values, Type::CONT),
        Exit::Throw {
            code: ErrorCode::Value(_),
            arg,
        } => after(arg.as_slice(), Type::INT),
        Exit::Throw {
            code: ErrorCode::Known(_),
            ..
        }
        | Exit::Return(_)
        | Exit::ReturnOnly(_)
        | Exit::ReturnAlt(_)
        | Exit::Jump(_)
        | Exit::Unreachable
        | Exit::Unknown { .. } => Vec::new(),
    };
    wants.into()
}

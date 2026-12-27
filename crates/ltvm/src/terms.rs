//! How every value of a module is made, and what holds at every place of it.
//!
//! ```text
//! f1 b7:  calldict v25, v10, f3        v10: ldmsgaddr(ldu(ctos(message), 4).1).0
//! f3 b0:  v14, v15 = ldmsgaddr v13     v14: ldmsgaddr(ldgrams(ctos(storage)).1).0
//!         v21 = sdeq v14, v1           v1: what f1 has given, the sender
//!         throwifnot v21, 705          from here on: sdeq(..) is not zero
//! ```
//!
//! # Calls
//!
//! A function called from two places gets other values from each, so it has an
//! answer for each. [`Terms::calls`] lists every function once for each chain of
//! calls that leads to it. A chain that comes back to a function it has already
//! gone through is cut there, and what comes back from it is unknown.
//!
//! # What holds
//!
//! A condition is told at a place only if every way to it goes past it: a branch
//! that was taken, or a throw that did not happen. Once so, it stays so: a term
//! speaks of a value and not of a register, and a value does not change.
//!
//! If the term of a condition has a `Mix` or a `OneOf` inside, then it holds for
//! some value of that make, and not for each.
//!
//! # Who runs a function
//!
//! The same runs count as in [`Types`](crate::Types).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    string::String,
    vec,
    vec::Vec,
};
use core::{iter, mem::take};

use ltvm_asm::{Effect, Op, Parts, Register, Type, context, control};

use crate::{
    block::{Block, BlockId, Exit, Made, Reason, Target, Value},
    fault::{InstId, Place, Spot},
    flow::Flow,
    inst::{Immediate, Inst},
    known::{Condition, Known},
    make::results,
    memory::{Globals, Meeting, Memory, meet},
    module::{Coverage, Draft, Function, FunctionId, Module},
    places::Places,
    term::{Input, Inputs, Pool, Term, TermId},
};

/// Of 258 contracts from the network, the one with most has a few hundred.
const CALLS_MAX: usize = 4096;
/// How many instructions are gone past before no more calls are entered.
const STEPS_MAX: usize = 1 << 23;

/// What is worked out about every value and every place of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    pool: Pool,
    calls: Vec<Call>,
    /// For each function, where the terms of its values lie in a list.
    places: Vec<Rc<Places>>,
    /// For each call, those of its values.
    values: Vec<Vec<TermId>>,
    /// For each call and each block, what holds from which instruction on.
    known: Vec<Vec<Marks>>,
}

/// A function as one chain of calls runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub function: FunctionId,
    pub caller: Caller,
}

/// The place of a call in [`Terms::calls`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallId(pub usize);

/// Who runs a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The network, with a message.
    Message,
    /// The network, by the clock.
    Clock,
    /// Anyone who asks the method from outside.
    Asked,
    /// Code that is not in the module, or a chain that was cut.
    Unknown,
    /// Another function, at this place.
    Call(CallId, Place),
}

/// What is known from an instruction on. The first one is that of the start.
type Marks = Vec<(usize, Known)>;

struct Search<'a> {
    draft: &'a Draft,
    plans: Vec<Rc<Plan>>,
    pool: Pool,
    calls: Vec<Call>,
    facts: Vec<Facts>,
    /// The call that is made at a place of another one.
    made: BTreeMap<(CallId, BlockId, usize), CallId>,
    /// Functions that code runs of which nothing is known.
    loose: BTreeSet<FunctionId>,
    /// Whether code that is not in the module can run any method.
    is_open: bool,
    steps: usize,
    /// What one instruction is given, while it is gone past.
    args: Vec<TermId>,
}

/// How the blocks of a function are gone over.
struct Plan {
    order: Vec<BlockId>,
    /// The ways to each block.
    edges: Vec<Vec<Edge>>,
    /// The blocks that some way comes back to.
    loops: BTreeSet<BlockId>,
    places: Rc<Places>,
}

/// A way to a block.
#[derive(Clone, Copy)]
struct Edge {
    from: BlockId,
    /// Which one of [`Block::ways`].
    way: usize,
}

/// What is known of one call.
struct Facts {
    entry: Option<Start>,
    places: Rc<Places>,
    values: Vec<TermId>,
    /// What `c7` held as it was put into a value.
    saved: BTreeMap<Value, Globals>,
    blocks: Vec<Passed>,
    returns: Option<Start>,
    /// What the memory was at any time in it.
    through: Option<Memory>,
    is_done: bool,
}

/// What is known where code starts: in a function, in a block, or after a
/// call.
#[derive(Clone, PartialEq, Eq)]
struct Start {
    values: Vec<TermId>,
    memory: Memory,
    known: Known,
}

/// What came out of a block as it was gone over last.
#[derive(Clone, Default)]
struct Passed {
    start: Option<Start>,
    marks: Marks,
    /// For each of the ways out, what is made there. None if it is never taken.
    ways: Vec<Option<Start>>,
    /// What the memory was at any time in it.
    through: Option<Memory>,
    returns: Option<Start>,
}

/// A call that is being gone over.
struct Walk {
    call: CallId,
    turn: usize,
    /// The block of this turn, if it has started.
    now: Option<Now>,
    is_changed: bool,
}

/// A place in a block.
struct Now {
    step: usize,
    memory: Memory,
    through: Memory,
    known: Known,
    marks: Marks,
}

/// What comes after a step.
enum After {
    Next,
    /// Nothing: it is sure to fail, or does not come back.
    Nothing,
    /// A call that has to be gone over first.
    Call(CallId),
}

/// What a call is to the one that makes it.
enum Entered {
    Done(CallId),
    Into(CallId),
    Cut,
}

impl Terms {
    #[must_use]
    pub fn find(module: &Module) -> Self {
        let mut search = Search::new(module.draft());
        search.start();
        let places = search.plans.iter().map(|plan| Rc::clone(&plan.places));
        let places = places.collect();
        let facts = search.facts.into_iter();
        let (values, known) = facts
            .map(|facts| {
                let marks = facts.blocks.into_iter().map(|passed| passed.marks);
                (facts.values, marks.collect())
            })
            .unzip();
        Self {
            pool: search.pool,
            calls: search.calls,
            places,
            values,
            known,
        }
    }

    /// Every function, once for each chain of calls that leads to it. A call
    /// stands after the one that makes it.
    #[must_use]
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// The term of a value. Where nothing ever comes it is one of none.
    #[must_use]
    pub fn of(&self, call: CallId, value: Value) -> TermId {
        let function = self.calls.get(call.0).map(|call| call.function);
        let places = function.and_then(|function| self.places.get(function.0));
        let place = places.and_then(|places| places.of(value));
        let term = self.values.get(call.0).zip(place);
        let term = term.and_then(|(values, place)| values.get(place));
        term.copied().unwrap_or(Pool::NEVER)
    }

    /// The id must come from these terms.
    #[must_use]
    pub fn term(&self, id: TermId) -> &Term {
        self.pool.term(id)
    }

    /// All that the value is made of. A choice between two numbers from the code
    /// is made of nothing, whoever chooses.
    #[must_use]
    pub fn inputs(&self, id: TermId) -> Inputs {
        self.pool.inputs(id)
    }

    /// What holds on every way to this place of the function that is called. At
    /// an instruction, what holds before it.
    #[must_use]
    pub fn known(&self, call: CallId, place: Place) -> Vec<Condition> {
        let function = self.calls.get(call.0).map(|call| call.function);
        let Place::Block(own, block, spot) = place else {
            return Vec::new();
        };
        let step = match spot {
            Spot::Params | Spot::Handler => 0,
            Spot::Inst(InstId(step)) => step,
            Spot::Exit => usize::MAX,
        };
        let blocks = self.known.get(call.0).filter(|_| function == Some(own));
        let marks = blocks.and_then(|blocks| blocks.get(block.0));
        let mut marks = marks.into_iter().flatten();
        let known = marks.rfind(|(from, _)| *from <= step);
        known.map_or(Vec::new(), |(_, known)| known.list().to_vec())
    }

    /// The formula as text. A long one is cut.
    #[must_use]
    pub fn text(&self, id: TermId) -> String {
        self.pool.text(id)
    }
}

impl<'a> Search<'a> {
    fn new(draft: &'a Draft) -> Self {
        let plans = draft
            .functions
            .iter()
            .map(|function| Rc::new(Plan::new(&function.blocks)));
        Self {
            draft,
            plans: plans.collect(),
            pool: Pool::new(),
            calls: Vec::new(),
            facts: Vec::new(),
            made: BTreeMap::new(),
            loose: BTreeSet::new(),
            is_open: draft.coverage == Coverage::Partial,
            steps: 0,
            args: Vec::new(),
        }
    }

    /// Runs everything that the network runs, and then what is left.
    fn start(&mut self) {
        let draft = self.draft;
        let first = draft.functions.first();
        let dispatches = first.is_some_and(Function::is_dispatcher);
        self.run(FunctionId(0), Caller::Message);
        if !dispatches {
            self.run(FunctionId(0), Caller::Asked);
        }
        let called = calls_inside(draft);
        for (id, function) in functions(draft) {
            match function.method.map(|method| method.0) {
                Some(0 | -1) if dispatches => self.run(id, Caller::Message),
                Some(-2) if dispatches => self.run(id, Caller::Clock),
                // The entry hands on to them what it gets.
                Some(-2..=0) | None => {}
                Some(_) if called.contains(&id) => {}
                Some(_) => self.run(id, Caller::Asked),
            }
        }
        for (id, function) in functions(draft) {
            // One that is called only where nothing comes can still be asked.
            let is_run = self.calls.iter().any(|call| call.function == id);
            if function.method.is_some() && !is_run {
                self.run(id, Caller::Asked);
            }
        }
        self.run_loose();
    }

    /// Runs what code can run that is not known. That can bring up more of it.
    fn run_loose(&mut self) {
        let mut seen = BTreeSet::new();
        loop {
            if self.is_open {
                let any = functions(self.draft);
                let any = any.filter(|(id, function)| function.method.is_some() || id.0 == 0);
                self.loose.extend(any.map(|(id, _)| id));
            }
            let mut left = self.loose.iter().copied().filter(|id| !seen.contains(id));
            let Some(id) = left.next() else { break };
            seen.insert(id);
            self.run(id, Caller::Unknown);
        }
    }

    /// Goes over a function that nobody in the module calls, and over all that
    /// it calls.
    fn run(&mut self, function: FunctionId, caller: Caller) {
        let Some(entry) = self.entry_of(function, caller) else {
            return;
        };
        let call = self.new_call(function, caller);
        self.enter(call, entry);
        let mut walks = vec![Walk::new(call)];
        while let Some(walk) = walks.last_mut() {
            match self.follow(walk) {
                Some(inner) => walks.push(Walk::new(inner)),
                None => {
                    walks.pop();
                }
            }
        }
    }

    fn entry_of(&mut self, function: FunctionId, caller: Caller) -> Option<Start> {
        let blocks = &self.draft.functions.get(function.0)?.blocks;
        let count = blocks.first()?.params.len();
        let brought: &[Input] = match caller {
            Caller::Message if function == FunctionId(0) => &[
                Input::Balance,
                Input::Coins,
                Input::Message,
                Input::Body,
                Input::Selector,
            ],
            Caller::Message => &[Input::Balance, Input::Coins, Input::Message, Input::Body],
            Caller::Asked if function == FunctionId(0) => &[Input::Selector],
            Caller::Clock | Caller::Asked | Caller::Unknown | Caller::Call(..) => &[],
        };
        // The last one is on top, and what lies under them is not known.
        let under = count.saturating_sub(brought.len());
        let skipped = brought.len().saturating_sub(count);
        let is_asked = matches!(caller, Caller::Clock | Caller::Asked);
        let mut values = Vec::new();
        for place in 0..count {
            let input = match place.checked_sub(under) {
                Some(own) => brought.get(own + skipped).copied(),
                None => is_asked.then_some(Input::Asked(place)),
            };
            let term = input.map_or(Term::Mix(Inputs::UNKNOWN), Term::Input);
            values.push(self.pool.add(term));
        }
        let memory = if caller == Caller::Unknown {
            Memory::lost(&mut self.pool)
        } else {
            Memory {
                storage: self.pool.add(Term::Input(Input::Storage)),
                globals: Globals::Kept(Rc::default()),
            }
        };
        Some(Start {
            values,
            memory,
            known: Known::nothing(),
        })
    }

    fn new_call(&mut self, function: FunctionId, caller: Caller) -> CallId {
        let id = CallId(self.calls.len());
        self.calls.push(Call { function, caller });
        let plan = self.plans.get(function.0);
        let plan = plan.expect("a function that is called is there");
        self.facts.push(Facts::new(Rc::clone(&plan.places)));
        id
    }

    /// Forgets what was known of the call, for it starts with something else.
    fn enter(&mut self, call: CallId, entry: Start) {
        let function = self.function_of(call);
        let blocks = self.draft.functions.get(function.0);
        let count = blocks.map_or(0, |function| function.blocks.len());
        if let Some(facts) = self.facts.get_mut(call.0) {
            *facts = Facts {
                entry: Some(entry),
                blocks: vec![Passed::default(); count],
                ..Facts::new(Rc::clone(&facts.places))
            };
        }
    }

    /// Goes over the blocks of a call until nothing changes. Gives a call that
    /// has to be gone over first: then this one goes on from the same place.
    fn follow(&mut self, walk: &mut Walk) -> Option<CallId> {
        let draft = self.draft;
        let function = self.function_of(walk.call);
        let blocks = &draft.functions.get(function.0)?.blocks;
        let plan = Rc::clone(self.plans.get(function.0)?);
        loop {
            let Some(id) = plan.order.get(walk.turn).copied() else {
                if walk.is_changed && !plan.loops.is_empty() {
                    (walk.turn, walk.is_changed) = (0, false);
                    continue;
                }
                self.close(walk.call);
                return None;
            };
            let block = blocks.get(id.0)?;
            if walk.now.is_none() {
                walk.now = self.arrive(walk, &plan, blocks, id);
            }
            if let Some(now) = &mut walk.now {
                let called = self.follow_block(walk.call, id, block, now);
                if called.is_some() {
                    return called;
                }
            }
            walk.now = None;
            walk.turn += 1;
        }
    }

    /// Puts together what comes to a block. None if nothing does.
    fn arrive(
        &mut self,
        walk: &mut Walk,
        plan: &Plan,
        blocks: &[Block],
        id: BlockId,
    ) -> Option<Now> {
        let edges = plan.edges.get(id.0)?;
        let block = blocks.get(id.0)?;
        self.keep_saved(walk.call, blocks, edges, block, id);
        let facts = self.facts.get(walk.call.0)?;
        let mut starts: Vec<&Start> = Vec::with_capacity(edges.len() + 1);
        starts.extend(facts.entry.iter().filter(|_| id == BlockId(0)));
        for edge in edges {
            let passed = facts.blocks.get(edge.from.0)?;
            starts.extend(passed.ways.get(edge.way).into_iter().flatten());
        }
        let old = facts.blocks.get(id.0)?.start.as_ref();
        let meeting = if plan.loops.contains(&id) {
            Meeting::Loop
        } else {
            Meeting::Ways
        };
        let start = join(&mut self.pool, &starts, old, meeting)?;
        walk.is_changed |= old != Some(&start);
        let facts = self.facts.get_mut(walk.call.0)?;
        facts.note(&block.params, start.values.iter().copied());
        let (memory, known) = (start.memory.clone(), start.known.clone());
        let through = memory.clone();
        let marks = vec![(0, known.clone())];
        *facts.blocks.get_mut(id.0)? = Passed {
            start: Some(start),
            ..Passed::default()
        };
        Some(Now {
            step: 0,
            memory,
            through,
            known,
            marks,
        })
    }

    /// A parameter is a tuple of `c7` if every way brings one.
    fn keep_saved(
        &mut self,
        call: CallId,
        blocks: &[Block],
        edges: &[Edge],
        block: &Block,
        id: BlockId,
    ) {
        let Some(facts) = self.facts.get(call.0) else {
            return;
        };
        if facts.saved.is_empty() || id == BlockId(0) {
            return;
        }
        let mut kept = Vec::new();
        for (place, param) in block.params.iter().enumerate() {
            let brought = edges.iter().map(|edge| {
                let from = blocks.get(edge.from.0)?;
                let way = from.ways().nth(edge.way)?;
                let named = match way.made {
                    Made::Nothing | Made::Last => Some(place),
                    Made::First => place.checked_sub(1),
                };
                facts.saved.get(way.target.args.get(named?)?).cloned()
            });
            if let Some(all) = brought.collect::<Option<Vec<Globals>>>() {
                kept.push((*param, all));
            }
        }
        for (param, all) in kept {
            let all: Vec<&Globals> = all.iter().collect();
            let globals = Globals::join(&mut self.pool, &all, Meeting::Loop);
            if let Some(facts) = self.facts.get_mut(call.0) {
                facts.saved.insert(param, globals);
            }
        }
    }

    /// Goes over a block from where it was left.
    fn follow_block(
        &mut self,
        call: CallId,
        id: BlockId,
        block: &Block,
        now: &mut Now,
    ) -> Option<CallId> {
        while let Some(inst) = block.body.get(now.step) {
            self.steps += 1;
            match self.follow_inst(call, id, now, inst) {
                After::Next => {}
                After::Nothing => {
                    self.leave(call, id, block, now, Vec::new());
                    return None;
                }
                After::Call(called) => return Some(called),
            }
            now.step += 1;
            // Joined again with a memory that has not changed, it would stay as it is.
            if can_write(inst) && now.memory != now.through {
                let both = [&now.through, &now.memory];
                now.through = Memory::join(&mut self.pool, &both, Meeting::Loop);
            }
        }
        self.follow_exit(call, id, block, now)
    }

    fn follow_inst(&mut self, call: CallId, id: BlockId, now: &mut Now, inst: &Inst) -> After {
        let mut args = take(&mut self.args);
        args.extend(inst.args.iter().map(|arg| self.term_of(call, *arg)));
        let after = self.follow_given(call, id, now, inst, &args);
        args.clear();
        self.args = args;
        after
    }

    /// Goes past an instruction that is given these terms.
    fn follow_given(
        &mut self,
        call: CallId,
        id: BlockId,
        now: &mut Now,
        inst: &Inst,
        args: &[TermId],
    ) -> After {
        if let (Some(throws_if), Some(flag)) = (inst.throws_if(), args.last()) {
            let condition = Condition {
                term: *flag,
                is_zero: throws_if,
            };
            return self.learn(now, condition);
        }
        if fails_on_null(&self.pool, inst.op, args) {
            return After::Nothing;
        }
        if let Some(function) = inst.called() {
            let entry = Start {
                values: args.to_vec(),
                memory: now.memory.clone(),
                known: now.known.clone(),
            };
            return match self.enter_from(call, id, now.step, function, entry) {
                Entered::Done(called) => self.come_back(call, now, inst, called),
                Entered::Into(called) => After::Call(called),
                Entered::Cut => {
                    self.lose(call, now, inst);
                    After::Next
                }
            };
        }
        for constant in &inst.immediates {
            if let Immediate::Function(function) = constant {
                self.loose.insert(*function);
            }
        }
        self.write(call, now, inst, args);
        let made = results(&mut self.pool, &now.memory, inst, args);
        if let Some(facts) = self.facts.get_mut(call.0) {
            facts.note(&inst.results, made.into_iter());
        }
        After::Next
    }

    /// Notes that a throw has not happened.
    fn learn(&mut self, now: &mut Now, condition: Condition) -> After {
        let Some(known) = now.known.with(&self.pool, condition) else {
            return After::Nothing;
        };
        if known != now.known {
            now.marks.push((now.step + 1, known.clone()));
            now.known = known;
        }
        After::Next
    }

    /// Follows what the instruction does to the memory.
    fn write(&mut self, call: CallId, now: &mut Now, inst: &Inst, args: &[TermId]) {
        let register = match inst.immediates.as_slice() {
            [Immediate::Register(Register(register))] => Some(*register),
            _ => None,
        };
        if let (Some(index), [term]) = (inst.number_of(context::SETGLOB), args) {
            now.memory.globals.write(index, *term);
        } else if inst.op == context::SETGLOBVAR {
            now.memory.globals = Globals::Lost;
        } else if let (true, Some(4), [term]) = (inst.op == control::POPCTR, register, args) {
            now.memory.storage = *term;
        } else if inst.op == control::POPCTR && register == Some(7) {
            let facts = self.facts.get(call.0);
            let saved = facts.zip(inst.args.first());
            let saved = saved.and_then(|(facts, value)| facts.saved.get(value).cloned());
            now.memory.globals = saved.unwrap_or(Globals::Lost);
        } else if let (Some(7), [result], Some(facts)) = (
            register,
            inst.results.as_slice(),
            self.facts.get_mut(call.0),
        ) {
            facts.saved.insert(*result, now.memory.globals.clone());
        }
    }

    /// Goes on after a call with what it gives back.
    fn come_back(&mut self, call: CallId, now: &mut Now, inst: &Inst, called: CallId) -> After {
        let facts = self.facts.get(called.0);
        if let Some(through) = facts.and_then(|facts| facts.through.as_ref()) {
            let both = [&now.through, through];
            now.through = Memory::join(&mut self.pool, &both, Meeting::Loop);
        }
        let facts = self.facts.get(called.0);
        let returns = facts.and_then(|facts| facts.returns.clone());
        let Some(returns) = returns else {
            return After::Nothing;
        };
        if let Some(facts) = self.facts.get_mut(call.0) {
            facts.note(&inst.results, returns.values.into_iter());
        }
        now.memory = returns.memory;
        if returns.known != now.known {
            now.marks.push((now.step + 1, returns.known.clone()));
            now.known = returns.known;
        }
        After::Next
    }

    /// Goes on after a call that is not gone over.
    fn lose(&mut self, call: CallId, now: &mut Now, inst: &Inst) {
        now.memory = Memory::lost(&mut self.pool);
        let unknown = self.pool.mix(Inputs::UNKNOWN);
        if let Some(facts) = self.facts.get_mut(call.0) {
            facts.note(&inst.results, iter::repeat(unknown));
        }
    }

    /// The call at this place. It is gone over again if it starts with something
    /// else than the last time.
    fn enter_from(
        &mut self,
        call: CallId,
        id: BlockId,
        step: usize,
        function: FunctionId,
        entry: Start,
    ) -> Entered {
        let known = self.made.get(&(call, id, step)).copied();
        let called = match known {
            Some(called) => called,
            None if self.is_cut(call, function) => {
                self.loose.insert(function);
                return Entered::Cut;
            }
            None => {
                let called = self.new_call(function, self.caller_at(call, id, step));
                self.made.insert((call, id, step), called);
                called
            }
        };
        let facts = self.facts.get(called.0);
        if facts.is_some_and(|facts| facts.is_done && facts.entry.as_ref() == Some(&entry)) {
            return Entered::Done(called);
        }
        self.enter(called, entry);
        Entered::Into(called)
    }

    fn caller_at(&self, call: CallId, id: BlockId, step: usize) -> Caller {
        let own = self.function_of(call);
        let blocks = self.draft.functions.get(own.0);
        let block = blocks.and_then(|function| function.blocks.get(id.0));
        let is_exit = block.is_none_or(|block| step >= block.body.len());
        let spot = if is_exit {
            Spot::Exit
        } else {
            Spot::Inst(InstId(step))
        };
        Caller::Call(call, Place::Block(own, id, spot))
    }

    /// Whether the chain has gone through the function already, or if there is
    /// more to go over than is worth it.
    fn is_cut(&self, call: CallId, function: FunctionId) -> bool {
        if self.calls.len() >= CALLS_MAX || self.steps >= STEPS_MAX {
            return true;
        }
        let mut next = Some(call);
        while let Some(own) = next.and_then(|id| self.calls.get(id.0)) {
            if own.function == function {
                return true;
            }
            next = match own.caller {
                Caller::Call(caller, _) => Some(caller),
                Caller::Message | Caller::Clock | Caller::Asked | Caller::Unknown => None,
            };
        }
        false
    }

    /// Goes past the end of a block. Functions that go on in place of this one are
    /// called here one after another, each at a step of its own.
    fn follow_exit(
        &mut self,
        call: CallId,
        id: BlockId,
        block: &Block,
        now: &mut Now,
    ) -> Option<CallId> {
        let tails = self.tails(call, &block.exit, now);
        while let Some((function, entry)) = tails.get(now.step - block.body.len()) {
            let entered = self.enter_from(call, id, now.step, *function, entry.clone());
            if let Entered::Into(called) = entered {
                return Some(called);
            }
            now.step += 1;
        }
        let exits = self.exits(call, block, now);
        self.leave(call, id, block, now, exits);
        None
    }

    /// The functions that go on in place of this one, and what they start with.
    fn tails(&mut self, call: CallId, exit: &Exit, now: &Now) -> Vec<(FunctionId, Start)> {
        match exit {
            Exit::Method { values, .. } => {
                let own = self.draft.functions.get(self.function_of(call).0);
                if own.is_some_and(Function::is_dispatcher) {
                    // Who runs the entry tells what the methods get.
                    return Vec::new();
                }
                self.methods_after(call, values, now)
            }
            Exit::Run { then, .. } => {
                self.is_open = true;
                let start = |then| (then, self.start_unknown(then, now));
                then.map(start).into_iter().collect()
            }
            Exit::Unknown { reason, .. } => {
                // An empty stack is a sure failure, and no code runs after it.
                self.is_open |= *reason != Reason::EmptyStack;
                Vec::new()
            }
            Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Jump(_)
            | Exit::Branch { .. }
            | Exit::Repeat { .. }
            | Exit::Either { .. }
            | Exit::Unreachable => Vec::new(),
        }
    }

    /// Any method can go on. What is on the stack is given to each.
    fn methods_after(
        &mut self,
        call: CallId,
        values: &[Value],
        now: &Now,
    ) -> Vec<(FunctionId, Start)> {
        let unknown = self.pool.mix(Inputs::UNKNOWN);
        let terms = self.terms(call, values);
        let methods = functions(self.draft).filter(|(_, function)| function.method.is_some());
        let start = |(id, function): (FunctionId, &Function)| {
            let given = terms.iter().rev().copied();
            let given = given.chain(iter::repeat(unknown));
            let mut values: Vec<TermId> = given.take(params_of(function)).collect();
            values.reverse();
            let start = Start {
                values,
                memory: now.memory.clone(),
                known: now.known.clone(),
            };
            (id, start)
        };
        methods.map(start).collect()
    }

    /// What a function starts with after code that is not known.
    fn start_unknown(&mut self, function: FunctionId, now: &Now) -> Start {
        let unknown = self.pool.mix(Inputs::UNKNOWN);
        let count = self.draft.functions.get(function.0).map_or(0, params_of);
        Start {
            values: vec![unknown; count],
            memory: Memory::lost(&mut self.pool),
            known: now.known.clone(),
        }
    }

    /// What goes out of the block by each way of its exit. None by one that is
    /// never taken.
    fn exits(&mut self, call: CallId, block: &Block, now: &Now) -> Vec<Option<Start>> {
        let made: Vec<(Vec<TermId>, Option<Condition>)> = match &block.exit {
            Exit::Branch { condition, .. } => {
                let term = self.term_of(call, *condition);
                let ways = [false, true].map(|is_zero| Condition { term, is_zero });
                ways.map(|condition| (Vec::new(), Some(condition))).into()
            }
            Exit::Repeat { count, .. } => {
                let count = self.term_of(call, *count);
                let inputs = self.pool.inputs(count);
                vec![(vec![self.pool.mix(inputs)], None), (Vec::new(), None)]
            }
            Exit::Either { inst, .. } => self.outcomes(call, now, inst),
            Exit::Jump(_) | Exit::Method { .. } => vec![(Vec::new(), None)],
            Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Run { .. }
            | Exit::Unreachable
            | Exit::Unknown { .. } => Vec::new(),
        };
        let ways = block.exit_ways().zip(made);
        ways.map(|(way, (made, condition))| {
            let known = match condition {
                Some(condition) => now.known.with(&self.pool, condition)?,
                None => now.known.clone(),
            };
            Some(Start {
                values: self.brought(call, way.target, way.made, made),
                memory: now.memory.clone(),
                known,
            })
        })
        .collect()
    }

    /// The two outcomes of an instruction: what it gives, and the number that
    /// tells which one it is.
    fn outcomes(
        &mut self,
        call: CallId,
        now: &Now,
        inst: &Inst,
    ) -> Vec<(Vec<TermId>, Option<Condition>)> {
        let args = self.terms(call, &inst.args);
        let Effect::Either { yes, .. } = inst.op.effect() else {
            return Vec::new();
        };
        if fails_on_null(&self.pool, inst.op, &args) {
            return Vec::new();
        }
        let all = results(&mut self.pool, &now.memory, inst, &args);
        let Some((good, [flag, bad @ ..])) = all.split_at_checked(yes.len()) else {
            return Vec::new();
        };
        let told = |is_zero| Condition {
            term: *flag,
            is_zero,
        };
        vec![
            (good.to_vec(), Some(told(false))),
            (bad.to_vec(), Some(told(true))),
        ]
    }

    /// The terms for the parameters of a block: those that the way names, and
    /// those that are made on it.
    fn brought(&self, call: CallId, target: &Target, made: Made, own: Vec<TermId>) -> Vec<TermId> {
        let named = target.args.iter().map(|arg| self.term_of(call, *arg));
        match made {
            Made::Nothing | Made::Last => named.chain(own).collect(),
            Made::First => own.into_iter().chain(named).collect(),
        }
    }

    /// Keeps what came out of the block. An error can come at any step of it, with
    /// whatever the memory was then.
    fn leave(
        &mut self,
        call: CallId,
        id: BlockId,
        block: &Block,
        now: &mut Now,
        exits: Vec<Option<Start>>,
    ) {
        let unknown = self.pool.mix(Inputs::UNKNOWN);
        let mut ways = exits;
        ways.resize(block.exit_ways().count(), None);
        if let Some(handler) = &block.handler {
            let first = now.marks.first().map(|(_, known)| known.clone());
            ways.push(Some(Start {
                values: self.brought(call, handler, Made::Last, vec![unknown; 2]),
                memory: now.through.clone(),
                known: first.unwrap_or_else(Known::nothing),
            }));
        }
        let is_through = now.step >= block.body.len();
        let returned = block.exit.returned().filter(|_| is_through);
        let returns = returned.map(|values| Start {
            values: self.terms(call, values),
            memory: now.memory.clone(),
            known: now.known.clone(),
        });
        let facts = self.facts.get_mut(call.0);
        if let Some(passed) = facts.and_then(|facts| facts.blocks.get_mut(id.0)) {
            passed.marks = take(&mut now.marks);
            passed.ways = ways;
            passed.through = Some(now.through.clone());
            passed.returns = returns;
        }
    }

    /// Puts together what comes back from all blocks of a call.
    fn close(&mut self, call: CallId) {
        let Some(facts) = self.facts.get(call.0) else {
            return;
        };
        let returns = facts.blocks.iter();
        let returns = returns.filter_map(|passed| passed.returns.as_ref());
        let returns: Vec<&Start> = returns.collect();
        let through = facts.blocks.iter();
        let through = through.filter_map(|passed| passed.through.as_ref());
        let through: Vec<&Memory> = through.collect();
        let returns = join(&mut self.pool, &returns, None, Meeting::Ways);
        let through = Memory::join(&mut self.pool, &through, Meeting::Loop);
        if let Some(facts) = self.facts.get_mut(call.0) {
            facts.returns = returns;
            facts.through = Some(through);
            facts.is_done = true;
            // Nobody looks inside a call that is over, but for what holds there.
            facts.saved.clear();
            for passed in &mut facts.blocks {
                *passed = Passed {
                    marks: take(&mut passed.marks),
                    ..Passed::default()
                };
            }
        }
    }

    fn function_of(&self, call: CallId) -> FunctionId {
        let call = self.calls.get(call.0);
        call.expect("a call is made before it is gone over")
            .function
    }

    fn term_of(&self, call: CallId, value: Value) -> TermId {
        let facts = self.facts.get(call.0);
        facts.map_or(Pool::NEVER, |facts| facts.term_of(value))
    }

    fn terms(&self, call: CallId, values: &[Value]) -> Vec<TermId> {
        values
            .iter()
            .map(|value| self.term_of(call, *value))
            .collect()
    }
}

impl Plan {
    fn new(blocks: &[Block]) -> Self {
        let order = Flow::new(blocks).order().to_vec();
        let turns: BTreeMap<BlockId, usize> = order.iter().copied().zip(0..).collect();
        let mut edges = vec![Vec::new(); blocks.len()];
        let mut loops = BTreeSet::new();
        for from in &order {
            let ways = blocks.get(from.0).into_iter().flat_map(Block::ways);
            for (way, target) in ways.map(|way| way.target.block).enumerate() {
                if let Some(edges) = edges.get_mut(target.0) {
                    edges.push(Edge { from: *from, way });
                }
                if turns.get(&target) <= turns.get(from) {
                    loops.insert(target);
                }
            }
        }
        Self {
            order,
            edges,
            loops,
            places: Rc::new(Places::new(blocks)),
        }
    }
}

impl Facts {
    /// Nothing is known yet.
    fn new(places: Rc<Places>) -> Self {
        Self {
            entry: None,
            values: vec![Pool::NEVER; places.count()],
            places,
            saved: BTreeMap::new(),
            blocks: Vec::new(),
            returns: None,
            through: None,
            is_done: false,
        }
    }

    fn note(&mut self, values: &[Value], terms: impl Iterator<Item = TermId>) {
        for (value, term) in values.iter().zip(terms) {
            let place = self.places.of(*value);
            if let Some(own) = place.and_then(|place| self.values.get_mut(place)) {
                *own = term;
            }
        }
    }

    fn term_of(&self, value: Value) -> TermId {
        let place = self.places.of(value);
        let term = place.and_then(|place| self.values.get(place));
        term.copied().unwrap_or(Pool::NEVER)
    }
}

impl Walk {
    fn new(call: CallId) -> Self {
        Self {
            call,
            turn: 0,
            now: None,
            is_changed: false,
        }
    }
}

fn functions(draft: &Draft) -> impl Iterator<Item = (FunctionId, &Function)> {
    let functions = draft.functions.iter().enumerate();
    functions.map(|(place, function)| (FunctionId(place), function))
}

fn params_of(function: &Function) -> usize {
    let first = function.blocks.first();
    first.map_or(0, |block| block.params.len())
}

fn calls_inside(draft: &Draft) -> BTreeSet<FunctionId> {
    let blocks = draft.functions.iter().flat_map(|function| &function.blocks);
    blocks
        .flat_map(|block| &block.body)
        .filter_map(Inst::called)
        .collect()
}

/// What is known where several ways meet. In a loop the inputs that were there before
/// stay, so that this comes to an end.
fn join(
    pool: &mut Pool,
    starts: &[&Start],
    old: Option<&Start>,
    meeting: Meeting,
) -> Option<Start> {
    let count = starts.first()?.values.len();
    let mut values = Vec::with_capacity(count);
    for place in 0..count {
        let before = old.and_then(|old| old.values.get(place)).copied();
        let before = before.filter(|before| {
            matches!(meeting, Meeting::Loop) && matches!(pool.term(*before), Term::Mix(_))
        });
        let terms = starts.iter().filter_map(|start| start.values.get(place));
        values.push(meet(pool, terms.copied().chain(before), meeting));
    }
    let mut memories: Vec<&Memory> = starts.iter().map(|start| &start.memory).collect();
    if let (Meeting::Loop, Some(old)) = (meeting, old)
        && is_mixed(pool, &old.memory)
    {
        memories.push(&old.memory);
    }
    Some(Start {
        values,
        memory: Memory::join(pool, &memories, meeting),
        known: Known::common(starts.iter().map(|start| &start.known)),
    })
}

/// Whether the memory can be another one after the instruction.
fn can_write(inst: &Inst) -> bool {
    inst.op.touch().writes != Parts::NOTHING || inst.called().is_some()
}

fn is_mixed(pool: &Pool, memory: &Memory) -> bool {
    let is_mix = |term: &TermId| matches!(pool.term(*term), Term::Mix(_));
    let in_globals = match &memory.globals {
        Globals::Kept(known) => known.values().any(is_mix),
        Globals::Lost => true,
    };
    in_globals || is_mix(&memory.storage)
}

/// Whether null stands where the instruction never takes it.
fn fails_on_null(pool: &Pool, op: Op, args: &[TermId]) -> bool {
    let (Effect::Fixed { takes, .. } | Effect::Either { takes, .. }) = op.effect() else {
        return false;
    };
    args.iter()
        .zip(takes)
        .any(|(arg, takes)| takes.and(Type::NULL) == Type::NEVER && *pool.term(*arg) == Term::Null)
}

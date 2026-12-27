//! What the functions of a contract share while they are lifted.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use ltvm::{Block, Exit, Function, FunctionId, MethodId, Reason, Signature};
use ltvm_asm::{
    Body, BodyId, Code, Command, Control, Effect, End, Int, Method, Methods, Operand, context,
};

use crate::{
    cells::Cells,
    conts::{ContId, Conts, Kind},
    leg::Leg,
    stack::Slot,
};

/// How many places on the stack may be looked at for one function, and for all
/// of them. It stops code made to lead to endless places. Of 258 contracts from
/// the network, eight have a function that needs more.
const FUNCTION_WORK_MAX: usize = 1 << 19;
const WORK_MAX: usize = 1 << 23;

/// Why the lifting of a block does not go on.
pub(crate) enum Halt {
    Stop(Reason),
    /// The function takes so many more values from its caller.
    Lack(usize),
    /// It calls a function that is not lifted yet.
    Needs(FunctionId),
}

/// A function before it is lifted.
#[derive(Clone, Copy)]
pub(crate) struct Source {
    pub(crate) at: ContId,
    /// What stands in `c0` as it starts.
    pub(crate) back: ContId,
    pub(crate) method: Option<MethodId>,
    /// Whether `c3` leads to the methods as it starts. That is not known of code
    /// that is a value: anyone can run it.
    pub(crate) knows_methods: bool,
}

pub(crate) struct Lifted {
    pub(crate) function: Function,
    /// Its blocks as they were before they were tidied.
    pub(crate) legs: Vec<Leg>,
    /// None if it does not always come back with equally many values, and with
    /// the registers as they were.
    pub(crate) signature: Option<Signature>,
    /// What it would be if the ways that are not understood did the same as the
    /// others.
    pub(crate) guess: Option<Signature>,
    /// The registers with code that it changes on some way, maybe one that ends
    /// with an error.
    pub(crate) changed: BTreeSet<usize>,
    /// The functions of which something was assumed when it was lifted.
    pub(crate) relies_on: BTreeSet<FunctionId>,
}

/// What a call of a function has to know before the function is lifted.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Assumed {
    pub(crate) signature: Option<Signature>,
    pub(crate) changed: BTreeSet<usize>,
}

pub(crate) struct Contract<'a> {
    pub(crate) code: &'a Code,
    pub(crate) cells: Cells<'a>,
    pub(crate) conts: Conts,
    /// The entry, then the methods, then code that is shared or became a value.
    pub(crate) sources: Vec<Source>,
    pub(crate) lifted: BTreeMap<FunctionId, Lifted>,
    /// What is assumed of functions that call themselves, maybe through others,
    /// until they are lifted.
    pub(crate) assumed_of: BTreeMap<FunctionId, Assumed>,
    /// The functions of which something was assumed while this one is lifted.
    pub(crate) relies_on: BTreeSet<FunctionId>,
    numbers: BTreeMap<MethodId, FunctionId>,
    values: BTreeMap<(ContId, ContId), FunctionId>,
    /// Code that is reached from several places.
    shared: BTreeSet<BodyId>,
    /// The functions of such code.
    called: BTreeMap<BodyId, FunctionId>,
    /// What stands in `c3` where the entry goes to a method.
    dispatcher: Option<ContId>,
    /// What was thought to stand there when the first method was lifted.
    assumed: Option<ContId>,
    /// What to think as long as nothing is known: the machine puts the entry there
    /// before it starts, and hardly any contract with methods puts something else. Once
    /// that has turned out wrong, it is code that is not known.
    likely: ContId,
    /// The one that is being lifted.
    current: FunctionId,
    work: usize,
    function_work: usize,
}

impl<'a> Contract<'a> {
    pub(crate) fn new(code: &'a Code) -> Self {
        let mut conts = Conts::default();
        let [back, unknown] = [Kind::Return, Kind::Unknown].map(|kind| conts.plain(kind));
        let mut source = |body: BodyId, method| Source {
            at: conts.plain(Kind::Code { body, at: 0 }),
            back,
            method,
            knows_methods: true,
        };
        let methods = methods_of(code);
        let entry = source(code.entry, None);
        let likely = if methods.is_empty() {
            unknown
        } else {
            entry.at
        };
        let methods = methods.iter();
        let methods = methods.map(|method| source(method.body, Some(method.number)));
        let sources: Vec<Source> = [entry].into_iter().chain(methods).collect();
        let numbers = sources.iter().enumerate();
        let numbers =
            numbers.filter_map(|(place, source)| Some((source.method?, FunctionId(place))));
        Self {
            numbers: numbers.collect(),
            code,
            cells: Cells::new(code),
            conts,
            sources,
            lifted: BTreeMap::new(),
            assumed_of: BTreeMap::new(),
            relies_on: BTreeSet::new(),
            values: BTreeMap::new(),
            shared: find_shared(code),
            called: BTreeMap::new(),
            dispatcher: None,
            assumed: None,
            likely,
            current: FunctionId(0),
            work: WORK_MAX,
            function_work: FUNCTION_WORK_MAX,
        }
    }

    pub(crate) fn spend(&mut self, work: usize) -> Result<(), Halt> {
        self.work = self.work.saturating_sub(work);
        self.function_work = self.function_work.saturating_sub(work);
        if self.work == 0 || self.function_work == 0 {
            return Err(Halt::Stop(Reason::TooLarge));
        }
        Ok(())
    }

    pub(crate) fn source(&self, id: FunctionId) -> Source {
        let source = self.sources.get(id.0);
        *source.expect("a function has its source")
    }

    pub(crate) fn start_function(&mut self, id: FunctionId) {
        self.current = id;
        self.function_work = FUNCTION_WORK_MAX;
        self.relies_on.clear();
    }

    /// Forgets the functions, but not where the entry goes to the methods.
    pub(crate) fn start_again(&mut self) {
        self.lifted.clear();
        self.assumed_of.clear();
        let methods = self.sources.iter().skip(1);
        let methods = methods.take_while(|source| source.method.is_some());
        self.sources.truncate(1 + methods.count());
        self.values.clear();
        self.called.clear();
        self.cells = Cells::new(self.code);
        self.assumed = None;
        self.likely = self.conts.plain(Kind::Unknown);
    }

    /// The function whose code this body is, when it is used as a value.
    pub(crate) fn function_of(&mut self, body: BodyId) -> FunctionId {
        let at = self.conts.plain(Kind::Code { body, at: 0 });
        let back = self.conts.plain(Kind::Return);
        self.function_at(at, back)
    }

    /// The function that starts at some place and then goes on where `back`
    /// tells.
    pub(crate) fn function_at(&mut self, at: ContId, back: ContId) -> FunctionId {
        let next = FunctionId(self.sources.len());
        let id = *self.values.entry((at, back)).or_insert(next);
        if id == next {
            self.sources.push(Source {
                at,
                back,
                method: None,
                knows_methods: false,
            });
        }
        id
    }

    /// The function of code that is reached from several places. None if there is only
    /// one: then it is a part of the function that it stands in.
    pub(crate) fn called_code(&mut self, body: BodyId) -> Option<FunctionId> {
        if !self.shared.contains(&body) || self.called.get(&body) == Some(&self.current) {
            return None;
        }
        let next = FunctionId(self.sources.len());
        let id = *self.called.entry(body).or_insert(next);
        if id == next {
            self.sources.push(Source {
                at: self.conts.plain(Kind::Code { body, at: 0 }),
                back: self.conts.plain(Kind::Return),
                method: None,
                knows_methods: true,
            });
        }
        Some(id)
    }

    /// The functions that stand in the calls of this one, by their numbers or by
    /// their code. They are lifted before it, for each one that is missing makes it
    /// start again.
    pub(crate) fn called_by(&mut self, id: FunctionId) -> Vec<FunctionId> {
        let Kind::Code { body, .. } = self.conts.cont(self.source(id).at).kind else {
            return Vec::new();
        };
        let mut left = [body].to_vec();
        let mut seen = BTreeSet::new();
        let mut called = Vec::new();
        let code = self.code;
        while let Some(id) = left.pop() {
            let Some(body) = code.bodies.get(id.0).filter(|_| seen.insert(id)) else {
                continue;
            };
            for next in leads_to(body) {
                match self.called_code(next) {
                    Some(own) => called.push(own),
                    None => left.push(next),
                }
            }
            let calls = body.commands.iter().filter(|command| {
                matches!(
                    command.op.effect(),
                    Effect::Control(
                        Control::CallMethod | Control::JumpMethod | Control::PushMethod
                    )
                )
            });
            for operand in calls.flat_map(|command| &command.operands) {
                if let Operand::Number(number) = operand
                    && let Some(number) = number.to_i64()
                    && let Ok(number) = i32::try_from(number)
                {
                    called.extend(self.numbers.get(&MethodId(number)));
                }
            }
        }
        called
    }

    /// Whether `c3` holds the way to the methods wherever nothing else was put
    /// there. Then a number and the code in `c3` run a method.
    pub(crate) fn has_dispatcher(&mut self) -> bool {
        let known = self.assume_dispatcher();
        self.is_dispatcher(known)
    }

    /// Remembers what `c3` holds as the methods start. If the entry goes to
    /// them in ways that differ, it is not known.
    pub(crate) fn enters_methods(&mut self, c3: ContId) {
        let known = match self.dispatcher {
            Some(known) if known != c3 => self.conts.plain(Kind::Unknown),
            Some(_) | None => c3,
        };
        self.dispatcher = Some(known);
    }

    /// What `c3` holds as a method starts, as far as it is known now.
    pub(crate) fn assume_dispatcher(&mut self) -> ContId {
        let known = self.dispatcher.unwrap_or(self.likely);
        *self.assumed.get_or_insert(known)
    }

    /// Whether the methods were lifted with what turned out to be true.
    pub(crate) fn has_assumed_right(&mut self) -> bool {
        let known = self.known_dispatcher();
        self.assumed.is_none_or(|assumed| assumed == known)
    }

    fn known_dispatcher(&mut self) -> ContId {
        let unknown = self.conts.plain(Kind::Unknown);
        self.dispatcher.unwrap_or(unknown)
    }

    /// Whether what lies on the stack is the true length of a key.
    pub(crate) fn is_key_length(&self, slot: Slot) -> bool {
        let own = match &self.code.methods {
            Methods::Found { key_bits, .. } => i64::try_from(*key_bits).ok(),
            Methods::Absent | Methods::Unknown => None,
        };
        own.is_some_and(|own| slot == Slot::Number(own))
    }

    /// The method that the code in `c3` finds by a number.
    pub(crate) fn find_method(&self, c3: ContId, number: i64) -> Option<FunctionId> {
        let number = MethodId(i32::try_from(number).ok()?);
        let id = self.numbers.get(&number)?;
        self.is_dispatcher(c3).then_some(*id)
    }

    /// Whether the code does nothing but go to a method by its number.
    pub(crate) fn is_dispatcher(&self, id: ContId) -> bool {
        self.finding_commands(id).is_some()
    }

    /// The body that goes to a method by its number, and how many of its commands
    /// do that.
    fn finding_commands(&self, id: ContId) -> Option<(BodyId, usize)> {
        let cont = self.conts.cont(id);
        let Kind::Code { body: id, at: 0 } = cont.kind else {
            return None;
        };
        let commands = self.code.bodies.get(id.0)?.commands.as_slice();
        let (before, commands) = match commands.split_first() {
            Some((first, rest)) if *first == sets_codepage_zero() => (1, rest),
            Some(_) | None => (0, commands),
        };
        let [push, find, ..] = commands else {
            return None;
        };
        let pushes_table = push.operands.first() == Some(&Operand::Methods);
        let is_dispatcher = cont.saved == [None; 4]
            && pushes_table
            && push.op.effect() == Effect::Control(Control::PushDictionary)
            && matches!(find.op.effect(), Effect::Control(Control::FindMethod(_)));
        is_dispatcher.then_some((id, before + 2))
    }

    /// The commands that every call of a method goes through before the method.
    pub(crate) fn dispatcher(&mut self) -> Vec<(BodyId, usize)> {
        let known = self.known_dispatcher();
        let found = self.finding_commands(known);
        let commands = found.map(|(body, count)| (0..count).map(move |command| (body, command)));
        commands.into_iter().flatten().collect()
    }

    /// None if the function cannot be called: see [`Lifted::signature`].
    pub(crate) fn signature(&mut self, id: FunctionId) -> Result<Option<Signature>, Halt> {
        if let Some(lifted) = self.lifted.get(&id) {
            self.relies_on.extend(&lifted.relies_on);
            return Ok(lifted.signature);
        }
        let assumed = self.assumed_of.get(&id).ok_or(Halt::Needs(id))?;
        self.relies_on.insert(id);
        Ok(assumed.signature)
    }

    /// The registers with code that the function may change.
    pub(crate) fn changed_by(&self, id: FunctionId) -> BTreeSet<usize> {
        let lifted = self.lifted.get(&id).map(|lifted| &lifted.changed);
        let assumed = || self.assumed_of.get(&id).map(|assumed| &assumed.changed);
        lifted.or_else(assumed).cloned().unwrap_or_default()
    }
}

fn methods_of(code: &Code) -> &[Method] {
    match &code.methods {
        Methods::Found { methods, .. } => methods,
        Methods::Absent | Methods::Unknown => &[],
    }
}

/// Code that is reached from more than one place.
fn find_shared(code: &Code) -> BTreeSet<BodyId> {
    let methods = methods_of(code).iter();
    let mut seen: BTreeSet<BodyId> = methods.map(|method| method.body).collect();
    let mut shared = BTreeSet::new();
    for id in code.bodies.iter().flat_map(leads_to) {
        if !seen.insert(id) {
            shared.insert(id);
        }
    }
    shared
}

/// The code that the commands of a body carry, and what goes on after it.
fn leads_to(body: &Body) -> impl Iterator<Item = BodyId> {
    let operands = body.commands.iter().flat_map(|command| &command.operands);
    let carried = operands.filter_map(|operand| match operand {
        Operand::Code(id) => Some(*id),
        Operand::Number(_)
        | Operand::Stack(_)
        | Operand::Register(_)
        | Operand::Slice(_)
        | Operand::Cell(_)
        | Operand::Methods => None,
    });
    let next = match body.end {
        End::Next(id) => Some(id),
        End::Finished | End::Unknown => None,
    };
    carried.chain(next)
}

/// What the function does on those ways that are understood.
pub(crate) fn guess(blocks: &[Block]) -> Option<Signature> {
    let is_known = |block: &&Block| !matches!(block.exit, Exit::Unknown { .. } | Exit::Run { .. });
    // Only the ways back are asked for.
    let known = blocks.iter().filter(is_known).map(|block| Block {
        params: block.params.clone(),
        body: Vec::new(),
        exit: block.exit.clone(),
        handler: None,
    });
    let known: Vec<Block> = known.collect();
    let takes = blocks.first()?.params.len();
    let guess = Signature::find(&known).filter(|guess| guess.gives.is_some())?;
    Some(Signature { takes, ..guess })
}

/// `setcp 0`, which opens the code of nearly every contract and changes
/// nothing. The machine knows no other codepage and fails.
fn sets_codepage_zero() -> Command {
    Command {
        op: context::SETCP,
        operands: [Operand::Number(Int::from(0))].into(),
    }
}

//! What the functions of a contract share while they are lifted.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use ltvm::{Block, Exit, Function, FunctionId, MethodId, Reason};
use ltvm_asm::{BodyId, Code, Command, Control, Effect, Int, Methods, Operand, context};

use crate::{
    cells::Cells,
    conts::{ContId, Conts, Kind},
    draft::Below,
    stack::Slot,
};

/// How many places on the stack may be looked at for one function, and for all
/// of them. It stops code made to lead to endless places. The largest contract
/// tried takes 15 479 in all.
const FUNCTION_WORK_MAX: usize = 1 << 18;
const WORK_MAX: usize = 1 << 21;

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
    pub(crate) start: BodyId,
    pub(crate) method: Option<MethodId>,
}

pub(crate) struct Lifted {
    pub(crate) function: Function,
    /// None if it does not always come back with equally many values, and with
    /// the registers as they were.
    pub(crate) signature: Option<Signature>,
    /// The registers with code that it changes on some way, maybe one that ends
    /// with an error.
    pub(crate) changed: BTreeSet<usize>,
}

/// How many values a function takes and gives.
#[derive(Clone, Copy)]
pub(crate) struct Signature {
    pub(crate) takes: usize,
    /// None if it never comes back.
    pub(crate) gives: Option<usize>,
    pub(crate) leaves: Below,
}

pub(crate) struct Contract<'a> {
    pub(crate) code: &'a Code,
    pub(crate) cells: Cells<'a>,
    pub(crate) conts: Conts,
    /// The entry, then the methods, then code that became a value.
    pub(crate) sources: Vec<Source>,
    pub(crate) lifted: BTreeMap<FunctionId, Lifted>,
    /// Functions that call themselves, maybe through others.
    pub(crate) recursive: BTreeSet<FunctionId>,
    numbers: BTreeMap<MethodId, FunctionId>,
    values: BTreeMap<BodyId, FunctionId>,
    /// What stands in `c3` where the entry goes to a method.
    dispatcher: Option<ContId>,
    /// What was thought to stand there when the first method was lifted.
    assumed: Option<ContId>,
    work: usize,
    function_work: usize,
}

impl<'a> Contract<'a> {
    pub(crate) fn new(code: &'a Code) -> Self {
        let entry = Source {
            start: code.entry,
            method: None,
        };
        let methods = match &code.methods {
            Methods::Found { methods, .. } => methods.as_slice(),
            Methods::Absent | Methods::Unknown => &[],
        };
        let methods = methods.iter().map(|method| Source {
            start: method.body,
            method: Some(method.number),
        });
        let sources: Vec<Source> = [entry].into_iter().chain(methods).collect();
        let numbers = sources.iter().enumerate();
        let numbers =
            numbers.filter_map(|(place, source)| Some((source.method?, FunctionId(place))));
        Self {
            numbers: numbers.collect(),
            code,
            cells: Cells::new(code),
            conts: Conts::default(),
            sources,
            lifted: BTreeMap::new(),
            recursive: BTreeSet::new(),
            values: BTreeMap::new(),
            dispatcher: None,
            assumed: None,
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

    pub(crate) fn start_function(&mut self) {
        self.function_work = FUNCTION_WORK_MAX;
    }

    /// Forgets the functions, but not where the entry goes to the methods.
    pub(crate) fn start_again(&mut self) {
        self.lifted.clear();
        self.recursive.clear();
        let methods = self.sources.iter().skip(1);
        let methods = methods.take_while(|source| source.method.is_some());
        self.sources.truncate(1 + methods.count());
        self.values.clear();
        self.cells = Cells::new(self.code);
        self.assumed = None;
    }

    /// The function whose code this body is, when it is used as a value.
    pub(crate) fn function_of(&mut self, start: BodyId) -> FunctionId {
        let next = FunctionId(self.sources.len());
        let id = *self.values.entry(start).or_insert(next);
        if id == next {
            self.sources.push(Source {
                start,
                method: None,
            });
        }
        id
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
        let known = self.known_dispatcher();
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
    fn is_dispatcher(&self, id: ContId) -> bool {
        let cont = self.conts.cont(id);
        let Kind::Code { body, at: 0 } = cont.kind else {
            return false;
        };
        let Some(body) = self.code.bodies.get(body.0) else {
            return false;
        };
        let commands = match body.commands.split_first() {
            Some((first, rest)) if *first == sets_codepage_zero() => rest,
            Some(_) | None => body.commands.as_slice(),
        };
        let [push, find, ..] = commands else {
            return false;
        };
        let pushes_table = push.operands.first() == Some(&Operand::Methods);
        cont.saved == [None; 4]
            && pushes_table
            && push.op.effect() == Effect::Control(Control::PushDictionary)
            && find.op.effect() == Effect::Control(Control::FindMethod)
    }

    /// None if the function cannot be called: see [`Lifted::signature`].
    pub(crate) fn signature(&self, id: FunctionId) -> Result<Option<Signature>, Halt> {
        if self.recursive.contains(&id) {
            return Ok(None);
        }
        let lifted = self.lifted.get(&id).ok_or(Halt::Needs(id))?;
        Ok(lifted.signature)
    }
}

impl Signature {
    /// None if the function does not always come back with equally many values.
    pub(crate) fn find(blocks: &[Block]) -> Option<Self> {
        let mut gives = None;
        let mut leaves = Below::Caller;
        for block in blocks {
            match &block.exit {
                Exit::Return(values) if gives.is_none_or(|gives| gives == values.len()) => {
                    gives = Some(values.len());
                }
                Exit::ReturnOnly(values) if gives.is_none_or(|gives| gives == values.len()) => {
                    gives = Some(values.len());
                    leaves = Below::Nothing;
                }
                Exit::Unreachable
                | Exit::Throw { .. }
                | Exit::Jump(_)
                | Exit::Branch { .. }
                | Exit::Repeat { .. }
                | Exit::Either { .. } => {}
                Exit::Return(_)
                | Exit::ReturnOnly(_)
                | Exit::ReturnAlt(_)
                | Exit::Method { .. }
                | Exit::Unknown { .. } => return None,
            }
        }
        let takes = blocks.first()?.params.len();
        Some(Self {
            takes,
            gives,
            leaves,
        })
    }
}

/// `setcp 0`, which opens the code of nearly every contract and changes
/// nothing. The machine knows no other codepage and fails.
fn sets_codepage_zero() -> Command {
    Command {
        op: context::SETCP,
        operands: [Operand::Number(Int::from(0))].into(),
    }
}

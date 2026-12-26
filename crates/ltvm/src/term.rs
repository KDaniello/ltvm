//! How a value is made, from what has come into the contract on.
//!
//! In the code a value has a number that means nothing: `v14` of one function is
//! `v2` of another. A term is what stands behind it, a formula over what the run
//! was given:
//!
//! ```text
//! v14 = ldmsgaddr(ldgrams(ctos(storage)).1).0
//! ```
//!
//! Every term is kept once, so two values with the same one have the same id.
//!
//! # What to rely on
//!
//! - A term made only of inputs, constants and results stands for one value. All
//!   that have it are equal in the same run.
//! - `OneOf` and `Mix` stand for some value, and two that have the same one need
//!   not be equal. So it is with every term that has one of them inside.

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt;

use ltvm_asm::{Amount, Effect, Int, Op, Parts, Register};

use crate::{
    data::{CellId, Data},
    inst::Immediate,
    module::FunctionId,
};

/// More ways than a value mostly comes by. Of the others only what they are
/// made of is kept.
const WAYS_MAX: usize = 8;
/// A text is for people, and a formula can be longer than a contract.
const DEPTH_SHOWN: usize = 16;

const NAMES: [(Inputs, &str); 11] = [
    (Inputs::BALANCE, "balance"),
    (Inputs::COINS, "coins"),
    (Inputs::MESSAGE, "message"),
    (Inputs::BODY, "body"),
    (Inputs::SELECTOR, "selector"),
    (Inputs::STORAGE, "storage"),
    (Inputs::CONTEXT, "context"),
    (Inputs::ASKED, "asked"),
    (Inputs::RANDOM, "random"),
    (Inputs::GAS, "gas"),
    (Inputs::UNKNOWN, "unknown"),
];

/// How a value is made.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    Input(Input),
    Number(Int),
    Slice(Data),
    Cell(CellId),
    Null,
    Code(FunctionId),
    /// What an instruction gives for these values. `index` is the place among
    /// all that it can give. If there are two outcomes, the values of the good
    /// one come first, then the number that tells which it was, then the values
    /// of the other.
    Result {
        op: Op,
        immediates: Vec<Immediate>,
        args: Vec<TermId>,
        index: usize,
    },
    /// One of these, by the way that the run has taken. If there are none, the
    /// value is never made.
    OneOf(Vec<TermId>),
    /// How it is made is not kept, only of what. Numbers from the code are no
    /// input, so it can be of nothing. By which way it came is not told.
    Mix(Inputs),
}

/// What a run is given from outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Input {
    /// The balance of the contract.
    Balance,
    /// The coins that came with the message.
    Coins,
    Message,
    Body,
    /// The number of the method that is asked for.
    Selector,
    /// What `c4` held as the run started.
    Storage,
    /// A field of the context, by the instruction that reads it.
    Context(Op),
    /// A parameter of a method that somebody asks, by its place from the first
    /// one.
    Asked(usize),
    Random,
    Gas,
    /// Made by code that is not in the module.
    Unknown,
}

/// Inputs, one or several. Of fields of the context it is only told that there
/// are some, and so of parameters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Inputs(u16);

/// The place of a term among all of a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TermId(usize);

/// All terms of a module, each once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pool {
    list: Vec<Term>,
    inputs: Vec<Inputs>,
    known: BTreeMap<Term, TermId>,
}

/// A part of a text.
enum Part {
    Text(String),
    Term(TermId, usize),
}

impl Inputs {
    pub const NOTHING: Self = Self(0);
    pub const BALANCE: Self = Self(1);
    pub const COINS: Self = Self(1 << 1);
    pub const MESSAGE: Self = Self(1 << 2);
    pub const BODY: Self = Self(1 << 3);
    pub const SELECTOR: Self = Self(1 << 4);
    pub const STORAGE: Self = Self(1 << 5);
    pub const CONTEXT: Self = Self(1 << 6);
    pub const ASKED: Self = Self(1 << 7);
    pub const RANDOM: Self = Self(1 << 8);
    pub const GAS: Self = Self(1 << 9);
    pub const UNKNOWN: Self = Self(1 << 10);

    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Those that are in both.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl Input {
    /// The set of this one alone.
    #[must_use]
    pub fn alone(self) -> Inputs {
        match self {
            Self::Balance => Inputs::BALANCE,
            Self::Coins => Inputs::COINS,
            Self::Message => Inputs::MESSAGE,
            Self::Body => Inputs::BODY,
            Self::Selector => Inputs::SELECTOR,
            Self::Storage => Inputs::STORAGE,
            Self::Context(_) => Inputs::CONTEXT,
            Self::Asked(_) => Inputs::ASKED,
            Self::Random => Inputs::RANDOM,
            Self::Gas => Inputs::GAS,
            Self::Unknown => Inputs::UNKNOWN,
        }
    }
}

impl Pool {
    /// The first term is that of a value which never is.
    pub(crate) const NEVER: TermId = TermId(0);

    pub(crate) fn new() -> Self {
        let mut pool = Self {
            list: Vec::new(),
            inputs: Vec::new(),
            known: BTreeMap::new(),
        };
        pool.add(Term::OneOf(Vec::new()));
        pool
    }

    pub(crate) fn add(&mut self, term: Term) -> TermId {
        if let Some(id) = self.known.get(&term) {
            return *id;
        }
        let inputs = match &term {
            Term::Input(input) => input.alone(),
            Term::Number(_) | Term::Slice(_) | Term::Cell(_) | Term::Null | Term::Code(_) => {
                Inputs::NOTHING
            }
            Term::Result { op, args, .. } => {
                let reads = op.touch().reads.and(Parts::CONTEXT);
                let own = if reads == Parts::NOTHING {
                    Inputs::NOTHING
                } else {
                    Inputs::CONTEXT
                };
                own.or(self.inputs_of(args))
            }
            Term::OneOf(ways) => self.inputs_of(ways),
            Term::Mix(inputs) => *inputs,
        };
        let id = TermId(self.list.len());
        self.list.push(term.clone());
        self.inputs.push(inputs);
        self.known.insert(term, id);
        id
    }

    pub(crate) fn term(&self, id: TermId) -> &Term {
        self.list.get(id.0).expect("an id comes from its own pool")
    }

    pub(crate) fn inputs(&self, id: TermId) -> Inputs {
        let inputs = self.inputs.get(id.0);
        *inputs.expect("an id comes from its own pool")
    }

    pub(crate) fn mix(&mut self, inputs: Inputs) -> TermId {
        self.add(Term::Mix(inputs))
    }

    pub(crate) fn inputs_of(&self, ids: &[TermId]) -> Inputs {
        let inputs = ids.iter().map(|id| self.inputs(*id));
        inputs.fold(Inputs::NOTHING, Inputs::or)
    }

    /// What a value is that comes by several ways. All that have no formula are
    /// one of them together.
    pub(crate) fn one_of(&mut self, ids: &[TermId]) -> TermId {
        let mut ways = Vec::new();
        for id in ids {
            match self.term(*id) {
                Term::OneOf(own) => ways.extend(own),
                Term::Input(_)
                | Term::Number(_)
                | Term::Slice(_)
                | Term::Cell(_)
                | Term::Null
                | Term::Code(_)
                | Term::Result { .. }
                | Term::Mix(_) => ways.push(*id),
            }
        }
        ways.sort_unstable();
        ways.dedup();
        let is_mixed = |id: &TermId| matches!(self.term(*id), Term::Mix(_));
        let (mut mixed, mut ways): (Vec<TermId>, Vec<TermId>) =
            ways.into_iter().partition(is_mixed);
        if ways.len() + usize::from(!mixed.is_empty()) > WAYS_MAX {
            mixed.extend(ways.split_off(WAYS_MAX - 1));
        }
        if !mixed.is_empty() {
            let inputs = self.inputs_of(&mixed);
            ways.push(self.mix(inputs));
            ways.sort_unstable();
        }
        match ways.as_slice() {
            [one] => *one,
            _ => self.add(Term::OneOf(ways)),
        }
    }

    /// The formula, down to some depth.
    pub(crate) fn text(&self, id: TermId) -> String {
        // The parts of the text that are not written yet, the next one last.
        let mut left = vec![Part::Term(id, DEPTH_SHOWN)];
        let mut text = String::new();
        while let Some(part) = left.pop() {
            let (id, depth) = match part {
                Part::Text(own) => {
                    text.push_str(&own);
                    continue;
                }
                Part::Term(id, depth) => (id, depth),
            };
            match self.term(id) {
                Term::Input(input) => text.push_str(&input_text(*input)),
                Term::Number(number) => text.push_str(&number.to_string()),
                Term::Slice(data) => text.push_str(&data.bits.to_string()),
                Term::Cell(cell) => text.push_str(&cell_text(*cell)),
                Term::Null => text.push_str("null"),
                Term::Code(function) => text.push_str(&function_text(*function)),
                Term::Mix(inputs) => text.extend(["made of ", &inputs.to_string()]),
                Term::OneOf(ways) if ways.is_empty() => text.push_str("never"),
                Term::Result { .. } | Term::OneOf(_) if depth == 0 => text.push_str(".."),
                Term::OneOf(ways) => left.extend(list("one of", ways, &[], "", depth)),
                Term::Result {
                    op,
                    immediates,
                    args,
                    index,
                } => {
                    let index = if gives_one(*op) {
                        String::new()
                    } else {
                        format!(".{index}")
                    };
                    left.extend(list(op.name(), args, immediates, &index, depth));
                }
            }
        }
        text
    }
}

impl fmt::Display for Inputs {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut is_first = true;
        for (input, name) in NAMES {
            if self.and(input) == Self::NOTHING {
                continue;
            }
            if !is_first {
                write!(out, ", ")?;
            }
            write!(out, "{name}")?;
            is_first = false;
        }
        if is_first {
            write!(out, "nothing")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Inputs {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Inputs({self})")
    }
}

/// `name(args, immediates)index`, the last part first.
fn list(
    name: &str,
    args: &[TermId],
    immediates: &[Immediate],
    index: &str,
    depth: usize,
) -> Vec<Part> {
    let mut items: Vec<Part> = args.iter().map(|id| Part::Term(*id, depth - 1)).collect();
    items.extend(immediates.iter().map(|own| Part::Text(immediate_text(own))));
    let mut parts = vec![Part::Text(format!("{name}("))];
    for (place, item) in items.into_iter().enumerate() {
        if place > 0 {
            parts.push(Part::Text(", ".to_string()));
        }
        parts.push(item);
    }
    parts.push(Part::Text(format!("){index}")));
    parts.reverse();
    parts
}

fn input_text(input: Input) -> String {
    match input {
        Input::Context(op) => op.name().to_string(),
        Input::Asked(place) => format!("asked{place}"),
        Input::Balance
        | Input::Coins
        | Input::Message
        | Input::Body
        | Input::Selector
        | Input::Storage
        | Input::Random
        | Input::Gas
        | Input::Unknown => input.alone().to_string(),
    }
}

fn immediate_text(immediate: &Immediate) -> String {
    match immediate {
        Immediate::Number(number) => number.to_string(),
        Immediate::Register(Register(number)) => format!("c{number}"),
        Immediate::Slice(data) => data.bits.to_string(),
        Immediate::Cell(cell) => cell_text(*cell),
        Immediate::Function(function) => function_text(*function),
    }
}

fn cell_text(CellId(cell): CellId) -> String {
    format!("cell{cell}")
}

fn function_text(FunctionId(function): FunctionId) -> String {
    format!("f{function}")
}

/// Whether there is only one thing that the instruction can give.
fn gives_one(op: Op) -> bool {
    match op.effect() {
        Effect::Fixed { gives, .. } | Effect::Gathered { gives, .. } => gives.len() == 1,
        Effect::Counted { gives, .. } => gives.count == Amount::Known(1),
        Effect::Either { .. }
        | Effect::Nulls { .. }
        | Effect::Control(_)
        | Effect::Moves(_)
        | Effect::Undescribed => false,
    }
}

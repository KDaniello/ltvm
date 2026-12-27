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
    collections::BTreeSet,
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
pub struct TermId(u32);

/// All terms of a module, each once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pool {
    list: Vec<Term>,
    inputs: Vec<Inputs>,
    /// The mark of each term with its id. Terms are long, and a mark is one number.
    known: BTreeSet<(u64, TermId)>,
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

impl TermId {
    fn place(self) -> usize {
        usize::try_from(self.0).expect("so many terms have fitted into memory")
    }
}

impl Pool {
    /// The first term is that of a value which never is.
    pub(crate) const NEVER: TermId = TermId(0);

    pub(crate) fn new() -> Self {
        let mut pool = Self {
            list: Vec::new(),
            inputs: Vec::new(),
            known: BTreeSet::new(),
        };
        pool.add(Term::OneOf(Vec::new()));
        pool
    }

    pub(crate) fn add(&mut self, term: Term) -> TermId {
        let mark = mark_of(&term);
        let known = self.find(mark, |own| *own == term);
        known.unwrap_or_else(|| self.add_new(mark, term))
    }

    /// What an instruction gives, as [`Term::Result`] tells it. Nothing is copied if it
    /// is known already.
    pub(crate) fn add_result(
        &mut self,
        op: Op,
        immediates: &[Immediate],
        args: &[TermId],
        index: usize,
    ) -> TermId {
        let mark = mark_of_result(op, immediates, args, index);
        let known = self.find(mark, |own| {
            matches!(own, Term::Result { op: own, immediates: written, args: given, index: at }
                if (*own, *at) == (op, index) && written == immediates && given == args)
        });
        known.unwrap_or_else(|| {
            let term = Term::Result {
                op,
                immediates: immediates.to_vec(),
                args: args.to_vec(),
                index,
            };
            self.add_new(mark, term)
        })
    }

    /// The term with this mark that is the right one.
    fn find(&self, mark: u64, is_same: impl Fn(&Term) -> bool) -> Option<TermId> {
        let known = self.known.range((mark, TermId(0))..);
        let mut known = known.take_while(|(own, _)| *own == mark);
        let found = known.find(|(_, id)| is_same(self.term(*id)));
        found.map(|(_, id)| *id)
    }

    fn add_new(&mut self, mark: u64, term: Term) -> TermId {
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
        let id = u32::try_from(self.list.len());
        let id = TermId(id.expect("memory ends before the names do"));
        self.list.push(term);
        self.inputs.push(inputs);
        self.known.insert((mark, id));
        id
    }

    pub(crate) fn term(&self, id: TermId) -> &Term {
        let term = self.list.get(id.place());
        term.expect("an id comes from its own pool")
    }

    pub(crate) fn inputs(&self, id: TermId) -> Inputs {
        let inputs = self.inputs.get(id.place());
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
        if ways.len() <= WAYS_MAX && !ways.iter().any(is_mixed) {
            return match ways.as_slice() {
                [one] => *one,
                _ => self.add(Term::OneOf(ways)),
            };
        }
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

/// A number that is the same for equal terms, and mostly another one for others.
fn mark_of(term: &Term) -> u64 {
    match term {
        Term::Input(input) => mixed(1, u64::from(input.alone().0)),
        Term::Number(number) => mixed(2, mark_of_number(number)),
        Term::Slice(data) => mixed(3, mark_of_data(data)),
        Term::Cell(CellId(cell)) => mixed_place(4, *cell),
        Term::Null => 5,
        Term::Code(FunctionId(function)) => mixed_place(6, *function),
        Term::Result {
            op,
            immediates,
            args,
            index,
        } => mark_of_result(*op, immediates, args, *index),
        Term::OneOf(ways) => mark_of_ids(7, ways),
        Term::Mix(inputs) => mixed(8, u64::from(inputs.0)),
    }
}

fn mark_of_result(op: Op, immediates: &[Immediate], args: &[TermId], index: usize) -> u64 {
    let mark = mixed_place(mixed(9, u64::from(op.code())), index);
    let written = immediates.iter().map(|immediate| match immediate {
        Immediate::Number(number) => mark_of_number(number),
        Immediate::Register(Register(number)) => u64::from(*number),
        Immediate::Slice(data) => mark_of_data(data),
        Immediate::Cell(CellId(place)) | Immediate::Function(FunctionId(place)) => {
            mixed_place(1, *place)
        }
    });
    mark_of_ids(written.fold(mark, mixed), args)
}

fn mark_of_number(number: &Int) -> u64 {
    // The great ones are few, so they may share a mark.
    number.to_i64().map_or(1, i64::cast_unsigned)
}

fn mark_of_data(data: &Data) -> u64 {
    let bytes = data.bits.bytes().iter();
    let mark = bytes.fold(1, |mark, byte| mixed(mark, u64::from(*byte)));
    let refs = data.refs.iter();
    refs.fold(mark, |mark, CellId(place)| mixed_place(mark, *place))
}

fn mark_of_ids(mark: u64, ids: &[TermId]) -> u64 {
    let ids = ids.iter().map(|TermId(id)| u64::from(*id));
    ids.fold(mark, mixed)
}

fn mixed_place(mark: u64, place: usize) -> u64 {
    mixed(mark, u64::try_from(place).unwrap_or(u64::MAX))
}

/// The number put into the mark so that every bit of it counts: the golden ratio
/// spreads them.
fn mixed(mark: u64, number: u64) -> u64 {
    let mark = (mark.rotate_left(5) ^ number).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mark ^ mark >> 32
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

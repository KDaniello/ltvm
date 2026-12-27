//! The blocks of one function while they are being found.
//!
//! A block is a place in the code together with all that is known on the way
//! there: which code the registers hold, how high the stack is and what lies
//! on it. If the code comes to the same place and knows the same, it is the
//! same block, and only the values differ. So a loop closes, and two ways
//! that meet go on as one.
//!
//! Of the numbers and nulls on the stack nothing is known where a turn of a loop
//! begins. Else the first turn, which finds others than the next ones, would be a
//! block of its own, and a loop would have several ways in.
//!
//! Every block takes the whole stack as parameters. Most of them turn out to
//! be needless and are removed in [`tidy`](crate::tidy).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    vec::Vec,
};
use core::mem::take;

use ltvm::{Below, BlockId, Target, Value};

use crate::{
    conts::{ContId, Conts, Registers},
    stack::{Slot, Stack},
};

/// Where the code is and what is known there.
#[derive(Clone)]
pub(crate) struct State {
    /// What runs next. Its own registers are in place already.
    pub(crate) at: ContId,
    pub(crate) registers: Registers,
    pub(crate) stack: Stack,
    /// What the code in the registers and on the stack keeps for itself: the
    /// counts of the `repeat` loops around this place, the values given to code
    /// and those that are out of its reach. The older ones come first.
    pub(crate) kept: Vec<Slot>,
    /// What lies under the stack that is known.
    pub(crate) below: Below,
}

/// A state without its values. Where the stack holds one, nothing is written down.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Shape {
    at: ContId,
    registers: Registers,
    below: Below,
    /// How many slots the stack has, and how many are kept.
    height: usize,
    kept: usize,
    /// What is no value, with its place: first on the stack, then above it among what
    /// is kept.
    known: Vec<(usize, Slot)>,
}

/// How a block starts.
struct Start {
    shape: Rc<Shape>,
    /// The name of its first value. The others follow in the order of the parameters.
    first: Value,
}

#[derive(Default)]
pub(crate) struct Sketch {
    /// How every block starts. The list grows as blocks are lifted.
    starts: Vec<Start>,
    known: BTreeMap<Rc<Shape>, BlockId>,
    named: u32,
    /// Whether the function may come back with other code in the registers
    /// than its caller had there.
    pub(crate) leaks: bool,
    /// The registers that hold other code than at the start somewhere in it.
    pub(crate) changed: BTreeSet<usize>,
    pub(crate) reach: Reach,
}

/// Whether the function may still be lifted again with more parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reach {
    #[default]
    Open,
    Deepest,
}

impl State {
    /// How much there is to look at.
    pub(crate) fn size(&self) -> usize {
        1 + self.stack.slots().len() + self.kept.len()
    }

    /// Sets the state before the code: puts its registers in place.
    pub(crate) fn enter(&mut self, conts: &mut Conts, id: ContId) {
        let cont = conts.cont(id);
        for (register, saved) in self.registers.0.iter_mut().zip(cont.saved) {
            *register = saved.unwrap_or(*register);
        }
        self.at = conts.plain(cont.kind);
        // What belongs to code that is gone goes with it.
        let led_to = self.code().chain([self.at]);
        let needed = led_to.map(|id| conts.needs(id)).max();
        self.kept.truncate(needed.unwrap_or(0));
    }

    /// The code in the registers and on the stack.
    pub(crate) fn code(&self) -> impl Iterator<Item = ContId> {
        let slots = self.stack.slots().iter().filter_map(|slot| match slot {
            Slot::Code(id) => Some(*id),
            Slot::Value(_) | Slot::Number(_) | Slot::Null | Slot::Methods => None,
        });
        self.registers.0.into_iter().chain(slots)
    }

    /// Every value it holds, in the order of the parameters: what is kept
    /// from the newest on, then the stack from the bottom up.
    pub(crate) fn values(&self) -> impl Iterator<Item = Value> {
        let kept = self.kept.iter().rev().chain(self.stack.slots());
        kept.filter_map(|slot| match slot {
            Slot::Value(value) => Some(*value),
            Slot::Number(_) | Slot::Null | Slot::Code(_) | Slot::Methods => None,
        })
    }

    /// The same in a list that takes no more memory than they do: there is one for every
    /// way of a function, and each has the whole stack in it.
    pub(crate) fn listed(&self) -> Vec<Value> {
        let mut list = Vec::with_capacity(self.values().count());
        list.extend(self.values());
        list
    }

    /// Gives all that it holds to the code that runs next. What is left here only tells
    /// what the registers hold and whether something was missing.
    pub(crate) fn hand_over(&mut self) -> Self {
        Self {
            at: self.at,
            registers: self.registers,
            stack: self.stack.hand_over(),
            kept: take(&mut self.kept),
            below: self.below,
        }
    }

    /// Every place that is known to hold a number or a null.
    pub(crate) fn constants(&mut self) -> impl Iterator<Item = &mut Slot> {
        let slots = self.kept.iter_mut().chain(self.stack.slots_mut());
        slots.filter(|slot| matches!(slot, Slot::Number(_) | Slot::Null))
    }

    fn shape(&self) -> Shape {
        let slots = self.stack.slots().iter().chain(&self.kept).enumerate();
        let known = slots.filter(|(_, slot)| !matches!(slot, Slot::Value(_)));
        Shape {
            at: self.at,
            registers: self.registers,
            below: self.below,
            height: self.stack.slots().len(),
            kept: self.kept.len(),
            known: known.map(|(place, slot)| (place, *slot)).collect(),
        }
    }
}

impl Start {
    fn state(&self) -> State {
        let Self { shape, first } = self;
        let mut names = (first.0..).map(Value);
        let mut slot_at = |place: usize| {
            let known = shape
                .known
                .binary_search_by_key(&place, |(place, _)| *place);
            let known = known.ok().and_then(|known| shape.known.get(known));
            known.map_or_else(
                || Slot::Value(names.next().expect("the names were given")),
                |(_, slot)| *slot,
            )
        };
        // The names are given in the order of the parameters, as `values` tells them.
        let kept = shape.height..shape.height + shape.kept;
        let mut kept: Vec<Slot> = kept.rev().map(&mut slot_at).collect();
        kept.reverse();
        State {
            at: shape.at,
            registers: shape.registers,
            stack: Stack::new((0..shape.height).map(slot_at).collect()),
            kept,
            below: shape.below,
        }
    }
}

impl Sketch {
    pub(crate) fn new_value(&mut self) -> Value {
        let value = Value(self.named);
        self.named = self
            .named
            .checked_add(1)
            .expect("memory ends before the names do");
        value
    }

    /// The state in which a block starts, if the block is found.
    pub(crate) fn state(&self, block: BlockId) -> Option<State> {
        self.starts.get(block.0).map(Start::state)
    }

    /// What the registers hold as the function starts.
    pub(crate) fn first_registers(&self) -> Option<Registers> {
        self.starts.first().map(|start| start.shape.registers)
    }

    /// The block that starts so, with the values it is given now.
    pub(crate) fn target(&mut self, state: &State) -> Target {
        let args = state.listed();
        let shape = Rc::new(state.shape());
        if let Some(block) = self.known.get(&shape) {
            let block = *block;
            return Target { block, args };
        }
        let block = BlockId(self.starts.len());
        let first = Value(self.named);
        for _ in &args {
            self.new_value();
        }
        self.known.insert(Rc::clone(&shape), block);
        self.starts.push(Start { shape, first });
        Target { block, args }
    }
}

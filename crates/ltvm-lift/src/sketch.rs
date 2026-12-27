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
    vec::Vec,
};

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

/// A state without its values.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Shape {
    at: ContId,
    registers: Registers,
    slots: Vec<Slot>,
    kept: Vec<Slot>,
    below: Below,
}

#[derive(Default)]
pub(crate) struct Sketch {
    /// How every block starts. The list grows as blocks are lifted.
    states: Vec<State>,
    known: BTreeMap<Shape, BlockId>,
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
    pub(crate) fn values(&mut self) -> Vec<&mut Value> {
        let kept = self.kept.iter_mut().rev().filter_map(Slot::value_mut);
        let slots = self.stack.values();
        kept.chain(slots).collect()
    }

    /// Every place that is known to hold a number or a null.
    pub(crate) fn constants(&mut self) -> impl Iterator<Item = &mut Slot> {
        let slots = self.kept.iter_mut().chain(self.stack.slots_mut());
        slots.filter(|slot| matches!(slot, Slot::Number(_) | Slot::Null))
    }

    fn shape(&self) -> Shape {
        let nameless = |slot: &Slot| match slot {
            Slot::Value(_) => Slot::Value(Value(0)),
            Slot::Number(_) | Slot::Null | Slot::Code(_) | Slot::Methods => *slot,
        };
        Shape {
            at: self.at,
            registers: self.registers,
            slots: self.stack.slots().iter().map(nameless).collect(),
            kept: self.kept.iter().map(nameless).collect(),
            below: self.below,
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

    pub(crate) fn state(&self, block: BlockId) -> Option<&State> {
        self.states.get(block.0)
    }

    /// The block that starts so, with the values it is given now.
    pub(crate) fn target(&mut self, mut state: State) -> Target {
        let args = state.values().iter().map(|value| **value).collect();
        let shape = state.shape();
        if let Some(block) = self.known.get(&shape) {
            return Target {
                block: *block,
                args,
            };
        }
        let block = BlockId(self.states.len());
        for value in state.values() {
            *value = self.new_value();
        }
        self.known.insert(shape, block);
        self.states.push(state);
        Target { block, args }
    }
}

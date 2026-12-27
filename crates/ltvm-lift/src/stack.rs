//! The stack as it looks while code is lifted: names of values instead of the
//! values themselves.
//!
//! Some things are known already and are no values yet: the code that
//! `pushcont` puts there is mostly gone before anything runs. They get a name
//! only if an instruction needs one.
//!
//! When a command takes more than there is, the stack counts how much was
//! missing. The function is then lifted again with so many more parameters.

use alloc::vec::Vec;
use core::mem::take;

use ltvm::Value;
use ltvm_asm::{Move, Operand, reach, shuffle};

use crate::conts::ContId;

/// What lies at one place of the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Value(Value),
    /// A number that an instruction always leaves, such as the `-1` of a quiet
    /// one that went well.
    Number(i64),
    Null,
    Code(ContId),
    /// The method table.
    Methods,
}

/// The last slot is the top.
#[derive(Clone, Default)]
pub(crate) struct Stack {
    slots: Vec<Slot>,
    /// How many slots were taken from below the bottom.
    lacked: usize,
}

impl Stack {
    pub(crate) fn new(slots: Vec<Slot>) -> Self {
        Self { slots, lacked: 0 }
    }

    /// Becomes a copy of another one in the memory that it has.
    pub(crate) fn copy(&mut self, other: &Self) {
        self.slots.clone_from(&other.slots);
        self.lacked = other.lacked;
    }

    /// Gives all the slots away. How many were missing is still known.
    pub(crate) fn hand_over(&mut self) -> Self {
        Self {
            slots: take(&mut self.slots),
            lacked: self.lacked,
        }
    }

    pub(crate) fn push(&mut self, slot: Slot) {
        self.slots.push(slot);
    }

    pub(crate) fn pop(&mut self) -> Slot {
        self.top(1);
        self.slots.pop().expect("one slot is there now")
    }

    /// Removes so many slots from the top.
    pub(crate) fn take(&mut self, count: usize) -> Vec<Slot> {
        self.top(count);
        self.slots.split_off(self.slots.len() - count)
    }

    /// The same for slots that are surely there and that nobody needs.
    pub(crate) fn drop(&mut self, count: usize) {
        self.slots.truncate(self.slots.len() - count);
    }

    /// So many slots from the top, the last one topmost. Those that are not
    /// there are made up and counted in [`Stack::lacked`].
    pub(crate) fn top(&mut self, count: usize) -> &mut [Slot] {
        let lack = count.saturating_sub(self.slots.len());
        self.lacked += lack;
        self.slots.splice(0..0, (0..lack).map(|_| Slot::Null));
        let deeper = self.slots.len() - count;
        self.slots.split_at_mut(deeper).1
    }

    /// Makes the moves of a command that only rearranges the stack.
    pub(crate) fn shuffle(&mut self, moves: &[Move], operands: &[Operand]) {
        self.top(reach(moves, operands));
        shuffle(&mut self.slots, moves, operands);
    }

    /// Puts so many copies of a slot under so many others.
    pub(crate) fn insert(&mut self, slot: Slot, count: usize, under: usize) {
        self.top(under);
        let place = self.slots.len() - under;
        self.slots.splice(place..place, (0..count).map(|_| slot));
    }

    pub(crate) fn slots_mut(&mut self) -> &mut [Slot] {
        &mut self.slots
    }

    pub(crate) fn lacked(&self) -> usize {
        self.lacked
    }

    pub(crate) fn slots(&self) -> &[Slot] {
        &self.slots
    }
}

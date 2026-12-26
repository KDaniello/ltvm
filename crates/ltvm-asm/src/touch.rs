//! What an instruction does besides taking values and giving others.
//!
//! Most do nothing else: the same values give the same answer, and nobody can
//! tell how often it was asked. Those that are not so are few, and they work with
//! some part of the machine:
//!
//! | Part      | What it is                                                   |
//! |-----------|--------------------------------------------------------------|
//! | `STORAGE` | `c4`, what the contract keeps between runs                   |
//! | `ACTIONS` | `c5`, the messages it sends and all else it asks of the network |
//! | `GLOBALS` | the values of `c7` after the first one                       |
//! | `CONTEXT` | the first one: the time, the message, the balance            |
//! | `RANDOM`  | the seed in it, which every random number changes            |
//! | `GAS`     | how much is spent, and how much may be                       |
//!
//! That every instruction costs gas is not told here, and that any of them can
//! fail for want of it is not either.

use core::fmt;

use crate::effect::{Control, Effect};

pub(crate) const NOTHING: Parts = Parts::NOTHING;
pub(crate) const STORAGE: Parts = Parts::STORAGE;
pub(crate) const ACTIONS: Parts = Parts::ACTIONS;
pub(crate) const GLOBALS: Parts = Parts::GLOBALS;
pub(crate) const CONTEXT: Parts = Parts::CONTEXT;
pub(crate) const RANDOM: Parts = Parts::RANDOM;
pub(crate) const GAS: Parts = Parts::GAS;

const NAMES: [(Parts, &str); 6] = [
    (STORAGE, "storage"),
    (ACTIONS, "actions"),
    (GLOBALS, "globals"),
    (CONTEXT, "context"),
    (RANDOM, "random"),
    (GAS, "gas"),
];

/// What an instruction works with, and whether it can end the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    pub reads: Parts,
    pub writes: Parts,
    /// Whether it can fail though every value is of the right kind. False only
    /// if it is known that it never does.
    pub can_fail: bool,
}

/// Parts of the machine, one or several.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Parts(u8);

impl Parts {
    pub const NOTHING: Self = Self(0);
    pub const STORAGE: Self = Self(1);
    pub const ACTIONS: Self = Self(1 << 1);
    pub const GLOBALS: Self = Self(1 << 2);
    pub const CONTEXT: Self = Self(1 << 3);
    pub const RANDOM: Self = Self(1 << 4);
    pub const GAS: Self = Self(1 << 5);
    pub const ALL: Self = Self((1 << 6) - 1);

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

impl Touch {
    /// What follows from the way it works with the stack. An instruction that
    /// goes elsewhere runs code there, and that can do anything.
    pub(crate) const fn of(effect: Effect) -> Self {
        const REGISTERS: Parts = STORAGE.or(ACTIONS).or(GLOBALS).or(CONTEXT).or(RANDOM);
        let (reads, writes, can_fail) = match effect {
            Effect::Fixed { .. }
            | Effect::Counted { .. }
            | Effect::Gathered { .. }
            | Effect::Either { .. }
            | Effect::Nulls { .. }
            | Effect::Control(Control::Throw { .. } | Control::Change(_)) => {
                (NOTHING, NOTHING, true)
            }
            Effect::Moves(_) | Effect::Control(Control::PushCode(_) | Control::PushDictionary) => {
                (NOTHING, NOTHING, false)
            }
            Effect::Control(Control::PushRegister) => (REGISTERS, NOTHING, false),
            Effect::Control(Control::PopRegister) => (NOTHING, REGISTERS, true),
            Effect::Control(_) | Effect::Undescribed => (Parts::ALL, Parts::ALL, true),
        };
        Self {
            reads,
            writes,
            can_fail,
        }
    }
}

impl fmt::Display for Parts {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut is_first = true;
        for (part, name) in NAMES {
            if self.and(part) == NOTHING {
                continue;
            }
            if !is_first {
                write!(out, ",")?;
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

impl fmt::Debug for Parts {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Parts({self})")
    }
}

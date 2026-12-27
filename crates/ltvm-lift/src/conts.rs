//! Code that is known while a function is lifted, and where it returns.
//!
//! The machine calls code with registers written into it a continuation. When
//! it is run, those registers are put in place first. Nearly every jump of a
//! contract leads through one, so `lift` keeps the same picture: which code
//! stands in `c0` to `c3`, and what stands in the registers of that code.
//!
//! Every continuation is stored once and named by its number. Two that do the
//! same have the same number, and that is how the blocks of a loop meet.
//!
//! The turns of loops are those of [`continuation.cpp`].
//!
//! [`continuation.cpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/continuation.cpp#L373-L640

use alloc::{collections::BTreeMap, vec::Vec};

use ltvm::Below;
use ltvm_asm::BodyId;

/// The numbers of the registers with code.
pub(crate) const C0: usize = 0;
pub(crate) const C1: usize = 1;
pub(crate) const C2: usize = 2;
pub(crate) const C3: usize = 3;

/// The place of a continuation in [`Conts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ContId(usize);

/// Code, and the registers that are put in place before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Cont {
    pub(crate) kind: Kind,
    pub(crate) saved: [Option<ContId>; 4],
}

/// What the code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// What the function found in `c0`: the return to its caller.
    Return,
    /// What it found in `c1`.
    ReturnAlt,
    /// What it found in `c2`. An error goes there and leaves the function.
    Fail,
    /// The end of the whole contract, or code that is not known.
    Unknown,
    /// The commands of a body from this one on.
    Code {
        body: BodyId,
        at: usize,
    },
    /// Code that begins with values of its own at the bottom of the stack and
    /// with some data registers set, a bit for each. The values lie among those
    /// that the state keeps, from `start` on, and those of the registers after
    /// them.
    Given {
        code: ContId,
        start: usize,
        slots: usize,
        registers: u8,
    },
    /// The return from code that did not see the whole stack. The others lie
    /// among what the state keeps, and `below` tells what is under them.
    Rest {
        code: ContId,
        start: usize,
        slots: usize,
        below: Below,
        /// How many values come back. None if all.
        gives: Option<usize>,
    },
    /// The turn of a loop. What is left to count lies among what the state keeps
    /// under this number.
    Repeat {
        body: ContId,
        after: ContId,
        counter: usize,
    },
    Until {
        body: ContId,
        after: ContId,
    },
    While {
        condition: ContId,
        body: ContId,
        after: ContId,
        turn: Turn,
    },
    Again {
        body: ContId,
    },
}

/// What a `while` has just done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Turn {
    Condition,
    Body,
}

/// The registers with code, `c0` to `c3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Registers(pub(crate) [ContId; 4]);

/// Every continuation met so far.
#[derive(Default)]
pub(crate) struct Conts {
    list: Vec<Cont>,
    /// How many of the values that the state keeps each of them needs, with all
    /// it leads to.
    needs: Vec<usize>,
    known: BTreeMap<Cont, ContId>,
}

impl Kind {
    /// Whether it is run between two turns of a loop.
    pub(crate) fn is_turn(self) -> bool {
        matches!(
            self,
            Self::Repeat { .. } | Self::Until { .. } | Self::While { .. } | Self::Again { .. }
        )
    }

    fn leads_to(self) -> [Option<ContId>; 3] {
        match self {
            Self::Return | Self::ReturnAlt | Self::Fail | Self::Unknown | Self::Code { .. } => {
                [None; 3]
            }
            Self::Repeat { body, after, .. } | Self::Until { body, after } => {
                [Some(body), Some(after), None]
            }
            Self::While {
                condition,
                body,
                after,
                ..
            } => [Some(condition), Some(body), Some(after)],
            Self::Again { body } => [Some(body), None, None],
            Self::Given { code, .. } | Self::Rest { code, .. } => [Some(code), None, None],
        }
    }
}

impl Conts {
    pub(crate) fn add(&mut self, cont: Cont) -> ContId {
        if let Some(id) = self.known.get(&cont) {
            return *id;
        }
        let id = ContId(self.list.len());
        let saved = cont.saved.iter().flatten();
        let below = saved
            .copied()
            .chain(cont.kind.leads_to().into_iter().flatten());
        let below = below.map(|id| self.needs(id)).max();
        let own = match cont.kind {
            Kind::Repeat { counter, .. } => counter + 1,
            Kind::Rest { start, slots, .. } => start + slots,
            Kind::Given {
                start,
                slots,
                registers,
                ..
            } => start + slots + count_ones(registers),
            Kind::Return
            | Kind::ReturnAlt
            | Kind::Fail
            | Kind::Unknown
            | Kind::Code { .. }
            | Kind::Until { .. }
            | Kind::While { .. }
            | Kind::Again { .. } => 0,
        };
        self.needs.push(own.max(below.unwrap_or(0)));
        self.list.push(cont);
        self.known.insert(cont, id);
        id
    }

    /// With no registers written into it.
    pub(crate) fn plain(&mut self, kind: Kind) -> ContId {
        let saved = [None; 4];
        self.add(Cont { kind, saved })
    }

    pub(crate) fn cont(&self, id: ContId) -> Cont {
        *self
            .list
            .get(id.0)
            .expect("a continuation is named by its own list")
    }

    /// Writes a register into the code. One that is there already stays.
    pub(crate) fn save(&mut self, id: ContId, register: usize, value: ContId) -> ContId {
        let mut cont = self.cont(id);
        if let Some(place @ None) = cont.saved.get_mut(register) {
            *place = Some(value);
        }
        self.add(cont)
    }

    pub(crate) fn needs(&self, id: ContId) -> usize {
        let count = self.needs.get(id.0);
        *count.expect("a continuation is named by its own list")
    }

    pub(crate) fn has_saved(&self, id: ContId, register: usize) -> bool {
        matches!(self.cont(id).saved.get(register), Some(Some(_)))
    }
}

/// How many registers a set of bits names.
fn count_ones(registers: u8) -> usize {
    let count = registers.count_ones();
    usize::try_from(count).expect("a byte has eight bits")
}

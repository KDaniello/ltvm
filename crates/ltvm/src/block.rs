//! A straight piece of code: values come in, one exit ends it.
//!
//! TVM keeps values on a stack and speaks of places: the top one, the one
//! under it. A block speaks of the values themselves. Each gets a number
//! once and never changes, so a place on the stack is no longer needed to
//! tell two values apart.
//!
//! Where a list of values stands for a part of the stack, the last value is
//! the top.
//!
//! # Values and blocks
//!
//! A block may use its parameters, what its own instructions give, and any
//! value made in a block that every way to this one goes through. A parameter
//! is needed only where ways with different values meet:
//!
//! ```text
//! b0(v0):
//!     v1 = ctos v0
//!     v2, v3 = ldu v1, 1
//!     if v2 then b1 else b2
//! b1:
//!     v4, v5 = ldu v3, 8         v3 is made in b0
//!     jump b3(v4)
//! b2:
//!     v6 = pushint_4 0
//!     jump b3(v6)
//! b3(v7):                        v7 is v4 or v6
//! ```
//!
//! # Errors
//!
//! An instruction that fails ends the whole contract, unless its block has a
//! handler. Then the machine drops the stack and goes to the handler. The
//! exit of a block belongs to it: a wrong condition goes there too.

use alloc::vec::Vec;

use ltvm_asm::Op;

use crate::{inst::Inst, module::FunctionId};

/// Code without forks, entered only at its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// In the first block of a function, the part of the stack the function
    /// works with: as much as the way that takes most of it. A way that takes
    /// less runs with less. What lies deeper stays there after it.
    pub params: Vec<Value>,
    pub body: Vec<Inst>,
    pub exit: Exit,
    /// Where an error goes. The block there gets two more values after the
    /// ones named here: what was thrown with the error, and its code.
    pub handler: Option<Target>,
}

/// The place of a block in its function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlockId(pub usize);

/// A block to go to, and the values for its parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub block: BlockId,
    pub args: Vec<Value>,
}

/// The number of a value, unique within its function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Value(pub u32);

/// How control leaves a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Ends the function and leaves these values to the caller.
    Return(Vec<Value>),
    /// The same, but nothing else is left on the stack, not even what the
    /// caller had there: an error on the way here has emptied it.
    ReturnOnly(Vec<Value>),
    /// The same, but to the second place the caller has named, `c1`. If
    /// nobody has called, the contract ends with code 1.
    ReturnAlt(Vec<Value>),
    /// Throws this code, and a value if there is one. Without a handler that
    /// ends the contract: with an error, unless the code is 0 or 1.
    Throw {
        code: ErrorCode,
        arg: Option<Value>,
    },
    Jump(Target),
    /// Goes to `yes` if the number is not zero. Fails if it is no number.
    Branch {
        condition: Value,
        yes: Target,
        no: Target,
    },
    /// Goes to `after` if the count is zero or less. Otherwise to `again`,
    /// whose first parameter is the count less one and is not among the values
    /// named here. Fails with code 5 if the count takes more than 32 bits.
    Repeat {
        count: Value,
        again: Target,
        after: Target,
    },
    /// Runs an instruction that gives different values as it goes well or not.
    /// They are the last parameters of the block it leads to, not named here.
    /// The `-1` or `0` that the machine puts above them is not among them.
    Either {
        inst: Inst,
        yes: Target,
        no: Target,
    },
    /// Goes to the function with this method number and never comes back. It
    /// gets the values, and what lies under them on the stack. If there is no
    /// such method, goes to `missing`.
    Method {
        number: Value,
        values: Vec<Value>,
        missing: Target,
    },
    /// Runs code that is only a value here, such as code that has come in a
    /// message. It gets the values and what lies under them on the stack, and may
    /// leave anything there. Then the function `then` goes on with that. Without
    /// it the code itself returns to the caller.
    Run {
        code: Value,
        values: Vec<Value>,
        then: Option<FunctionId>,
    },
    /// The last instruction calls a function that never comes back.
    Unreachable,
    /// The code goes on, but what it does could not be proven. It may work with
    /// more of the stack than the parameters show, and find other code in the
    /// registers `c0` to `c3`. Of the stack only those places are here that
    /// have a value: code that is known only on the way is left out.
    Unknown {
        reason: Reason,
        values: Vec<Value>,
    },
}

/// The code a contract fails with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Known(ExitCode),
    /// Found out as the contract runs. Fails with code 5 if it takes more than
    /// 16 bits.
    Value(Value),
}

/// The code a contract fails with, as the network reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExitCode(pub u16);

/// What stopped the understanding of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The bits match no known instruction.
    UnknownInstruction,
    /// The instruction is known, but not what it does to the values.
    UndescribedInstruction(Op),
    /// The target of a jump could not be proven.
    UnknownJump,
    /// The instruction takes more than there is after an error has emptied the
    /// stack. It is sure to fail, but the code of that error is not known.
    EmptyStack,
    /// The code leads to more places than are worth following.
    TooLarge,
}

/// A way out of a block. The exit itself can make values for it.
#[derive(Debug)]
pub struct Way<T> {
    pub target: T,
    pub made: Made,
}

/// Which parameters of the target the exit makes, and does not name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    Nothing,
    First,
    Last,
}

impl BlockId {
    /// To go there with these values for its parameters.
    #[must_use]
    pub fn with(self, args: &[Value]) -> Target {
        Target {
            block: self,
            args: args.to_vec(),
        }
    }
}

impl Block {
    /// Every way out of the block, that of an error last.
    pub fn ways(&self) -> impl Iterator<Item = Way<&Target>> {
        let handler = self.handler.iter().map(|target| Way {
            target,
            made: Made::Last,
        });
        self.exit_ways().chain(handler)
    }

    /// The ways that the exit leads, without that of an error.
    pub(crate) fn exit_ways(&self) -> impl Iterator<Item = Way<&Target>> {
        let exits = match &self.exit {
            Exit::Jump(target)
            | Exit::Method {
                missing: target, ..
            } => [Some((target, Made::Nothing)), None],
            Exit::Branch { yes, no, .. } => [Some((yes, Made::Nothing)), Some((no, Made::Nothing))],
            Exit::Repeat { again, after, .. } => {
                [Some((again, Made::First)), Some((after, Made::Nothing))]
            }
            Exit::Either { yes, no, .. } => [Some((yes, Made::Last)), Some((no, Made::Last))],
            Exit::Unreachable
            | Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Run { .. }
            | Exit::Unknown { .. } => [None, None],
        };
        let ways = exits.into_iter().flatten();
        ways.map(|(target, made)| Way { target, made })
    }

    /// The same ways in the same order, to be changed.
    pub fn ways_mut(&mut self) -> impl Iterator<Item = Way<&mut Target>> {
        let exits = match &mut self.exit {
            Exit::Jump(target)
            | Exit::Method {
                missing: target, ..
            } => [Some((target, Made::Nothing)), None],
            Exit::Branch { yes, no, .. } => [Some((yes, Made::Nothing)), Some((no, Made::Nothing))],
            Exit::Repeat { again, after, .. } => {
                [Some((again, Made::First)), Some((after, Made::Nothing))]
            }
            Exit::Either { yes, no, .. } => [Some((yes, Made::Last)), Some((no, Made::Last))],
            Exit::Unreachable
            | Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Throw { .. }
            | Exit::Run { .. }
            | Exit::Unknown { .. } => [None, None],
        };
        let handler = self.handler.as_mut().map(|target| (target, Made::Last));
        let ways = exits.into_iter().flatten().chain(handler);
        ways.map(|(target, made)| Way { target, made })
    }

    /// Every value that is made here: the parameters, then the results.
    pub fn makes(&self) -> impl Iterator<Item = Value> {
        let results = self.body.iter().flat_map(|inst| &inst.results);
        self.params.iter().chain(results).copied()
    }

    /// Every value that is read here, and those that are handed on.
    pub fn reads(&self) -> impl Iterator<Item = Value> {
        let args = self.body.iter().flat_map(|inst| &inst.args);
        let handed = self.ways().flat_map(|way| &way.target.args);
        args.chain(handed).copied().chain(self.exit.reads())
    }
}

impl Exit {
    /// The values that the exit reads itself, without those it hands on.
    #[must_use]
    pub fn reads(&self) -> Vec<Value> {
        match self {
            Self::Return(values)
            | Self::ReturnOnly(values)
            | Self::ReturnAlt(values)
            | Self::Unknown { values, .. } => values.clone(),
            Self::Throw { code, arg } => {
                let code = match code {
                    ErrorCode::Known(_) => None,
                    ErrorCode::Value(value) => Some(*value),
                };
                arg.iter().copied().chain(code).collect()
            }
            Self::Unreachable | Self::Jump(_) => Vec::new(),
            Self::Branch { condition, .. } => [*condition].into(),
            Self::Repeat { count, .. } => [*count].into(),
            Self::Either { inst, .. } => inst.args.clone(),
            Self::Method { number, values, .. } => {
                values.iter().copied().chain([*number]).collect()
            }
            Self::Run { code, values, .. } => values.iter().copied().chain([*code]).collect(),
        }
    }

    /// What the function gives back to its caller here.
    pub(crate) fn returned(&self) -> Option<&[Value]> {
        match self {
            Self::Return(values) | Self::ReturnOnly(values) => Some(values),
            Self::ReturnAlt(_)
            | Self::Throw { .. }
            | Self::Unreachable
            | Self::Jump(_)
            | Self::Branch { .. }
            | Self::Repeat { .. }
            | Self::Either { .. }
            | Self::Method { .. }
            | Self::Run { .. }
            | Self::Unknown { .. } => None,
        }
    }

    /// The same values in the same order, to be changed.
    pub fn reads_mut(&mut self) -> Vec<&mut Value> {
        match self {
            Self::Return(values)
            | Self::ReturnOnly(values)
            | Self::ReturnAlt(values)
            | Self::Unknown { values, .. } => values.iter_mut().collect(),
            Self::Throw { code, arg } => {
                let code = match code {
                    ErrorCode::Known(_) => None,
                    ErrorCode::Value(value) => Some(value),
                };
                arg.iter_mut().chain(code).collect()
            }
            Self::Unreachable | Self::Jump(_) => Vec::new(),
            Self::Branch { condition, .. } => [condition].into(),
            Self::Repeat { count, .. } => [count].into(),
            Self::Either { inst, .. } => inst.args.iter_mut().collect(),
            Self::Method { number, values, .. } => values.iter_mut().chain([number]).collect(),
            Self::Run { code, values, .. } => values.iter_mut().chain([code]).collect(),
        }
    }
}

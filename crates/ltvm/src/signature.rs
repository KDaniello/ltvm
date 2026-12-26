//! What a call can rely on: how many values a function takes and gives.
//!
//! A function has no such line in the bytecode. It follows from its blocks, and
//! only if all of them agree.

use crate::block::{Block, Exit};

/// How many values a function takes and gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signature {
    pub takes: usize,
    /// None if it never comes back.
    pub gives: Option<usize>,
    /// What is left under the values it gives, on the way that leaves least.
    pub leaves: Below,
}

/// What lies on the stack under the values that are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Below {
    /// What the caller has left there.
    Caller,
    /// Nothing: an error has emptied the stack.
    Nothing,
}

impl Signature {
    /// None if the function does not always come back with equally many values,
    /// or if it is not known where it goes.
    #[must_use]
    pub fn find(blocks: &[Block]) -> Option<Self> {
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
                | Exit::Run { .. }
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

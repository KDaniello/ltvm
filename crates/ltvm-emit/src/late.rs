//! Constants that wait until something reads them.
//!
//! One that is pushed where the IR has it lies on the stack until it is read, and all
//! that is taken from below it costs more:
//!
//! ```text
//! v2 = pushint_8 100            mul
//! v3 = mul v0, v1               pushint_8 100
//! v4 = add v3, v2               add
//! ```

use alloc::vec::Vec;

use ltvm::Value;
use ltvm_asm::{Parts, arithmetic};

use crate::subject::Written;

/// Those of one block that are not pushed yet.
#[derive(Clone, Default)]
pub(crate) struct Late<'a> {
    waiting: Vec<(Value, &'a Written<'a>)>,
}

impl<'a> Late<'a> {
    /// Takes the instruction if all it does is push something that is always the
    /// same.
    pub(crate) fn take_in(&mut self, written: &'a Written<'a>) -> bool {
        let inst = written.inst;
        let touch = inst.op.touch();
        let is_quiet = touch.reads == Parts::NOTHING && touch.writes == Parts::NOTHING;
        let ([], [value]) = (inst.args.as_slice(), inst.results.as_slice()) else {
            return false;
        };
        let can_wait = is_quiet && !touch.can_fail;
        if can_wait {
            self.waiting.push((*value, written));
        }
        can_wait
    }

    pub(crate) fn find(&self, value: Value) -> Option<&'a Written<'a>> {
        let mut waiting = self.waiting.iter();
        let (_, written) = waiting.find(|(own, _)| *own == value)?;
        Some(written)
    }

    pub(crate) fn take(&mut self, value: Value) -> Option<(Value, &'a Written<'a>)> {
        let place = self.waiting.iter().position(|(own, _)| *own == value)?;
        Some(self.waiting.remove(place))
    }

    /// Whether pushing it once more costs no more than a copy of it.
    pub(crate) fn is_cheap(&self, value: Value) -> bool {
        self.find(value).is_some_and(|Written { inst, .. }| {
            let is_short = inst.op.bits() == 8 && inst.op.layout().is_empty();
            is_short || inst.op == arithmetic::PUSHINT_4
        })
    }

    /// Those that nothing in the block has read, in their order.
    pub(crate) fn waiting(self) -> Vec<(Value, &'a Written<'a>)> {
        self.waiting
    }
}

//! Code that is only a value: what it does is known when the contract runs.
//!
//! A contract that updates itself runs code from a message, and it is nowhere
//! in the bytecode. It may leave anything on the stack and in the registers. So
//! what follows it is a function of its own, which starts with nothing known:
//!
//! ```text
//! ctos, bless, execute, inc         run v3 then f7
//!                                   f7: v1 = inc v0
//! ```
//!
//! The same is done with a call of a method if it is not known how many values
//! it gives back.

use ltvm::{Below, Exit, Immediate, Value};
use ltvm_asm::{Command, End, Op, Register, control};

use crate::{
    contract::Halt,
    conts::{C3, Cont, ContId, Kind},
    path::Path,
    stack::Slot,
    steer::UNKNOWN_JUMP,
};

#[expect(
    clippy::multiple_inherent_impl,
    reason = "a path does several kinds of work, and each has its file"
)]
impl Path<'_, '_> {
    /// Runs a value as code. It comes back to `next`, or if there is none, to
    /// where `c0` leads.
    pub(crate) fn run_value(&mut self, code: Value, next: Option<ContId>) -> Result<Exit, Halt> {
        let [c0, ways @ .., _] = self.state.registers.0;
        // It can look at the registers, so they must be as the function has
        // found them.
        let kinds = [Kind::ReturnAlt, Kind::Fail];
        let is_plain = ways == kinds.map(|kind| self.contract.conts.plain(kind));
        let is_free = self.contract.conts.needs(c0) == 0 && self.state.below == Below::Caller;
        if !is_plain || !is_free || !self.has_own_methods() {
            return Err(UNKNOWN_JUMP);
        }
        let then = match next {
            Some(next) if !self.is_over(next) => Some((next, c0)),
            Some(_) | None => self.goes_back(c0)?,
        };
        let values = self.all_values()?;
        Ok(Exit::Run {
            code,
            values,
            then: then.map(|(at, back)| self.contract.function_at(at, back)),
        })
    }

    /// Whether nothing is left of the code but the return.
    fn is_over(&self, code: ContId) -> bool {
        let Kind::Code { body, at } = self.contract.conts.cont(code).kind else {
            return false;
        };
        let body = self.contract.code.bodies.get(body.0);
        body.is_some_and(|body| body.end == End::Finished && at == body.commands.len())
    }

    /// Where the code in `c0` starts and what it returns to. None if it is the
    /// caller.
    fn goes_back(&mut self, c0: ContId) -> Result<Option<(ContId, ContId)>, Halt> {
        let Cont { kind, saved } = self.contract.conts.cont(c0);
        let [back, others @ ..] = saved;
        if others != [None; 3] {
            return Err(UNKNOWN_JUMP);
        }
        if kind == Kind::Return {
            return Ok(None);
        }
        let conts = &mut self.contract.conts;
        let back = back.unwrap_or_else(|| conts.plain(Kind::Unknown));
        Ok(Some((conts.plain(kind), back)))
    }

    /// Runs what is in `c3` with a number. It finds a method by it.
    pub(crate) fn run_by_number(&mut self, number: i64, op: Op) -> Result<Exit, Halt> {
        if !self.contract.has_dispatcher() {
            return Err(UNKNOWN_JUMP);
        }
        self.state.stack.push(Slot::Number(number));
        let read = [Immediate::Register(Register(3))].into();
        let code = self.push(control::PUSHCTR, read);
        let next = (op != control::JMPDICT).then_some(self.next);
        self.run_value(code, next)
    }

    /// Whether `c3` holds what the function has found there, or what it has put
    /// there from the stack.
    fn has_own_methods(&self) -> bool {
        let [.., c3] = self.state.registers.0;
        let start = self.sketch.state(ltvm::BlockId(0));
        let is_same = start.is_some_and(|start| start.registers.0.last() == Some(&c3));
        is_same || self.contract.conts.cont(c3).kind == Kind::Unknown
    }

    /// Puts a value into `c3`. No method can be found there any more. What was there
    /// can still be on the stack, and this is the last time to read it.
    pub(crate) fn lose_methods(&mut self, command: &Command) -> Result<(), Halt> {
        let mut stack = self.state.stack.clone();
        for slot in stack.slots_mut() {
            if matches!(slot, Slot::Code(id) if self.finds_methods(*id)) {
                *slot = Slot::Value(self.value(*slot)?);
            }
        }
        self.state.stack = stack;
        self.inst(command, 1, 0)?;
        let unknown = self.contract.conts.plain(Kind::Unknown);
        if let Some(c3) = self.state.registers.0.get_mut(C3) {
            *c3 = unknown;
        }
        self.sketch.leaks = true;
        self.sketch.changed.insert(C3);
        Ok(())
    }
}

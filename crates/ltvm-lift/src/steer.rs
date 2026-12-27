//! Commands that go elsewhere or change where the code will go.
//!
//! Each does to the registers what the machine does. A call puts the rest of
//! the code into `c0`, and the return takes it from there: neither is seen in
//! the blocks, which only show where the code went.
//!
//! The commands are carried out as in [`contops.cpp`], the call and the return
//! as in [`vm.cpp`].
//!
//! [`contops.cpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/contops.cpp
//! [`vm.cpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/vm.cpp#L129-L346

use alloc::vec;

use ltvm::{Below, ErrorCode, Exit, ExitCode, FunctionId, Immediate, Inst, Reason, Target, Value};
use ltvm_asm::{
    Amount, Command, Control, Cycle, Leaving, Op, Operand, Register, Saving, Source, Way, When,
    control,
};

use crate::{
    contract::Halt,
    conts::{C0, C1, C2, C3, ContId, Kind, Turn},
    path::Path,
    sketch::State,
    stack::Slot,
};

pub(crate) const UNKNOWN_JUMP: Halt = Halt::Stop(Reason::UnknownJump);

impl Path<'_, '_> {
    pub(crate) fn steer(
        &mut self,
        control: Control,
        command: &Command,
    ) -> Result<Option<Exit>, Halt> {
        let undescribed = Halt::Stop(Reason::UndescribedInstruction(command.op));
        match control {
            Control::Go(when, way) => self.go(when, way, command),
            Control::Choose { yes, no } => self.choose(yes, no, command).map(Some),
            Control::ReturnEither => self.return_either().map(Some),
            Control::Loop(cycle, body, leaving) => {
                self.start_loop(cycle, body, leaving, command).map(Some)
            }
            Control::Throw { takes, code } => self.throw(takes, code, command).map(Some),
            Control::Try => self.start_try().map(Some),
            Control::CallMethod => self.call_method(command),
            Control::JumpMethod => {
                let exit = self.call_method(command)?;
                Ok(Some(exit.unwrap_or_else(|| self.jump_back(C0))))
            }
            Control::PushDictionary => self.push_dictionary(command).map(|()| None),
            Control::FindMethod(saving) => self.find_method(saving, undescribed).map(Some),
            Control::PushCode(source) => {
                let code = self.source(source, command)?;
                self.state.stack.push(Slot::Code(code));
                Ok(None)
            }
            Control::CallWith(counts) => self.call_with(counts, command),
            Control::PushMethod => {
                self.push_method(command);
                Ok(None)
            }
            Control::Change(change) => self.change_code(change, command).map(|()| None),
            Control::PushRegister
            | Control::PopRegister
            | Control::SaveRegister { .. }
            | Control::SameAlt(_)
            | Control::ExchangeReturns
            | Control::AtExit
            | Control::AtExitAlt
            | Control::SetExitAlt => self.set_registers(control, command).map(|()| None),
        }
    }

    fn go(&mut self, when: When, way: Way, command: &Command) -> Result<Option<Exit>, Halt> {
        if (when, way) == (When::Always, Way::Call(Source::Stack))
            && let Some(id) = self.method_on_stack()
        {
            self.take_method();
            return self.call_by_number(id, control::CALLDICT);
        }
        if let (When::Always, Way::Call(Source::Stack) | Way::Jump(Source::Stack)) = (when, way)
            && let Some(Slot::Value(code)) = self.state.stack.slots().last().copied()
        {
            self.state.stack.pop();
            let next = matches!(way, Way::Call(_)).then(|| self.next());
            return self.run_value(code, next).map(Some);
        }
        let code = match way {
            Way::Call(source) | Way::Jump(source) => Some(self.source(source, command)?),
            Way::Return | Way::ReturnAlt => None,
        };
        let number = match when {
            When::Always => None,
            When::NotZero | When::Zero => Some(self.state.stack.pop()),
        };
        let stays = number.map(|number| (number, self.state.clone(), self.next()));
        let state = self.state.hand_over();
        let goes = match (way, code) {
            (Way::Call(_), Some(code)) => self.call(state, code),
            (Way::Jump(_), Some(code)) => (state, code),
            (Way::ReturnAlt, _) => self.back(state, C1),
            (Way::Return | Way::Call(_) | Way::Jump(_), _) => self.back(state, C0),
        };
        let Some((number, state, next)) = stays else {
            return Ok(Some(Exit::Jump(self.target(goes.0, goes.1))));
        };
        let stays = (state, next);
        let exit = match when {
            When::Always | When::NotZero => self.fork(number, goes, stays),
            When::Zero => self.fork(number, stays, goes),
        };
        exit.map(Some)
    }

    fn return_either(&mut self) -> Result<Exit, Halt> {
        let number = self.state.stack.pop();
        let (yes, no) = (self.state.clone(), self.state.hand_over());
        let yes = self.back(yes, C0);
        let no = self.back(no, C1);
        self.fork(number, yes, no)
    }

    fn choose(&mut self, yes: Source, no: Source, command: &Command) -> Result<Exit, Halt> {
        let no = self.source(no, command)?;
        let yes = self.source(yes, command)?;
        let number = self.state.stack.pop();
        let state = self.state.clone();
        let yes = self.call(state, yes);
        let state = self.state.hand_over();
        let no = self.call(state, no);
        self.fork(number, yes, no)
    }

    /// Code from the stack or from the command.
    fn source(&mut self, source: Source, command: &Command) -> Result<ContId, Halt> {
        match source {
            Source::Rest => Ok(self.next()),
            Source::Stack => self.pop_code(),
            Source::Operand(index) => match command.operands.get(usize::from(index)) {
                Some(Operand::Code(body)) => {
                    let code = Kind::Code { body: *body, at: 0 };
                    Ok(self.contract.conts.plain(code))
                }
                Some(_) | None => unreachable!("the table names operands that are code"),
            },
        }
    }

    pub(crate) fn pop_code(&mut self) -> Result<ContId, Halt> {
        match self.state.stack.pop() {
            Slot::Code(id) => Ok(id),
            Slot::Value(_) | Slot::Number(_) | Slot::Null | Slot::Methods => Err(UNKNOWN_JUMP),
        }
    }

    /// Code runs and comes back to the next command.
    fn call(&mut self, mut state: State, code: ContId) -> (State, ContId) {
        // Code with a return of its own does not come back.
        if !self.contract.conts.has_saved(code, C0) {
            let next = self.next();
            let [c0, ..] = &mut state.registers.0;
            *c0 = self.contract.conts.save(next, C0, *c0);
        }
        (state, code)
    }

    /// The return to `c0` or to `c1`. The register is empty after it.
    fn back(&mut self, mut state: State, register: usize) -> (State, ContId) {
        let place = state.registers.0.get_mut(register);
        let place = place.expect("there are two ways back");
        let code = core::mem::replace(place, self.contract.conts.plain(Kind::Unknown));
        (state, code)
    }

    pub(crate) fn jump_back(&mut self, register: usize) -> Exit {
        let state = self.state.hand_over();
        let (state, code) = self.back(state, register);
        Exit::Jump(self.target(state, code))
    }

    /// Makes the code return to a turn of a loop, if it has no other return.
    pub(crate) fn returns_to(&mut self, code: ContId, turn: ContId) {
        if !self.contract.conts.has_saved(code, C0) {
            let [c0, ..] = &mut self.state.registers.0;
            *c0 = turn;
        }
    }

    fn start_loop(
        &mut self,
        cycle: Cycle,
        body: Source,
        leaving: Leaving,
        command: &Command,
    ) -> Result<Exit, Halt> {
        let code = self.source(body, command)?;
        let condition = match cycle {
            Cycle::While => Some(self.pop_code()?),
            Cycle::Repeat | Cycle::Until | Cycle::Again => None,
        };
        let count = match cycle {
            Cycle::Repeat => Some(self.state.stack.pop()),
            Cycle::While | Cycle::Until | Cycle::Again => None,
        };
        self.check_depth()?;
        let count = count.map(|count| self.value(count)).transpose()?;
        let mut state = self.state.hand_over();
        self.begin_turn(&mut state);
        self.state = state;
        if let Cycle::Again = cycle {
            self.leave_again(body, leaving);
            let turn = self.contract.conts.plain(Kind::Again { body: code });
            self.returns_to(code, turn);
            return Ok(self.jump(code));
        }
        // A `repeat` that does not turn once changes no register.
        let skipped = count.map(|_| self.state.clone());
        let skipped = skipped.map(|state| match body {
            Source::Rest => self.back(state, C0),
            Source::Stack | Source::Operand(_) => (state, self.next()),
        });
        let after = self.after_loop(body, leaving);
        match (condition, count.zip(skipped)) {
            (Some(condition), _) => Ok(self.start_while(condition, code, after)),
            (None, Some((count, (state, next)))) => {
                let left = self.target(state, next);
                let counter = self.state.kept.len();
                self.repeat(code, after, counter, count, left)
            }
            (None, None) => {
                let turn = Kind::Until { body: code, after };
                let turn = self.contract.conts.plain(turn);
                self.returns_to(code, turn);
                Ok(self.jump(code))
            }
        }
    }

    /// The code after a loop: the next command, or the return if the loop has
    /// taken all the commands that were left.
    fn after_loop(&mut self, body: Source, leaving: Leaving) -> ContId {
        let next = self.next();
        let conts = &mut self.contract.conts;
        let [c0, c1, ..] = &mut self.state.registers.0;
        let mut after = if body == Source::Rest {
            *c0
        } else {
            let after = conts.save(next, C0, *c0);
            *c0 = conts.plain(Kind::Unknown);
            after
        };
        if let Leaving::ByAlt = leaving {
            after = conts.save(after, C1, *c1);
            after = conts.save(after, C0, *c0);
            *c1 = after;
        }
        after
    }

    /// An endless loop is only left by the return to `c1`.
    fn leave_again(&mut self, body: Source, leaving: Leaving) {
        let next = self.next();
        let conts = &mut self.contract.conts;
        let [c0, c1, ..] = &mut self.state.registers.0;
        match (leaving, body) {
            (Leaving::Plain, _) => {}
            (Leaving::ByAlt, Source::Rest) => {
                *c0 = conts.save(*c0, C1, *c1);
                *c1 = *c0;
            }
            (Leaving::ByAlt, Source::Stack | Source::Operand(_)) => {
                let after = conts.save(next, C0, *c0);
                *c1 = conts.save(after, C1, *c1);
                *c0 = conts.plain(Kind::Unknown);
            }
        }
    }

    pub(crate) fn start_while(&mut self, condition: ContId, body: ContId, after: ContId) -> Exit {
        let turn = self.contract.conts.plain(Kind::While {
            condition,
            body,
            after,
            turn: Turn::Condition,
        });
        self.returns_to(condition, turn);
        self.jump(condition)
    }

    /// The next turn of a `repeat`. Its count lies in the machine inside the
    /// code of the turn, and here among what the state keeps. So if another register or
    /// the stack still holds that code, its count would change under it.
    pub(crate) fn turn_repeat(
        &mut self,
        body: ContId,
        after: ContId,
        counter: usize,
    ) -> Result<Exit, Halt> {
        let count = match self.state.kept.get(counter) {
            Some(Slot::Value(count)) => *count,
            Some(_) | None => unreachable!("the code of a turn keeps its counter"),
        };
        let conts = &self.contract.conts;
        let held = self.state.code().any(|code| conts.needs(code) > counter);
        if held {
            return Err(UNKNOWN_JUMP);
        }
        let mut state = self.state.clone();
        state.kept.truncate(counter);
        let left = self.target(state, after);
        self.repeat(body, after, counter, count, left)
    }

    /// One turn of a `repeat`, or the way out of it to `left`.
    pub(crate) fn repeat(
        &mut self,
        body: ContId,
        after: ContId,
        counter: usize,
        count: Value,
        left: Target,
    ) -> Result<Exit, Halt> {
        // Without this return the count is lost, and the loop turns once.
        if self.contract.conts.has_saved(body, C0) {
            return Err(UNKNOWN_JUMP);
        }
        self.state.kept.truncate(counter);
        let turn = self.contract.conts.plain(Kind::Repeat {
            body,
            after,
            counter,
        });
        // The count that is left is the first parameter of the next turn.
        self.state.kept.push(Slot::Value(count));
        self.returns_to(body, turn);
        let state = self.state.hand_over();
        let mut again = self.target(state, body);
        again.args.remove(0);
        Ok(Exit::Repeat {
            count,
            again,
            after: left,
        })
    }

    fn throw(&mut self, takes: u8, code: Source, command: &Command) -> Result<Exit, Halt> {
        let (code, below) = match code {
            Source::Operand(index) => {
                let code = Amount::Operand(index).in_command(&command.operands);
                let code = u16::try_from(code).expect("the table keeps error codes short");
                (ErrorCode::Known(ExitCode(code)), takes)
            }
            Source::Stack | Source::Rest => {
                let code = self.state.stack.pop();
                self.check_depth()?;
                (ErrorCode::Value(self.value(code)?), takes - 1)
            }
        };
        let arg = if below > 0 {
            let arg = self.state.stack.pop();
            self.check_depth()?;
            Some(self.value(arg)?)
        } else {
            None
        };
        Ok(Exit::Throw { code, arg })
    }

    /// The code and its handler both come back to the next command, with the
    /// registers as they are now.
    fn start_try(&mut self) -> Result<Exit, Halt> {
        let handler = self.pop_code()?;
        let code = self.pop_code()?;
        let mut rest = self.next();
        let conts = &mut self.contract.conts;
        let [c0, c1, c2, _] = &mut self.state.registers.0;
        for (register, value) in [(C0, *c0), (C1, *c1), (C2, *c2)] {
            rest = conts.save(rest, register, value);
        }
        let handler = conts.save(handler, C2, *c2);
        *c0 = rest;
        *c1 = conts.plain(Kind::Unknown);
        *c2 = conts.save(handler, C0, rest);
        Ok(self.jump(code))
    }

    fn call_method(&mut self, command: &Command) -> Result<Option<Exit>, Halt> {
        let [.., c3] = self.state.registers.0;
        let number = Amount::Operand(0).in_command(&command.operands);
        match self.contract.find_method(c3, number) {
            Some(id) => self.call_by_number(id, command.op),
            None => self.run_by_number(number, command.op).map(Some),
        }
    }

    /// Runs a method and takes what it gives. It must be known how many values
    /// that is.
    pub(crate) fn run_method(&mut self, id: FunctionId, op: Op) -> Result<Option<Exit>, Halt> {
        let signature = self.contract.signature(id)?.ok_or(UNKNOWN_JUMP)?;
        // The method may take less on some way, so this is no sure error.
        let is_short = self.state.stack.slots().len() < signature.takes;
        if is_short && self.state.below == Below::Nothing {
            return Err(UNKNOWN_JUMP);
        }
        let changed = self.contract.changed_by(id);
        self.lost.extend(&changed);
        self.sketch.changed.extend(changed);
        let inst = Inst {
            op,
            args: self.args(signature.takes)?,
            results: vec![],
            immediates: vec![Immediate::Function(id)],
        };
        self.give(inst, signature.gives.unwrap_or(0));
        Ok(signature.gives.is_none().then_some(Exit::Unreachable))
    }

    fn push_dictionary(&mut self, command: &Command) -> Result<(), Halt> {
        match command.operands.as_slice() {
            [Operand::Methods, Operand::Number(key_bits)] => {
                let key_bits = key_bits.to_i64().expect("10 bits are few");
                self.state.stack.push(Slot::Methods);
                self.state.stack.push(Slot::Number(key_bits));
                Ok(())
            }
            _ => self.inst(command, 0, 2),
        }
    }

    /// The jump by the method table. The method is a function of its own, so
    /// it must be able to return where any function does.
    fn find_method(&mut self, saving: Saving, undescribed: Halt) -> Result<Exit, Halt> {
        let key_bits = self.state.stack.pop();
        let table = self.state.stack.pop();
        if table != Slot::Methods || !self.contract.is_key_length(key_bits) {
            return Err(undescribed);
        }
        let number = self.state.stack.pop();
        self.check_depth()?;
        let [ways @ .., c3] = self.state.registers.0;
        let kinds = [Kind::Return, Kind::ReturnAlt, Kind::Fail];
        let is_plain = ways == kinds.map(|kind| self.contract.conts.plain(kind));
        if !is_plain || self.state.below == Below::Nothing {
            return Err(UNKNOWN_JUMP);
        }
        let values = self.all_values()?;
        let number = self.value(number)?;
        self.contract.enters_methods(c3);
        if saving == Saving::Kept {
            self.state.stack.push(Slot::Value(number));
        }
        let next = self.next();
        let state = self.state.hand_over();
        let missing = self.target(state, next);
        Ok(Exit::Method {
            number,
            values,
            missing,
        })
    }

    fn set_registers(&mut self, control: Control, command: &Command) -> Result<(), Halt> {
        let [c0, c1, ..] = self.state.registers.0;
        match control {
            Control::PushRegister => return self.push_register(command),
            Control::PopRegister => return self.pop_register(command),
            Control::SaveRegister { ret, alt } => return self.save_register(ret, alt, command),
            Control::SameAlt(saving) => {
                let same = match saving {
                    Saving::Kept => self.contract.conts.save(c0, C1, c1),
                    Saving::Lost => c0,
                };
                self.set_ways(same, same);
            }
            Control::ExchangeReturns => self.set_ways(c1, c0),
            Control::AtExit | Control::AtExitAlt | Control::SetExitAlt => {
                return self.set_exit(control);
            }
            Control::Go(..)
            | Control::Choose { .. }
            | Control::ReturnEither
            | Control::Loop(..)
            | Control::Throw { .. }
            | Control::Try
            | Control::CallMethod
            | Control::JumpMethod
            | Control::PushDictionary
            | Control::FindMethod(_)
            | Control::PushCode(_)
            | Control::CallWith(_)
            | Control::PushMethod
            | Control::Change(_) => unreachable!("these do more than set registers"),
        }
        Ok(())
    }

    /// Puts code from the stack in place of a return, and that return into it.
    fn set_exit(&mut self, control: Control) -> Result<(), Halt> {
        let [c0, c1, ..] = self.state.registers.0;
        let mut code = self.pop_code()?;
        let conts = &mut self.contract.conts;
        if control != Control::AtExitAlt {
            code = conts.save(code, C0, c0);
        }
        if control != Control::AtExit {
            code = conts.save(code, C1, c1);
        }
        if control == Control::AtExit {
            self.set_ways(code, c1);
        } else {
            self.set_ways(c0, code);
        }
        Ok(())
    }

    fn set_ways(&mut self, c0: ContId, c1: ContId) {
        let [old_c0, old_c1, ..] = &mut self.state.registers.0;
        *old_c0 = c0;
        *old_c1 = c1;
    }

    /// Code in a register is known, data is not. What was put into `c3` from the
    /// stack is a value again.
    fn push_register(&mut self, command: &Command) -> Result<(), Halt> {
        let register = register_of(command);
        let code = self.state.registers.0.get(register).copied();
        let is_lost = |code| self.contract.conts.cont(code).kind == Kind::Unknown;
        match code {
            Some(code) if register == C3 && is_lost(code) && self.contract.has_dispatcher() => {
                self.inst(command, 0, 1)?;
            }
            Some(code) => self.state.stack.push(Slot::Code(code)),
            None => self.inst(command, 0, 1)?,
        }
        Ok(())
    }

    fn pop_register(&mut self, command: &Command) -> Result<(), Halt> {
        let register = register_of(command);
        if self.state.registers.0.get(register).is_none() {
            return self.inst(command, 1, 0);
        }
        if register == C3
            && let Some(Slot::Value(_)) = self.state.stack.slots().last()
        {
            return self.lose_methods(command);
        }
        let code = self.pop_code()?;
        if let Some(place) = self.state.registers.0.get_mut(register) {
            *place = code;
        }
        Ok(())
    }

    fn save_register(&mut self, ret: Saving, alt: Saving, command: &Command) -> Result<(), Halt> {
        let register = register_of(command);
        let value = self.state.registers.0.get(register).copied();
        let undescribed = || Halt::Stop(Reason::UndescribedInstruction(command.op));
        let value = value.ok_or_else(undescribed)?;
        let conts = &mut self.contract.conts;
        for (way, saving) in self.state.registers.0.iter_mut().zip([ret, alt]) {
            if saving == Saving::Lost {
                continue;
            }
            // Versions of the machine differ in whether this fails.
            if conts.has_saved(*way, register) {
                return Err(undescribed());
            }
            *way = conts.save(*way, register, value);
        }
        Ok(())
    }
}

pub(crate) fn register_of(command: &Command) -> usize {
    match command.operands.first() {
        Some(Operand::Register(Register(number))) => usize::from(*number),
        Some(_) | None => unreachable!("the table names operands that are registers"),
    }
}

//! Code that keeps something for itself.
//!
//! An error empties the whole stack, even what the caller had there. So a
//! compiler puts all that a handler reads into its code beforehand, and calls
//! a function with a `try` in such a way that the rest of the stack is out of
//! its reach:
//!
//! ```text
//! a b c x y f      callxargs_1 2, 1
//!     x y          what f sees
//! a b c            kept in c0 until f is over
//! a b c r          after it
//! ```
//!
//! What is kept has a name like any other value, and lies in
//! [`State::kept`](crate::draft::State::kept). The code only knows its place
//! there.
//!
//! The machine does this in [`contops.cpp`] and in [`vm.cpp`].
//!
//! [`contops.cpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/contops.cpp#L637-L690
//! [`vm.cpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/vm.cpp#L156-L346

use alloc::{collections::BTreeMap, vec, vec::Vec};

use ltvm::{Exit, FunctionId, Immediate, Inst, Reason};
use ltvm_asm::{Amount, Change, Command, Counts, Joint, Move, Op, Operand, Register, control};

use crate::{
    contract::Halt,
    conts::{C0, C1, Cont, ContId, Kind},
    draft::Below,
    path::Path,
    stack::{Slot, Stack},
    steer::{UNKNOWN_JUMP, register_of},
};

/// The registers with code are the first four, and those with data are these.
/// There is no `c6`.
const DATA: [u8; 3] = [4, 5, 7];

#[expect(
    clippy::multiple_inherent_impl,
    reason = "a path does three kinds of work, and each has its file"
)]
impl Path<'_, '_> {
    /// The method that lies on top as its number and the code in `c3`. The
    /// assembler [writes] a call this way when the number is too great for
    /// `calldict`, as those of all get methods are.
    ///
    /// [writes]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/fift/lib/Asm.fif#L1117-L1127
    pub(crate) fn method_on_stack(&self) -> Option<FunctionId> {
        let [.., c3] = self.state.registers.0;
        let [.., number, Slot::Code(code)] = self.state.stack.slots() else {
            return None;
        };
        let (number, _) = self.constant(*number).filter(|_| *code == c3)?;
        self.contract.find_method(c3, number)
    }

    /// Removes such a method from the stack.
    pub(crate) fn take_method(&mut self) {
        self.state.stack.pop();
        self.pop_constant();
    }

    /// Calls a method that sees the whole stack. If an error may empty it on the
    /// way, what the caller has there would be lost.
    pub(crate) fn call_by_number(&mut self, id: FunctionId, op: Op) -> Result<Option<Exit>, Halt> {
        match self.contract.signature(id)? {
            Some(signature) if signature.leaves == Below::Caller => self.run_method(id, op),
            Some(_) | None => {
                let number = self.contract.source(id).method;
                let number = number.expect("only a method is found by a number").0;
                self.run_by_number(number.into(), op).map(Some)
            }
        }
    }

    pub(crate) fn call_with(
        &mut self,
        counts: Counts,
        command: &Command,
    ) -> Result<Option<Exit>, Halt> {
        let (takes, gives) = self.counts(counts, command)?;
        if let Some(id) = self.method_on_stack()
            && let Some(takes) = takes.checked_sub(1)
        {
            self.take_method();
            return self.call_method_with(id, takes, gives);
        }
        let code = self.pop_code()?;
        // Such code does not come back to what is kept here.
        if self.contract.conts.has_saved(code, C0) {
            return Err(UNKNOWN_JUMP);
        }
        let seen = self.state.stack.take(takes);
        self.check_depth()?;
        let rest = self.state.stack.slots().to_vec();
        let kind = Kind::Rest {
            code: self.next,
            start: self.state.kept.len(),
            slots: rest.len(),
            below: self.state.below,
            gives,
        };
        let after = self.contract.conts.plain(kind);
        let [c0, ..] = &mut self.state.registers.0;
        *c0 = self.contract.conts.save(after, C0, *c0);
        self.state.kept.extend(rest);
        self.state.stack = Stack::new(seen);
        self.state.below = Below::Nothing;
        Ok(Some(self.jump(code)))
    }

    /// Calls a method that sees only so many values. Those that it does not take
    /// are under its results, and must not come back with them.
    fn call_method_with(
        &mut self,
        id: FunctionId,
        takes: usize,
        gives: Option<usize>,
    ) -> Result<Option<Exit>, Halt> {
        let signature = self.contract.signature(id)?.ok_or(UNKNOWN_JUMP)?;
        let needless = takes.checked_sub(signature.takes).ok_or(UNKNOWN_JUMP)?;
        let is_as_known = match (signature.gives, gives) {
            (None, _) => true,
            (Some(own), Some(asked)) => own == asked,
            (Some(_), None) => needless == 0,
        };
        if !is_as_known {
            return Err(UNKNOWN_JUMP);
        }
        self.state.stack.top(takes);
        self.check_depth()?;
        let exit = self.run_method(id, control::CALLDICT)?;
        let [count, under] = [needless, signature.gives.unwrap_or(0)].map(amount);
        self.state
            .stack
            .shuffle(&[Move::Drop { count, under }], &[]);
        Ok(exit)
    }

    /// How many values code gets, and how many it gives back or still takes.
    fn counts(
        &mut self,
        counts: Counts,
        command: &Command,
    ) -> Result<(usize, Option<usize>), Halt> {
        let undescribed = Halt::Stop(Reason::UndescribedInstruction(command.op));
        let numbers = match counts {
            Counts::Known(first, second) => {
                let numbers = [first, second].map(|part| part.in_command(&command.operands));
                Some(numbers)
            }
            Counts::Stack => {
                let second = self.pop_constant();
                second.and_then(|second| Some([self.pop_constant()?, second]))
            }
        };
        let Some([first, second]) = numbers else {
            return Err(undescribed);
        };
        match (usize::try_from(first), usize::try_from(second)) {
            (Ok(first), Ok(second)) => Ok((first, Some(second))),
            (Ok(first), Err(_)) if second == -1 => Ok((first, None)),
            (Ok(_) | Err(_), _) => Err(undescribed),
        }
    }

    pub(crate) fn push_method(&mut self, command: &Command) {
        let [.., c3] = self.state.registers.0;
        self.state.stack.push(Slot::Number(number_in(command)));
        self.state.stack.push(Slot::Code(c3));
    }

    /// Writes something into code on the stack. Code that is only a value is
    /// changed by the instruction itself.
    pub(crate) fn change_code(&mut self, change: Change, command: &Command) -> Result<(), Halt> {
        let changed = match change {
            Change::Give(counts) => self.give_values(counts, command)?,
            Change::WriteRegisters => {
                let code = self.pop_code()?;
                self.write_registers(code, number_in(command))
            }
            Change::WriteRegister | Change::Join(_) => {
                let [.., under, Slot::Code(top)] = *self.state.stack.slots() else {
                    return self.inst(command, 2, 1);
                };
                let Slot::Code(under) = under else {
                    return self.write_data(change, command, top, under);
                };
                self.state.stack.take(2);
                if let Change::Join(joint) = change {
                    Some(self.join(under, top, joint))
                } else {
                    self.write_register(top, register_of(command), under)
                }
            }
        };
        let undescribed = Halt::Stop(Reason::UndescribedInstruction(command.op));
        let changed = changed.ok_or(undescribed)?;
        self.state.stack.push(Slot::Code(changed));
        Ok(())
    }

    /// Writes data into code. The machine fails here if a register cannot hold
    /// it, so it must be known where it comes from: the register itself.
    fn write_data(
        &mut self,
        change: Change,
        command: &Command,
        code: ContId,
        data: Slot,
    ) -> Result<(), Halt> {
        let undescribed = Halt::Stop(Reason::UndescribedInstruction(command.op));
        let register = match command.operands.first() {
            Some(Operand::Register(register)) if change == Change::WriteRegister => *register,
            Some(_) | None => return self.inst(command, 2, 1),
        };
        let is_from_there = self.register_of_value(data) == Some(register);
        if !is_from_there || !DATA.contains(&register.0) {
            return Err(undescribed);
        }
        let code = self.keep_in(code, vec![], BTreeMap::from([(register.0, data)]));
        self.state.stack.take(2);
        self.state.stack.push(Slot::Code(code.ok_or(undescribed)?));
        Ok(())
    }

    /// A return that is written into the code already stays.
    fn join(&mut self, code: ContId, next: ContId, joint: Joint) -> ContId {
        let returns: &[usize] = match joint {
            Joint::Return => &[C0],
            Joint::ReturnAlt => &[C1],
            Joint::Both => &[C0, C1],
        };
        let conts = &mut self.contract.conts;
        let save = |code, register: &usize| conts.save(code, *register, next);
        returns.iter().fold(code, save)
    }

    /// None if the register holds data or is written into the code already:
    /// versions of the machine differ in whether the second one fails.
    fn write_register(&mut self, code: ContId, register: usize, value: ContId) -> Option<ContId> {
        let conts = &mut self.contract.conts;
        let is_code = register < self.state.registers.0.len();
        (is_code && !conts.has_saved(code, register)).then(|| conts.save(code, register, value))
    }

    fn give_values(&mut self, counts: Counts, command: &Command) -> Result<Option<ContId>, Halt> {
        // Code that takes no more than so many is not described.
        let (count, None) = self.counts(counts, command)? else {
            return Ok(None);
        };
        let code = self.pop_code()?;
        let values = self.state.stack.take(count);
        self.check_depth()?;
        Ok(self.keep_in(code, values, BTreeMap::new()))
    }

    /// Writes what the registers hold now into the code. Those with data get
    /// names, for they may change before the code runs. None if one of them is
    /// there already.
    fn write_registers(&mut self, mut code: ContId, bits: i64) -> Option<ContId> {
        let is_named = |register: u8| bits & (1 << register) != 0;
        for (register, value) in (0..).zip(self.state.registers.0) {
            if !is_named(register) {
                continue;
            }
            code = self.write_register(code, usize::from(register), value)?;
        }
        if is_named(6) {
            return None;
        }
        let mut data = BTreeMap::new();
        for register in DATA.into_iter().filter(|register| is_named(*register)) {
            let read = vec![Immediate::Register(Register(register))];
            let value = self.push(control::PUSHCTR, read);
            data.insert(register, Slot::Value(value));
        }
        self.keep_in(code, vec![], data)
    }

    /// Gives code values of its own, above those that it has already.
    fn keep_in(
        &mut self,
        id: ContId,
        values: Vec<Slot>,
        registers: BTreeMap<u8, Slot>,
    ) -> Option<ContId> {
        if values.is_empty() && registers.is_empty() {
            return Some(id);
        }
        let Cont { kind, saved } = self.contract.conts.cont(id);
        let (code, mut slots, mut data) = if let Kind::Given {
            code,
            start,
            slots,
            registers,
        } = kind
        {
            let (slots, data) = self.kept_by(start, slots, registers);
            (code, slots, data)
        } else {
            let code = self.contract.conts.plain(kind);
            (code, vec![], BTreeMap::new())
        };
        slots.extend(values);
        for (register, value) in registers {
            if data.insert(register, value).is_some() {
                return None;
            }
        }
        let kind = Kind::Given {
            code,
            start: self.state.kept.len(),
            slots: slots.len(),
            registers: data.keys().fold(0, |bits, register| bits | 1 << register),
        };
        self.state.kept.extend(slots);
        self.state.kept.extend(data.into_values());
        Some(self.contract.conts.add(Cont { kind, saved }))
    }

    fn kept_by(&self, start: usize, slots: usize, bits: u8) -> (Vec<Slot>, BTreeMap<u8, Slot>) {
        let mut kept = self.state.kept.iter().skip(start).copied();
        let slots = kept.by_ref().take(slots).collect();
        let registers = DATA
            .into_iter()
            .filter(|register| bits & (1 << register) != 0);
        (slots, registers.zip(kept).collect())
    }

    /// Puts in place what was given to the code before it runs.
    pub(crate) fn begin_given(
        &mut self,
        code: ContId,
        start: usize,
        slots: usize,
        registers: u8,
    ) -> Result<Exit, Halt> {
        let (mut slots, registers) = self.kept_by(start, slots, registers);
        // They go under the whole stack, and not all of it is known.
        if !slots.is_empty() && self.state.below == Below::Caller {
            return Err(UNKNOWN_JUMP);
        }
        slots.extend(self.state.stack.slots());
        self.state.stack = Stack::new(slots);
        for (register, value) in registers {
            let inst = Inst {
                op: control::POPCTR,
                args: vec![self.value(value)?],
                results: vec![],
                immediates: vec![Immediate::Register(Register(register))],
            };
            self.give(inst, 0);
        }
        Ok(self.jump(code))
    }

    /// Puts the results above what the code that is over could not see.
    pub(crate) fn return_to_rest(&mut self) -> Result<Exit, Halt> {
        let Kind::Rest {
            code,
            start,
            slots,
            below,
            gives,
        } = self.contract.conts.cont(self.state.at).kind
        else {
            unreachable!("only such code returns here");
        };
        let results = match gives {
            Some(gives) => self.state.stack.take(gives),
            None => self.state.stack.slots().to_vec(),
        };
        self.check_depth()?;
        let (mut slots, _) = self.kept_by(start, slots, 0);
        slots.extend(results);
        self.state.stack = Stack::new(slots);
        self.state.below = below;
        Ok(self.jump(code))
    }
}

fn amount(count: usize) -> Amount {
    Amount::Known(i16::try_from(count).expect("no command takes so many values"))
}

/// The number that is the operand of the command.
fn number_in(command: &Command) -> i64 {
    Amount::Operand(0).in_command(&command.operands)
}

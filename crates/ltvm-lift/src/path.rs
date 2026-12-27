//! The way through one block: from its first command to where the code forks,
//! jumps or is not understood.

use alloc::{collections::BTreeSet, vec, vec::Vec};

use ltvm::{Below, Block, ErrorCode, Exit, ExitCode, Immediate, Inst, Reason, Target, Value};
use ltvm_asm::{
    BodyId, Command, Effect, End, Int, Op, Operand, Register, When, arithmetic, cell, control,
    tuple,
};

use crate::{
    contract::{Contract, Halt},
    conts::{C0, ContId, Kind, Turn},
    leg::Passed,
    sketch::{Reach, Sketch, State},
    stack::{Slot, Stack},
};

/// How far from the command the numbers for it are looked for. It needs three
/// at most.
const CONSTANTS_NEAR: usize = 4;

/// What the machine throws if a command wants more than there is: `stk_und` in
/// [`stack.hpp`].
///
/// [`stack.hpp`]: https://github.com/ton-blockchain/ton/blob/0488cdb7cd63d23a7b06df1d0ff009195c5f335d/crypto/vm/stack.hpp#L462-L488
const STACK_UNDERFLOW: ExitCode = ExitCode(2);

pub(crate) struct Path<'p, 'a> {
    pub(crate) contract: &'p mut Contract<'a>,
    pub(crate) sketch: &'p mut Sketch,
    pub(crate) state: State,
    insts: Vec<Inst>,
    /// The commands that the block has gone past.
    commands: Vec<Passed>,
    /// The stack before what is being lifted now.
    before: Stack,
    /// How many instructions there were then.
    insts_before: usize,
    /// The registers with code that a function called here may change before it
    /// fails.
    pub(crate) lost: BTreeSet<usize>,
    /// The code after the command that is being lifted: see [`Path::next`].
    after: Kind,
    /// The instructions whose numbers have told the command what to do.
    constants: Vec<usize>,
}

impl<'p, 'a> Path<'p, 'a> {
    pub(crate) fn new(
        contract: &'p mut Contract<'a>,
        sketch: &'p mut Sketch,
        state: State,
    ) -> Self {
        Self {
            after: contract.conts.cont(state.at).kind,
            before: state.stack.clone(),
            insts_before: 0,
            lost: BTreeSet::new(),
            contract,
            sketch,
            state,
            insts: Vec::new(),
            commands: Vec::new(),
            constants: Vec::new(),
        }
    }

    pub(crate) fn block(mut self) -> Result<(Block, Vec<Passed>), Halt> {
        let params = self.state.listed();
        let start = self
            .has_handler(self.state.registers.0)
            .then(|| self.state.clone());
        self.note_changes();
        let exit = match self.follow() {
            Ok(exit) => exit,
            Err(Halt::Stop(reason)) => self.unknown(reason)?,
            Err(halt) => return Err(halt),
        };
        let handler = start.map(|start| self.handler(start));
        let block = Block {
            params,
            body: self.insts,
            exit,
            handler,
        };
        Ok((block, self.commands))
    }

    /// Where an error goes: to `c2`, with the stack emptied and the other
    /// registers as they were at the start of the block.
    fn handler(&mut self, mut state: State) -> Target {
        let [_, _, c2, _] = state.registers.0;
        for register in &self.lost {
            if let Some(code) = state.registers.0.get_mut(*register) {
                *code = self.contract.conts.plain(Kind::Unknown);
            }
        }
        let thrown = [self.sketch.new_value(), self.sketch.new_value()];
        state.below = Below::Nothing;
        state.stack = Stack::new(thrown.map(Slot::Value).to_vec());
        let mut target = self.target(state, c2);
        target.args.truncate(target.args.len() - thrown.len());
        target
    }

    /// The code after the command that is being lifted. Most commands go on there by
    /// themselves and never ask.
    pub(crate) fn next(&mut self) -> ContId {
        self.contract.conts.plain(self.after)
    }

    /// Notes which registers with code are not as the function found them.
    fn note_changes(&mut self) {
        let Some(start) = self.sketch.first_registers() else {
            return;
        };
        let pairs = start.0.into_iter().zip(self.state.registers.0);
        let changed = pairs
            .enumerate()
            .skip(1)
            .filter(|(_, (old, new))| old != new);
        let changed: Vec<usize> = changed.map(|(register, _)| register).collect();
        self.sketch.changed.extend(changed);
    }

    fn follow(&mut self) -> Result<Exit, Halt> {
        self.contract.spend(self.state.size())?;
        match self.contract.conts.cont(self.state.at).kind {
            Kind::Code { body, at } => self.commands(body, at),
            Kind::Return => self.leave(),
            Kind::ReturnAlt if self.state.below == Below::Caller => {
                Ok(Exit::ReturnAlt(self.all_values()?))
            }
            Kind::ReturnAlt | Kind::Fail | Kind::Unknown => Err(Halt::Stop(Reason::UnknownJump)),
            Kind::Given {
                code,
                start,
                slots,
                registers,
            } => self.begin_given(code, start, slots, registers),
            Kind::Rest { .. } => self.return_to_rest(),
            Kind::Repeat {
                body,
                after,
                counter,
            } => self.turn_repeat(body, after, counter),
            Kind::Until { body, after } => self.until(body, after),
            Kind::While {
                condition,
                body,
                after,
                turn,
            } => self.turn_while(condition, body, after, turn),
            Kind::Again { body } => {
                self.returns_to(body, self.state.at);
                Ok(self.jump(body))
            }
        }
    }

    fn leave(&mut self) -> Result<Exit, Halt> {
        let start = self.sketch.first_registers();
        self.sketch.leaks |= start.is_some_and(|start| {
            let [_, start @ ..] = start.0;
            let [_, now @ ..] = self.state.registers.0;
            start != now
        });
        let values = self.all_values()?;
        Ok(match self.state.below {
            Below::Caller => Exit::Return(values),
            Below::Nothing => Exit::ReturnOnly(values),
        })
    }

    fn until(&mut self, body: ContId, after: ContId) -> Result<Exit, Halt> {
        let is_over = self.state.stack.pop();
        self.check_depth()?;
        let left = self.state.clone();
        self.returns_to(body, self.state.at);
        let again = self.state.hand_over();
        self.fork(is_over, (left, after), (again, body))
    }

    fn turn_while(
        &mut self,
        condition: ContId,
        body: ContId,
        after: ContId,
        turn: Turn,
    ) -> Result<Exit, Halt> {
        if turn == Turn::Body {
            return Ok(self.start_while(condition, body, after));
        }
        let goes_on = self.state.stack.pop();
        self.check_depth()?;
        let left = self.state.clone();
        let turned = self.contract.conts.plain(Kind::While {
            condition,
            body,
            after,
            turn: Turn::Body,
        });
        self.returns_to(body, turned);
        let again = self.state.hand_over();
        self.fork(goes_on, (again, body), (left, after))
    }

    /// Follows a body and those that go on after it. That a body has ended is
    /// not seen in the block: the cell was full, and nothing else.
    fn commands(&mut self, first: BodyId, from: usize) -> Result<Exit, Halt> {
        let (mut id, mut from) = (first, from);
        loop {
            self.contract.spend(1)?;
            if from == 0
                && let Some(exit) = self.call_shared(id)?
            {
                return Ok(exit);
            }
            let body = self.contract.code.bodies.get(id.0);
            let body = body.expect("a body id is in its code");
            if let Some(exit) = self.body(id, &body.commands, from)? {
                return Ok(exit);
            }
            self.remember();
            match body.end {
                End::Finished => return Ok(self.jump_back(C0)),
                End::Next(next) => (id, from) = (next, 0),
                End::Unknown => return Err(Halt::Stop(Reason::UnknownInstruction)),
            }
        }
    }

    /// Calls code that is reached from several places, if it can be a function: it goes
    /// on where `c0` leads, and so does a call. It must always do the same to the stack
    /// and leave the registers as they were.
    fn call_shared(&mut self, body: BodyId) -> Result<Option<Exit>, Halt> {
        let [.., c3] = self.state.registers.0;
        if c3 != self.contract.assume_dispatcher() {
            return Ok(None);
        }
        let Some(id) = self.contract.called_code(body) else {
            return Ok(None);
        };
        let Some(signature) = self.contract.signature(id)? else {
            return Ok(None);
        };
        // A handler could not tell what an error in there leaves in the registers.
        let [_, _, c2, _] = self.state.registers.0;
        let is_handled = self.contract.conts.cont(c2).kind != Kind::Fail;
        if is_handled && !self.contract.changed_by(id).is_empty() {
            return Ok(None);
        }
        let count = self.state.stack.slots().len();
        let is_kept = match (signature.leaves, self.state.below) {
            (Below::Caller, Below::Caller) => true,
            (Below::Caller, Below::Nothing) => count >= signature.takes,
            // Of what lies under the values nothing may be left, so there must be none.
            (Below::Nothing, Below::Nothing) => count == signature.takes,
            (Below::Nothing, Below::Caller) => false,
        };
        if !is_kept {
            return Ok(None);
        }
        self.remember();
        self.commands.push(Passed {
            body,
            command: None,
            insts: self.insts.len(),
        });
        let exit = self.run_method(id, control::CALLREF);
        self.check_depth()?;
        let exit = exit?;
        self.note_changes();
        Ok(Some(exit.unwrap_or_else(|| self.jump_back(C0))))
    }

    /// Gives an exit if the block ends inside the body.
    fn body(
        &mut self,
        id: BodyId,
        commands: &[Command],
        from: usize,
    ) -> Result<Option<Exit>, Halt> {
        for (place, command) in commands.iter().enumerate().skip(from) {
            let at = place + 1;
            self.after = Kind::Code { body: id, at };
            self.remember();
            self.commands.push(Passed {
                body: id,
                command: Some(place),
                insts: self.insts.len(),
            });
            let registers = self.state.registers;
            self.contract.spend(self.state.size())?;
            let done = self.command(command);
            if self.is_underflow(command) {
                self.insts.truncate(self.insts_before);
                let (code, arg) = (ErrorCode::Known(STACK_UNDERFLOW), None);
                return Ok(Some(Exit::Throw { code, arg }));
            }
            self.check_depth()?;
            let exit = done?;
            self.forget_constants();
            if exit.is_some() {
                return Ok(exit);
            }
            if self.state.registers == registers {
                continue;
            }
            self.note_changes();
            // The handler of a block does not change on the way through it.
            if self.has_handler(registers.0) {
                let next = self.next();
                return Ok(Some(self.jump(next)));
            }
        }
        Ok(None)
    }

    /// Whether the command that was just lifted is sure to fail because the stack is
    /// too short, and with which code. One that moves values looks at the depth first,
    /// and any other finds nothing at all on an empty stack.
    fn is_underflow(&self, command: &Command) -> bool {
        let is_short = self.state.stack.lacked() > 0 && self.state.below == Below::Nothing;
        let moves = matches!(command.op.effect(), Effect::Moves(_));
        is_short && (moves || self.before.slots().is_empty())
    }

    /// If what comes next is not understood, the block ends as it is now.
    fn remember(&mut self) {
        self.before.copy(&self.state.stack);
        self.insts_before = self.insts.len();
        self.constants.clear();
    }

    fn has_handler(&self, before: [ContId; 4]) -> bool {
        let [_, _, c2, _] = self.state.registers.0;
        let [_, _, old, _] = before;
        [c2, old]
            .iter()
            .any(|id| self.contract.conts.cont(*id).kind != Kind::Fail)
    }

    /// Gives an exit if the block ends here.
    fn command(&mut self, command: &Command) -> Result<Option<Exit>, Halt> {
        let operands = &command.operands;
        match command.op.effect() {
            Effect::Moves(moves) => self.state.stack.shuffle(moves, operands),
            Effect::Fixed { takes, gives } => {
                self.inst(command, takes.len(), gives.len())?;
            }
            Effect::Counted { takes, gives } => {
                let takes = takes.count.count_in(operands);
                let gives = gives.count.count_in(operands);
                self.inst(command, takes, gives)?;
            }
            Effect::Gathered { under, gives, .. } => {
                let undescribed = Halt::Stop(Reason::UndescribedInstruction(command.op));
                let count = self.state.stack.slots().last().copied();
                let count = count.and_then(|count| self.constant(count));
                let count = count.and_then(|(count, _)| usize::try_from(count).ok());
                let is_second = operands.first() == Some(&Operand::Number(Int::from(255)));
                let count = count.filter(|_| !is_second).ok_or(undescribed)?;
                self.inst(command, 1 + count + under.len(), gives.len())?;
            }
            Effect::Either { takes, yes, no } => {
                let inst = self.take(command, takes.len())?;
                let (well, badly) = (self.state.clone(), self.state.hand_over());
                return Ok(Some(Exit::Either {
                    inst,
                    yes: self.outcome(well, yes.len(), -1),
                    no: self.outcome(badly, no.len(), 0),
                }));
            }
            Effect::Nulls { count, when, under } => return self.nulls(count, when, under),
            Effect::Control(control) => return self.steer(control, command),
            Effect::Undescribed => {
                return Err(Halt::Stop(Reason::UndescribedInstruction(command.op)));
            }
        }
        Ok(None)
    }

    /// Writes an instruction down.
    pub(crate) fn inst(
        &mut self,
        command: &Command,
        takes: usize,
        gives: usize,
    ) -> Result<(), Halt> {
        let inst = self.take(command, takes)?;
        self.give(inst, gives);
        Ok(())
    }

    pub(crate) fn give(&mut self, mut inst: Inst, gives: usize) {
        inst.results = (0..gives).map(|_| self.sketch.new_value()).collect();
        for value in &inst.results {
            self.state.stack.push(Slot::Value(*value));
        }
        self.insts.push(inst);
    }

    /// An instruction that has its arguments but gives nothing yet.
    pub(crate) fn take(&mut self, command: &Command, takes: usize) -> Result<Inst, Halt> {
        let Command { op, operands } = command;
        let immediates = operands
            .iter()
            .map(|operand| self.immediate(operand))
            .collect::<Option<_>>()
            .ok_or(Halt::Stop(Reason::UndescribedInstruction(*op)))?;
        Ok(Inst {
            op: *op,
            args: self.args(takes)?,
            results: vec![],
            immediates,
        })
    }

    /// Takes so many values from the stack.
    pub(crate) fn args(&mut self, takes: usize) -> Result<Vec<Value>, Halt> {
        self.state.stack.top(takes);
        self.check_depth()?;
        let mut args = Vec::with_capacity(takes);
        for place in (0..takes).rev() {
            let slot = self.state.stack.slots().iter().rev().nth(place).copied();
            args.push(self.value(slot.expect("so many are there now"))?);
        }
        self.state.stack.drop(takes);
        Ok(args)
    }

    /// The number on the stack, if it is known here, and the instruction that
    /// has pushed it. A compiler pushes it right before the command that needs
    /// it.
    pub(crate) fn constant(&self, slot: Slot) -> Option<(i64, Option<usize>)> {
        let value = match slot {
            Slot::Number(number) => return Some((number, None)),
            Slot::Value(value) => value,
            Slot::Null | Slot::Code(_) | Slot::Methods => return None,
        };
        let mut last = self.insts.iter().enumerate().rev().take(CONSTANTS_NEAR);
        let (place, inst) = last.find(|(_, inst)| inst.results == [value])?;
        Some((inst.pushed_number()?, Some(place)))
    }

    /// The register that the value was read from in this block.
    pub(crate) fn register_of_value(&self, slot: Slot) -> Option<Register> {
        let Slot::Value(value) = slot else {
            return None;
        };
        let inst = self
            .insts
            .iter()
            .rev()
            .find(|inst| inst.results == [value])?;
        match inst.immediates.as_slice() {
            [Immediate::Register(register)] if inst.op == control::PUSHCTR => Some(*register),
            _ => None,
        }
    }

    /// Takes such a number from the stack.
    pub(crate) fn pop_constant(&mut self) -> Option<i64> {
        let top = *self.state.stack.slots().last()?;
        let (number, place) = self.constant(top)?;
        self.state.stack.pop();
        self.constants.extend(place);
        Some(number)
    }

    /// Removes the numbers that the command has taken, if nothing else has read
    /// them.
    fn forget_constants(&mut self) {
        let mut places = core::mem::take(&mut self.constants);
        places.sort_unstable();
        for place in places.into_iter().rev() {
            let mut later = self.insts.iter().skip(place);
            let results = later.next().map_or(&[][..], |inst| &inst.results);
            let read = later.flat_map(|inst| &inst.args).copied();
            let mut held = self.state.values().chain(read);
            if !held.any(|value| results.contains(&value)) {
                self.insts.remove(place);
                let later = self
                    .commands
                    .iter_mut()
                    .filter(|passed| passed.insts > place);
                later.for_each(|passed| passed.insts -= 1);
            }
        }
    }

    fn immediate(&mut self, operand: &Operand) -> Option<Immediate> {
        match operand {
            Operand::Number(number) => Some(Immediate::Number(*number)),
            Operand::Register(register) => Some(Immediate::Register(*register)),
            Operand::Slice(data) => {
                let bits = data.bits.clone();
                let data = self.contract.cells.data(bits, &data.refs);
                Some(Immediate::Slice(data))
            }
            Operand::Cell(source) => Some(Immediate::Cell(self.contract.cells.add(*source))),
            Operand::Stack(_) | Operand::Methods | Operand::Code(_) => None,
        }
    }

    /// Gives a name to what lies on the stack. What is known without one is
    /// first pushed by an instruction.
    pub(crate) fn value(&mut self, slot: Slot) -> Result<Value, Halt> {
        let (op, immediates) = match slot {
            Slot::Value(value) => return Ok(value),
            Slot::Number(number) => {
                let is_short = (-5..=10).contains(&number);
                let op = if is_short {
                    arithmetic::PUSHINT_4
                } else {
                    arithmetic::PUSHINT_LONG
                };
                (op, vec![Immediate::Number(Int::from(number))])
            }
            Slot::Null => (tuple::PUSHNULL, vec![]),
            // What finds the methods is not code of the module: it is in `c3`, and
            // there it is read.
            Slot::Code(id) if self.finds_methods(id) => {
                let register = Immediate::Register(Register(3));
                (control::PUSHCTR, vec![register])
            }
            Slot::Code(id) => {
                let cont = self.contract.conts.cont(id);
                let Kind::Code { body, at: 0 } = cont.kind else {
                    return Err(Halt::Stop(Reason::UnknownJump));
                };
                if cont.saved != [None; 4] {
                    return Err(Halt::Stop(Reason::UnknownJump));
                }
                let function = self.contract.function_of(body);
                (cell::PUSHCONT, vec![Immediate::Function(function)])
            }
            Slot::Methods => return Err(Halt::Stop(Reason::UnknownJump)),
        };
        Ok(self.push(op, immediates))
    }

    /// Whether this is what `c3` holds now, and it does nothing but find a method.
    pub(crate) fn finds_methods(&self, id: ContId) -> bool {
        let [.., c3] = self.state.registers.0;
        id == c3 && self.contract.is_dispatcher(id)
    }

    pub(crate) fn push(&mut self, op: Op, immediates: Vec<Immediate>) -> Value {
        let value = self.sketch.new_value();
        self.insts.push(Inst {
            op,
            args: vec![],
            results: vec![value],
            immediates,
        });
        value
    }

    /// Everything on the stack, by name.
    pub(crate) fn all_values(&mut self) -> Result<Vec<Value>, Halt> {
        let slots = self.state.stack.hand_over();
        let values = slots.slots().iter().map(|slot| self.value(*slot));
        let values = values.collect();
        self.state.stack = slots;
        values
    }

    /// The end of a block that is not understood. Code whose way back is
    /// known only here has no name and is left out.
    fn unknown(&mut self, reason: Reason) -> Result<Exit, Halt> {
        // What the last command has pushed for itself is not needed.
        self.insts.truncate(self.insts_before);
        let mut values = Vec::new();
        for slot in self.before.hand_over().slots() {
            match self.value(*slot) {
                Ok(value) => values.push(value),
                Err(Halt::Stop(_)) => {}
                Err(halt) => return Err(halt),
            }
        }
        Ok(Exit::Unknown { reason, values })
    }

    pub(crate) fn check_depth(&self) -> Result<(), Halt> {
        match self.state.stack.lacked() {
            0 => Ok(()),
            _ if self.state.below == Below::Nothing => Err(Halt::Stop(Reason::EmptyStack)),
            _ if self.sketch.reach == Reach::Deepest => Err(Halt::Stop(Reason::TooLarge)),
            lacked => Err(Halt::Lack(lacked)),
        }
    }

    /// The block after an instruction that has left so many values and a flag.
    fn outcome(&mut self, mut state: State, gives: usize, flag: i64) -> Target {
        for _ in 0..gives {
            state.stack.push(Slot::Value(self.sketch.new_value()));
        }
        state.stack.push(Slot::Number(flag));
        let next = self.next();
        let mut target = self.target(state, next);
        target.args.truncate(target.args.len() - gives);
        target
    }

    fn nulls(&mut self, count: u8, when: When, under: u8) -> Result<Option<Exit>, Halt> {
        let number = self.state.stack.pop();
        self.state.stack.top(usize::from(under));
        self.check_depth()?;
        self.state.stack.push(number);
        let mut filled = self.state.clone();
        let under = usize::from(under) + 1;
        filled.stack.insert(Slot::Null, usize::from(count), under);
        let kept = self.state.hand_over();
        let (yes, no) = match when {
            When::Always | When::NotZero => (filled, kept),
            When::Zero => (kept, filled),
        };
        let next = self.next();
        self.fork(number, (yes, next), (no, next)).map(Some)
    }

    /// Goes one of two ways by a number.
    pub(crate) fn fork(
        &mut self,
        number: Slot,
        yes: (State, ContId),
        no: (State, ContId),
    ) -> Result<Exit, Halt> {
        match number {
            Slot::Number(number) => {
                let (state, code) = if number == 0 { no } else { yes };
                Ok(Exit::Jump(self.target(state, code)))
            }
            Slot::Value(condition) => Ok(Exit::Branch {
                condition,
                yes: self.target(yes.0, yes.1),
                no: self.target(no.0, no.1),
            }),
            Slot::Null | Slot::Code(_) | Slot::Methods => Err(Halt::Stop(Reason::UnknownJump)),
        }
    }

    pub(crate) fn target(&mut self, mut state: State, code: ContId) -> Target {
        state.enter(&mut self.contract.conts, code);
        if self.contract.conts.cont(state.at).kind.is_turn() {
            self.begin_turn(&mut state);
        }
        self.sketch.target(&state)
    }

    /// Makes values of the numbers and nulls that are known, for a turn of a loop
    /// begins with others than the one before.
    pub(crate) fn begin_turn(&mut self, state: &mut State) {
        for slot in state.constants() {
            // A number and a null can always be pushed.
            if let Ok(value) = self.value(*slot) {
                *slot = Slot::Value(value);
            }
        }
    }

    pub(crate) fn jump(&mut self, code: ContId) -> Exit {
        let state = self.state.hand_over();
        Exit::Jump(self.target(state, code))
    }
}

//! Looks for everything in a draft that means nothing.
//!
//! The draft is walked in the order of its text: the cells, then function by
//! function, block by block. Each rule is told in [`Rule`]. What an instruction
//! takes and gives is asked of its row in the table, never of its name.
//!
//! # Where a value may be read
//!
//! After the instruction that makes it, and in every block that no way leads to
//! around it. An error leaves a block in the middle, so what a block makes is
//! not there for its handler:
//!
//! ```text
//! b0(v0) catch b1(v0):     v0 is there from the start
//!     v1 = inc v0          b1 cannot read v1: `inc` may be what has failed
//! ```
//!
//! A block that nothing leads to is no fault. Nobody can tell what is known
//! there, so only values that no block makes are looked for in it.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use core::mem::take;

use ltvm_asm::{Amount, BodyId, Change, Control, Effect, MethodId, Operand, Register, control};
use ltvm_cell::Builder;

use crate::{
    block::{Block, BlockId, ErrorCode, Exit, ExitCode, Made, Target, Value, Way},
    data::{Cell, CellId, Data, bottom_up},
    fault::{Fault, InstId, Place, Rule, Spot},
    flow::Flow,
    inst::{Immediate, Inst},
    module::{Draft, Function, FunctionId},
    places::Places,
    signature::Signature,
};

/// Whoever writes the code gives new names after the greatest one.
const VALUE_MAX: u32 = u32::MAX / 2;

/// What an error leaves for its handler: the value thrown and the code.
const THROWN: usize = 2;

/// The two returns and the handler of errors.
const HIDDEN: [Register; 3] = [Register(0), Register(1), Register(2)];

struct Checker<'a> {
    draft: &'a Draft,
    /// What a call of each function can rely on.
    signatures: Vec<Option<Signature>>,
    /// Every cell as it would be written. None if it cannot be.
    cells: Vec<Option<ltvm_cell::CellId>>,
    faults: Vec<Fault>,
    /// The constants of one instruction while they are looked at.
    operands: Vec<Operand>,
}

/// One function while it is looked at.
struct Scope<'a> {
    id: FunctionId,
    blocks: &'a [Block],
    flow: Flow,
    places: Places,
    homes: Vec<Option<Home>>,
}

/// Where a value is made.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Home {
    block: BlockId,
    /// Zero for a parameter, and one more than its place for an instruction.
    step: usize,
    /// The place among the values made there.
    index: usize,
}

/// A place in a function, and how many instructions are over there.
#[derive(Clone, Copy)]
struct Spotted {
    function: FunctionId,
    block: BlockId,
    spot: Spot,
    step: usize,
}

/// How many values an instruction takes and gives.
struct Counts {
    takes: usize,
    gives: usize,
}

impl<'a> Checker<'a> {
    fn report(&mut self, place: Place, rule: Rule) {
        self.faults.push(Fault { place, rule });
    }

    fn report_at(&mut self, at: Spotted, rule: Rule) {
        self.report(Place::Block(at.function, at.block, at.spot), rule);
    }

    /// Makes every cell, as whoever writes the code will do.
    fn check_cells(&mut self) {
        let cells = &self.draft.cells;
        let mut builder = Builder::default();
        let mut wrong: BTreeMap<CellId, Rule> = BTreeMap::new();
        for id in bottom_up(cells) {
            let Some(cell) = cells.get(id.0) else {
                continue;
            };
            let refs = cell.data.refs.iter();
            let refs = refs.map(|below| self.cells.get(below.0).copied().flatten());
            // What lies on a wrong cell is not wrong itself.
            let Some(refs) = refs.collect::<Option<Vec<_>>>() else {
                continue;
            };
            match builder.add(cell.kind, &cell.data.bits, &refs) {
                Ok(new) => {
                    if let Some(own) = self.cells.get_mut(id.0) {
                        *own = Some(new);
                    }
                }
                Err(error) => {
                    wrong.insert(id, Rule::WrongCell(named(error, id)));
                }
            }
        }
        let endless = find_endless(cells);
        for (place, cell) in cells.iter().enumerate() {
            let id = CellId(place);
            let missing: Vec<CellId> = self.find_missing(&cell.data);
            for below in &missing {
                self.report(Place::Cell(id), Rule::NoSuchCell(*below));
            }
            if let Some(rule) = wrong.get(&id) {
                self.report(Place::Cell(id), *rule);
            } else if endless.contains(&id) {
                self.report(Place::Cell(id), Rule::EndlessCell);
            }
        }
    }

    fn find_missing(&self, data: &Data) -> Vec<CellId> {
        let refs = data.refs.iter().copied();
        refs.filter(|id| self.draft.cells.get(id.0).is_none())
            .collect()
    }

    fn check_function(
        &mut self,
        id: FunctionId,
        function: &'a Function,
        methods: &mut BTreeMap<MethodId, FunctionId>,
    ) {
        let Function { method, blocks } = function;
        if let Some(method) = method {
            if let Some(first) = methods.get(method) {
                self.report(Place::Function(id), Rule::SameMethod(*first));
            } else {
                methods.insert(*method, id);
            }
        }
        if blocks.is_empty() {
            self.report(Place::Function(id), Rule::NoBlocks);
            return;
        }
        let places = Places::new(blocks);
        let scope = Scope {
            id,
            blocks,
            flow: Flow::new(blocks),
            homes: find_homes(blocks, &places),
            places,
        };
        for (place, block) in blocks.iter().enumerate() {
            self.check_block(&scope, BlockId(place), block);
        }
    }

    fn check_block(&mut self, scope: &Scope<'_>, id: BlockId, block: &Block) {
        let Block {
            params,
            body,
            exit,
            handler,
        } = block;
        let at = |spot, step| Spotted {
            function: scope.id,
            block: id,
            spot,
            step,
        };
        self.check_made(scope, at(Spot::Params, 0), params);
        for (place, inst) in body.iter().enumerate() {
            let here = at(Spot::Inst(InstId(place)), place);
            self.check_reads(scope, here, &inst.args);
            self.check_inst(scope, here, inst);
            let after = at(here.spot, place + 1);
            self.check_made(scope, after, &inst.results);
        }
        let here = at(Spot::Exit, body.len());
        self.check_reads(scope, here, &exit.reads());
        self.check_exit(here, exit, body);
        for Way { target, made } in block.exit_ways() {
            let made = match made {
                Made::Nothing => Some(0),
                Made::First => Some(1),
                Made::Last => made_by(exit, target),
            };
            self.check_way(scope, here, target, made);
        }
        if let Some(target) = handler {
            self.check_way(scope, at(Spot::Handler, 0), target, Some(THROWN));
        }
    }

    fn check_made(&mut self, scope: &Scope<'_>, at: Spotted, values: &[Value]) {
        for (index, value) in values.iter().enumerate() {
            let home = Home {
                block: at.block,
                step: at.step,
                index,
            };
            if scope.home_of(*value) != Some(home) {
                self.report_at(at, Rule::MadeTwice(*value));
            }
            if value.0 > VALUE_MAX {
                self.report_at(at, Rule::TooGreat(*value));
            }
        }
    }

    fn check_reads(&mut self, scope: &Scope<'_>, at: Spotted, values: &[Value]) {
        for value in values {
            let Some(home) = scope.home_of(*value) else {
                self.report_at(at, Rule::NeverMade(*value));
                continue;
            };
            if !scope.is_known(home, at) {
                self.report_at(at, Rule::MadeElsewhere(*value));
            }
        }
    }

    /// A target: it must be there and get as many values as it has parameters.
    /// `made` are those that the exit makes itself, if that is known.
    fn check_way(&mut self, scope: &Scope<'_>, at: Spotted, target: &Target, made: Option<usize>) {
        self.check_reads(scope, at, &target.args);
        let Some(block) = scope.blocks.get(target.block.0) else {
            self.report_at(at, Rule::NoSuchBlock(target.block));
            return;
        };
        let wants = block.params.len();
        if let Some(made) = made
            && target.args.len() + made != wants
        {
            let gets = target.args.len() + made;
            let block = target.block;
            self.report_at(at, Rule::WrongParams { block, wants, gets });
        }
    }

    fn check_exit(&mut self, at: Spotted, exit: &Exit, body: &[Inst]) {
        match exit {
            Exit::Throw { code, .. } => {
                if let ErrorCode::Known(ExitCode(code)) = code
                    && control::THROW.misfit(&[number(*code)]).is_some()
                {
                    self.report_at(at, Rule::WrongCode(ExitCode(*code)));
                }
            }
            Exit::Unreachable => {
                let last = body.last().and_then(Inst::called);
                let signature = last.and_then(|id| self.signature(id));
                if signature.is_none_or(|signature| signature.gives.is_some()) {
                    self.report_at(at, Rule::ComesBack);
                }
            }
            Exit::Run {
                then: Some(then), ..
            } => self.check_function_id(at, *then),
            Exit::Either { inst, .. } => self.check_either(at, inst),
            Exit::Return(_)
            | Exit::ReturnOnly(_)
            | Exit::ReturnAlt(_)
            | Exit::Jump(_)
            | Exit::Branch { .. }
            | Exit::Repeat { .. }
            | Exit::Method { .. }
            | Exit::Run { then: None, .. }
            | Exit::Unknown { .. } => {}
        }
    }

    /// What it gives are the parameters of the blocks it leads to, so it names
    /// no results.
    fn check_either(&mut self, at: Spotted, inst: &Inst) {
        let Effect::Either { takes, .. } = inst.op.effect() else {
            self.report_at(at, Rule::Misplaced(inst.op));
            return;
        };
        let counts = Counts {
            takes: takes.len(),
            gives: 0,
        };
        self.check_counts(at, inst, &counts);
        self.check_immediates(at, inst);
    }

    fn check_inst(&mut self, scope: &Scope<'_>, at: Spotted, inst: &Inst) {
        let known = |takes: usize, gives: usize| Counts { takes, gives };
        let counts = match inst.op.effect() {
            Effect::Fixed { takes, gives } => Some(known(takes.len(), gives.len())),
            Effect::Counted { takes, gives } => {
                let takes = count_in(takes.count, &inst.immediates);
                let gives = count_in(gives.count, &inst.immediates);
                takes.zip(gives).map(|(takes, gives)| known(takes, gives))
            }
            Effect::Gathered { under, gives, .. } => {
                self.check_gathered(scope, at, inst, under.len());
                Some(known(inst.args.len(), gives.len()))
            }
            Effect::Control(Control::CallMethod) => {
                self.check_call(at, inst);
                return;
            }
            Effect::Control(_) if inst.op == control::CALLREF => {
                self.check_call(at, inst);
                return;
            }
            Effect::Control(control) if let Some(counts) = counts_of(control) => {
                if let Control::PushRegister | Control::PopRegister = control {
                    self.check_register(at, inst);
                }
                Some(counts)
            }
            Effect::Control(_)
            | Effect::Either { .. }
            | Effect::Nulls { .. }
            | Effect::Moves(_)
            | Effect::Undescribed => {
                self.report_at(at, Rule::Misplaced(inst.op));
                return;
            }
        };
        if let Some(counts) = counts {
            self.check_counts(at, inst, &counts);
        }
        self.check_immediates(at, inst);
    }

    fn check_counts(&mut self, at: Spotted, inst: &Inst, counts: &Counts) {
        let Inst {
            op, args, results, ..
        } = inst;
        let Counts { takes, gives } = *counts;
        if args.len() != takes {
            let (op, wants, gets) = (*op, takes, args.len());
            self.report_at(at, Rule::WrongArgs { op, wants, gets });
        }
        if results.len() != gives {
            let (op, named) = (*op, results.len());
            self.report_at(at, Rule::WrongResults { op, gives, named });
        }
    }

    fn check_register(&mut self, at: Spotted, inst: &Inst) {
        if let [Immediate::Register(register)] = inst.immediates.as_slice()
            && HIDDEN.contains(register)
        {
            self.report_at(at, Rule::HiddenRegister(*register));
        }
    }

    /// The last argument is the number of the others, without those that lie
    /// deeper.
    fn check_gathered(&mut self, scope: &Scope<'_>, at: Spotted, inst: &Inst, under: usize) {
        let count = inst.args.last().and_then(|count| scope.number(*count));
        let count = count.and_then(|count| usize::try_from(count).ok());
        let takes = count.and_then(|count| count.checked_add(1 + under));
        if takes != Some(inst.args.len()) {
            self.report_at(at, Rule::UnknownCount(inst.op));
        }
    }

    /// The number of the method is not written in the IR: the call names the
    /// function itself.
    fn check_call(&mut self, at: Spotted, inst: &Inst) {
        let [Immediate::Function(id)] = inst.immediates.as_slice() else {
            let op = inst.op;
            self.report_at(at, Rule::WrongImmediate { op, index: 0 });
            return;
        };
        self.check_function_id(at, *id);
        let function = self.draft.functions.get(id.0);
        if function.is_none_or(|function| function.blocks.is_empty()) {
            return;
        }
        let Some(Signature { takes, gives, .. }) = self.signature(*id) else {
            self.report_at(at, Rule::NotCallable(*id));
            return;
        };
        let gives = gives.unwrap_or(0);
        self.check_counts(at, inst, &Counts { takes, gives });
    }

    fn check_immediates(&mut self, at: Spotted, inst: &Inst) {
        // Without a cell that cannot be, nobody can tell. It has a fault of its
        // own.
        let mut operands = take(&mut self.operands);
        operands.extend(inst.immediates.iter().map_while(|part| self.operand(part)));
        let is_whole = operands.len() == inst.immediates.len();
        let misfit = inst.op.misfit(&operands).filter(|_| is_whole);
        operands.clear();
        self.operands = operands;
        if let Some(index) = misfit {
            let op = inst.op;
            self.report_at(at, Rule::WrongImmediate { op, index });
        }
        for immediate in &inst.immediates {
            let missing = match immediate {
                Immediate::Function(id) => {
                    self.check_function_id(at, *id);
                    continue;
                }
                Immediate::Cell(id) if self.draft.cells.get(id.0).is_none() => vec![*id],
                Immediate::Slice(data) => self.find_missing(data),
                Immediate::Cell(_) | Immediate::Number(_) | Immediate::Register(_) => continue,
            };
            for id in missing {
                self.report_at(at, Rule::NoSuchCell(id));
            }
        }
    }

    /// The constant as the table of instructions knows it.
    fn operand(&self, immediate: &Immediate) -> Option<Operand> {
        let cell = |id: &CellId| self.cells.get(id.0).copied().flatten();
        Some(match immediate {
            Immediate::Number(number) => Operand::Number(*number),
            Immediate::Register(register) => Operand::Register(*register),
            Immediate::Slice(data) => Operand::Slice(ltvm_asm::Data {
                bits: data.bits.clone(),
                refs: data.refs.iter().map(cell).collect::<Option<_>>()?,
            }),
            Immediate::Cell(id) => Operand::Cell(cell(id)?),
            Immediate::Function(id) => Operand::Code(BodyId(id.0)),
        })
    }

    fn check_function_id(&mut self, at: Spotted, id: FunctionId) {
        if self.draft.functions.get(id.0).is_none() {
            self.report_at(at, Rule::NoSuchFunction(id));
        }
    }

    fn signature(&self, id: FunctionId) -> Option<Signature> {
        self.signatures.get(id.0).copied().flatten()
    }
}

impl Scope<'_> {
    /// None if no block makes the value.
    fn home_of(&self, value: Value) -> Option<Home> {
        self.homes.get(self.places.of(value)?).copied().flatten()
    }

    /// Whether every way to the place goes through where the value is made.
    fn is_known(&self, home: Home, at: Spotted) -> bool {
        if home.block == at.block {
            return home.step <= at.step;
        }
        if !self.flow.is_reached(at.block) {
            return true;
        }
        if home.step == 0 {
            self.flow.dominates(home.block, at.block)
        } else {
            self.flow.passes(home.block, at.block)
        }
    }

    /// The number that the value is, if an instruction pushes it.
    fn number(&self, value: Value) -> Option<i64> {
        let home = self.home_of(value)?;
        let body = &self.blocks.get(home.block.0)?.body;
        body.get(home.step.checked_sub(1)?)?.pushed_number()
    }
}

/// Everything that is wrong, in the order of the text.
pub(crate) fn find_faults(draft: &Draft) -> Vec<Fault> {
    let functions = draft.functions.iter();
    let mut checker = Checker {
        draft,
        signatures: functions
            .map(|function| Signature::find(&function.blocks))
            .collect(),
        cells: vec![None; draft.cells.len()],
        faults: Vec::new(),
        operands: Vec::new(),
    };
    checker.check_cells();
    if draft.functions.is_empty() {
        checker.report(Place::Module, Rule::NoEntry);
    }
    let mut methods = BTreeMap::new();
    for (place, function) in draft.functions.iter().enumerate() {
        checker.check_function(FunctionId(place), function, &mut methods);
    }
    checker.faults
}

/// The cells that lead to themselves, and those that lead to them. References to
/// cells that are not there are not followed.
fn find_endless(cells: &[Cell]) -> BTreeSet<CellId> {
    if bottom_up(cells).len() == cells.len() {
        return BTreeSet::new();
    }
    let mut whole = cells.to_vec();
    for cell in &mut whole {
        cell.data.refs.retain(|below| cells.get(below.0).is_some());
    }
    let mut left: BTreeSet<CellId> = (0..cells.len()).map(CellId).collect();
    for id in bottom_up(&whole) {
        left.remove(&id);
    }
    left
}

/// The first place where each value is made.
fn find_homes(blocks: &[Block], places: &Places) -> Vec<Option<Home>> {
    let mut homes = vec![None; places.count()];
    for (place, block) in blocks.iter().enumerate() {
        let results = block.body.iter().map(|inst| &inst.results);
        for (step, values) in [&block.params].into_iter().chain(results).enumerate() {
            for (index, value) in values.iter().enumerate() {
                let home = places.of(*value).and_then(|place| homes.get_mut(place));
                home.expect("every value has a place").get_or_insert(Home {
                    block: BlockId(place),
                    step,
                    index,
                });
            }
        }
    }
    homes
}

/// What an instruction that steers the machine takes and gives if it stands in a
/// block. There it only reads and writes registers and code. None if it leads
/// elsewhere: that is what exits are for.
fn counts_of(control: Control) -> Option<Counts> {
    let (takes, gives) = match control {
        Control::PushCode(_) | Control::PushRegister => (0, 1),
        Control::PopRegister => (1, 0),
        Control::PushDictionary => (0, 2),
        Control::Change(Change::WriteRegister | Change::Join(_)) => (2, 1),
        Control::Change(Change::Give(_) | Change::WriteRegisters)
        | Control::Go(..)
        | Control::Choose { .. }
        | Control::ReturnEither
        | Control::Loop(..)
        | Control::Throw { .. }
        | Control::Try
        | Control::CallMethod
        | Control::JumpMethod
        | Control::FindMethod(_)
        | Control::SaveRegister { .. }
        | Control::SameAlt(_)
        | Control::ExchangeReturns
        | Control::AtExit
        | Control::AtExitAlt
        | Control::SetExitAlt
        | Control::CallWith(_)
        | Control::PushMethod => return None,
    };
    Some(Counts { takes, gives })
}

/// How many values an instruction with two outcomes gives to the block it leads
/// to.
fn made_by(exit: &Exit, target: &Target) -> Option<usize> {
    let Exit::Either { inst, yes, .. } = exit else {
        return None;
    };
    let Effect::Either {
        yes: more,
        no: less,
        ..
    } = inst.op.effect()
    else {
        return None;
    };
    let is_yes = core::ptr::eq(yes, target);
    Some(if is_yes { more } else { less }.len())
}

/// None if the constant that it stands in is missing, which is told elsewhere.
fn count_in(amount: Amount, immediates: &[Immediate]) -> Option<usize> {
    let number = match amount {
        Amount::Known(number) => i64::from(number),
        Amount::Operand(index) => match immediates.get(usize::from(index))? {
            Immediate::Number(number) => number.to_i64()?,
            Immediate::Register(_)
            | Immediate::Slice(_)
            | Immediate::Cell(_)
            | Immediate::Function(_) => return None,
        },
    };
    usize::try_from(number).ok()
}

fn number(number: u16) -> Operand {
    Operand::Number(i64::from(number).into())
}

/// The error with the number that the cell has here, not in the builder.
fn named(mut error: ltvm_cell::Error, CellId(id): CellId) -> ltvm_cell::Error {
    use ltvm_cell::Error::{TooDeep, TooManyBits, TooManyRefs, WrongExotic};
    if let TooDeep { cell } | TooManyBits { cell } | TooManyRefs { cell } | WrongExotic { cell } =
        &mut error
    {
        *cell = id;
    }
    error
}

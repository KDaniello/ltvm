//! The stack while code is written: which value lies where, and the commands
//! that bring it to what is wanted.
//!
//! There are two wishes. An instruction wants its arguments on top, and what
//! lies below is free. A jump wants the whole stack in a certain order.
//!
//! The commands for it are found by trying. The table tells what each of the
//! rearrangements does, so all that name the wanted places are made on a copy
//! of the stack, and the cheapest that gives what is wanted is taken.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec,
    vec::Vec,
};
use core::cell::RefCell;

use ltvm::Value;
use ltvm_asm::{Command, Effect, Layout, Move, Op, Operand, all, reach, shuffle, stack};

use crate::command::GAS_PER_COMMAND;

/// The deepest place that an instruction can name.
const PLACE_MAX: usize = 255;
/// The deepest one that fits into four bits.
const SHORT_MAX: usize = 15;
/// What is lost if a value nobody needs stays below: it is dropped some day.
pub(crate) const GAS_PER_LEFTOVER: usize = 12;

/// No command that names its places touches a deeper one.
const REACH: usize = SHORT_MAX + 2;
/// So many arguments lie within reach before the command and after it.
const ARGS_MAX: usize = 12;

/// How many ways to fill one command are tried. With three operands these are
/// eight places each, which is enough for as many arguments.
const CHOICES_MAX: usize = 512;

/// The value deeper than an instruction can reach.
pub(crate) struct TooDeep;

#[derive(Clone)]
pub(crate) struct Stack {
    /// The last one is the top.
    pub(crate) slots: Vec<Value>,
}

/// Rearrangements that name places and not counts, the shorter ones first.
pub(crate) struct Moves {
    ops: Vec<(Op, &'static [Move])>,
    answers: RefCell<BTreeMap<Question, Option<Vec<Command>>>>,
}

/// What has to be brought to the top, without the names of the values.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Question {
    /// For each place within reach the nearest one with the same value, and whether
    /// the value is needed and lies nowhere deeper.
    slots: Vec<(Option<usize>, bool)>,
    args: Vec<usize>,
}

impl Moves {
    pub(crate) fn new() -> Self {
        let mut ops: Vec<(Op, &'static [Move])> = all()
            .filter_map(|op| {
                let Effect::Moves(moves) = op.effect() else {
                    return None;
                };
                (!moves.is_empty() && names_places(op)).then_some((op, moves))
            })
            .collect();
        ops.sort_by_key(|(op, _)| bits_of(*op));
        let answers = RefCell::new(BTreeMap::new());
        Self { ops, answers }
    }
}

impl Stack {
    /// How deep the nearest place of a value is, if it is there.
    fn depth_of(&self, value: Value) -> Option<usize> {
        self.slots.iter().rev().position(|slot| *slot == value)
    }

    fn make(&mut self, commands: &[Command]) {
        for command in commands {
            let Effect::Moves(moves) = command.op.effect() else {
                unreachable!("only rearrangements are made here");
            };
            shuffle(&mut self.slots, moves, &command.operands);
        }
    }

    /// Brings the values to the top, the last one topmost. Those that `is_kept`
    /// tells of are needed below too.
    pub(crate) fn bring(
        &mut self,
        moves: &Moves,
        args: &[Value],
        is_kept: impl Fn(Value) -> bool,
    ) -> Result<Vec<Command>, TooDeep> {
        let kept: Vec<Value> = self
            .slots
            .iter()
            .copied()
            .filter(|value| is_kept(*value))
            .collect();
        let found = self.find_one(moves, args, &kept);
        let commands = match found {
            Some(commands) => commands,
            None => self.bring_each(args, &kept)?,
        };
        self.make(&commands);
        Ok(commands)
    }

    /// No command or a single one, if that is enough. The same question comes again
    /// and again, so the answers are kept.
    fn find_one(&self, moves: &Moves, args: &[Value], kept: &[Value]) -> Option<Vec<Command>> {
        let question = self.question_of(args, kept)?;
        if let Some(answer) = moves.answers.borrow().get(&question) {
            return answer.clone();
        }
        let answer = self.search_one(moves, args, kept);
        moves.answers.borrow_mut().insert(question, answer.clone());
        answer
    }

    /// All that the answer depends on: which of the values within reach are the same,
    /// which are arguments, and which must not be lost. None if an argument lies too
    /// deep for a single command, or there are more than one can bring.
    fn question_of(&self, args: &[Value], kept: &[Value]) -> Option<Question> {
        if args.len() > ARGS_MAX {
            return None;
        }
        let (below, top) = self.slots.split_at(self.slots.len().saturating_sub(REACH));
        let name_of = |value: &Value| top.iter().rev().position(|slot| slot == value);
        let slots = top.iter().map(|slot| {
            let is_kept = kept.contains(slot) && !below.contains(slot);
            (name_of(slot), is_kept)
        });
        Some(Question {
            slots: slots.collect(),
            args: args.iter().map(name_of).collect::<Option<_>>()?,
        })
    }

    fn search_one(&self, moves: &Moves, args: &[Value], kept: &[Value]) -> Option<Vec<Command>> {
        let mut best: Option<(usize, Vec<Command>)> =
            leftovers(&self.slots, args, kept).map(|left| (left * GAS_PER_LEFTOVER, vec![]));
        let mut near: Vec<usize> = args.iter().filter_map(|arg| self.depth_of(*arg)).collect();
        near.extend([0, 1, 2]);
        near.sort_unstable();
        near.dedup();
        for (op, steps) in &moves.ops {
            let gas = GAS_PER_COMMAND + bits_of(*op);
            if best.as_ref().is_some_and(|(least, _)| *least <= gas) {
                break;
            }
            let operands = u32::try_from(op.layout().len()).unwrap_or(u32::MAX);
            if near.len().saturating_pow(operands) > CHOICES_MAX {
                continue;
            }
            for operands in choices(op.layout(), &near) {
                if reach(steps, &operands) > self.slots.len() {
                    continue;
                }
                let mut slots = self.slots.clone();
                shuffle(&mut slots, steps, &operands);
                let Some(left) = leftovers(&slots, args, kept) else {
                    continue;
                };
                let cost = gas + left * GAS_PER_LEFTOVER;
                if best.as_ref().is_none_or(|(least, _)| cost < *least) {
                    best = Some((cost, vec![Command { op: *op, operands }]));
                }
            }
        }
        best.map(|(_, commands)| commands)
    }

    /// Brings one value after another. A value that is not needed below is
    /// moved, and the others are copied.
    fn bring_each(&self, args: &[Value], kept: &[Value]) -> Result<Vec<Command>, TooDeep> {
        let mut stack = self.clone();
        let mut commands = Vec::new();
        // Some of the first ones can lie right already.
        let is_free = |place: usize, value: &Value| {
            !kept.contains(value) && !args.iter().skip(place + 1).any(|later| later == value)
        };
        let ready = (0..=args.len()).rev().find(|count| {
            let first = args.iter().take(*count);
            let is_there = stack
                .slots
                .iter()
                .rev()
                .take(*count)
                .rev()
                .eq(first.clone());
            is_there
                && first
                    .enumerate()
                    .all(|(place, value)| is_free(place, value))
        });
        for (place, value) in args.iter().enumerate().skip(ready.unwrap_or(0)) {
            // Those that are brought already must stay where they are.
            let below = stack.slots.iter().rev().skip(place);
            let below = below.clone().position(|slot| slot == value);
            let next = match below {
                Some(depth) if is_free(place, value) => raise(depth + place)?,
                Some(_) | None => vec![copy(stack.depth_of(*value).ok_or(TooDeep)?)?],
            };
            stack.make(&next);
            commands.extend(next);
        }
        Ok(commands)
    }

    /// Makes the stack exactly this.
    pub(crate) fn arrange(
        &mut self,
        moves: &Moves,
        wanted: &[Value],
    ) -> Result<Vec<Command>, TooDeep> {
        let by_places = self.exchange(wanted)?;
        let by_top = self.replace(moves, wanted);
        let commands = match by_top {
            Some(by_top) if gas_of(&by_top) < gas_of(&by_places) => by_top,
            Some(_) | None => by_places,
        };
        self.make(&commands);
        assert!(self.slots == wanted, "the stack is what was wanted");
        Ok(commands)
    }

    /// Brings all that is wanted to the top and drops the rest under it.
    fn replace(&self, moves: &Moves, wanted: &[Value]) -> Option<Vec<Command>> {
        let mut stack = self.clone();
        let mut commands = stack.bring(moves, wanted, |_| false).ok()?;
        let below = stack.slots.len().checked_sub(wanted.len())?;
        commands.extend(drop_under(below, wanted.len())?);
        Some(commands)
    }

    /// The order that these values have once the others are gone for the least gas:
    /// the one on top takes the place of each that goes.
    pub(crate) fn settled(&self, wanted: &[Value]) -> Vec<Value> {
        let mut missing = wanted.to_vec();
        let mut take = |slot: &Value| {
            let place = missing.iter().position(|value| value == slot)?;
            Some(missing.remove(place))
        };
        let mut slots: VecDeque<Option<Value>> = self.slots.iter().map(&mut take).collect();
        let mut order = Vec::new();
        while let Some(deepest) = slots.pop_front() {
            let mut next = deepest;
            while next.is_none()
                && let Some(top) = slots.pop_back()
            {
                next = top;
            }
            order.extend(next);
        }
        order.extend(missing);
        order
    }

    /// Puts the values to their places one by one, from the deepest up.
    fn exchange(&self, wanted: &[Value]) -> Result<Vec<Command>, TooDeep> {
        let mut stack = self.clone();
        let mut commands = Vec::new();
        loop {
            let needless = stack.needless_on_top(wanted);
            if needless > 0 {
                stack.make(&drops(needless));
                // To exchange the top one with another and drop it is one command.
                let place = commands.last().and_then(exchanged_with);
                if let Some(place) = place {
                    commands.pop();
                    commands.push(write_over(place));
                }
                commands.extend(drops(needless - usize::from(place.is_some())));
                continue;
            }
            let next = if let Some(place) = first_difference(&stack.slots, wanted) {
                let value = *wanted
                    .get(place)
                    .expect("the difference is in what is wanted");
                stack.fix(place, value, wanted)?
            } else {
                return Ok(commands);
            };
            stack.make(&next);
            commands.extend(next);
        }
    }

    /// How many values on the top are more than are wanted of their kind.
    fn needless_on_top(&self, wanted: &[Value]) -> usize {
        let count = |list: &[Value], value: Value| list.iter().filter(|own| **own == value).count();
        let mut left = self.slots.clone();
        while let Some(value) = left.last().copied()
            && count(&left, value) > count(wanted, value)
        {
            left.pop();
        }
        self.slots.len() - left.len()
    }

    /// Puts the value to a place counted from the bottom.
    fn fix(&self, place: usize, value: Value, wanted: &[Value]) -> Result<Vec<Command>, TooDeep> {
        let top = self.slots.len();
        let above = self.slots.iter().enumerate().skip(place);
        let mut above = above.filter(|(at, own)| **own == value && wanted.get(*at) != Some(own));
        if let Some((at, _)) = above.next_back() {
            return exchange(top - 1 - at, top - 1 - place);
        }
        // All that there are stand right, so one more is made.
        let depth = self.depth_of(value).ok_or(TooDeep)?;
        let mut commands = vec![copy(depth)?];
        if place < top {
            commands.extend(exchange(0, top - place)?);
        }
        Ok(commands)
    }

    /// Drops the values on the top that nobody needs, and one right under it.
    pub(crate) fn clean(&mut self, is_needed: impl Fn(Value) -> bool) -> Vec<Command> {
        let top = self.slots.iter().rev();
        let needless = top.take_while(|value| !is_needed(**value)).count();
        let mut commands = drops(needless);
        self.make(&commands);
        if let [.., below, _] = self.slots.as_slice()
            && !is_needed(*below)
        {
            let nip = vec![command(stack::NIP, &[])];
            self.make(&nip);
            commands.extend(nip);
        }
        commands
    }
}

fn names_places(op: Op) -> bool {
    op.layout().iter().all(|layout| match layout {
        Layout::Stack(field) | Layout::Deeper(field) => field.bits <= 4,
        Layout::Number(_)
        | Layout::Long
        | Layout::Register
        | Layout::Cell
        | Layout::CodeRef
        | Layout::Data(_)
        | Layout::Code(_)
        | Layout::Text => false,
    })
}

fn bits_of(op: Op) -> usize {
    let operands = op.layout().iter().map(|layout| match layout {
        Layout::Stack(field) | Layout::Deeper(field) | Layout::Number(field) => {
            usize::from(field.bits)
        }
        Layout::Long
        | Layout::Register
        | Layout::Cell
        | Layout::CodeRef
        | Layout::Data(_)
        | Layout::Code(_)
        | Layout::Text => 0,
    });
    usize::from(op.bits()) + operands.sum::<usize>()
}

fn gas_of(commands: &[Command]) -> usize {
    let gas = commands
        .iter()
        .map(|command| GAS_PER_COMMAND + bits_of(command.op));
    gas.sum()
}

fn command(op: Op, places: &[usize]) -> Command {
    let place = |place: &usize| i16::try_from(*place).expect("a place is checked to be near");
    let operands = places.iter().map(|at| Operand::Stack(place(at))).collect();
    Command { op, operands }
}

fn counted(op: Op, counts: &[usize]) -> Command {
    let count = |count: &usize| i64::try_from(*count).expect("a count is small");
    let operands = counts.iter().map(|at| Operand::Number(count(at).into()));
    let operands = operands.collect();
    Command { op, operands }
}

/// How many values lie below the arguments and are needed by nobody. None if
/// the arguments are not on top, or a value that is needed below is not there.
fn leftovers(slots: &[Value], args: &[Value], kept: &[Value]) -> Option<usize> {
    let (below, top) = slots.split_at_checked(slots.len().checked_sub(args.len())?)?;
    if top != args || kept.iter().any(|value| !below.contains(value)) {
        return None;
    }
    let mut needed: Vec<Value> = kept.to_vec();
    needed.sort_unstable();
    needed.dedup();
    Some(below.len() - needed.len())
}

/// All ways to fill the operands with these places. A place above the old top
/// belongs to a copy that the command has just made.
fn choices(layout: &[Layout], near: &[usize]) -> Vec<Vec<Operand>> {
    let mut found = vec![vec![]];
    for part in layout {
        let (Layout::Stack(field) | Layout::Deeper(field)) = part else {
            return vec![];
        };
        let is_written = |place: &i16| {
            let written = u32::try_from(i32::from(*place) - i32::from(field.plus));
            written.is_ok_and(|written| (field.from..=field.to).contains(&written))
        };
        let near = near.iter().filter_map(|place| i16::try_from(*place).ok());
        let places: Vec<i16> = [-2, -1]
            .into_iter()
            .chain(near)
            .filter(is_written)
            .collect();
        let is_deeper = matches!(part, Layout::Deeper(_));
        found = found
            .into_iter()
            .flat_map(|before: Vec<Operand>| {
                places
                    .iter()
                    .filter_map(move |place| {
                        let is_right = match before.last() {
                            Some(Operand::Stack(above)) if is_deeper => above < place,
                            Some(_) | None => true,
                        };
                        let next = before.iter().cloned().chain([Operand::Stack(*place)]);
                        is_right.then(|| next.collect())
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    found
}

fn first_difference(slots: &[Value], wanted: &[Value]) -> Option<usize> {
    (0..wanted.len()).find(|place| slots.get(*place) != wanted.get(*place))
}

fn copy(depth: usize) -> Result<Command, TooDeep> {
    match depth {
        0 => Ok(command(stack::DUP, &[])),
        1 => Ok(command(stack::OVER, &[])),
        2..=SHORT_MAX => Ok(command(stack::PUSH, &[depth])),
        16..=PLACE_MAX => Ok(command(stack::PUSH_LONG, &[depth])),
        _ => Err(TooDeep),
    }
}

/// Moves a value to the top, and those above it one place down.
fn raise(depth: usize) -> Result<Vec<Command>, TooDeep> {
    match depth {
        0 => Ok(vec![]),
        1 => Ok(vec![command(stack::SWAP, &[])]),
        2 => Ok(vec![command(stack::ROT, &[])]),
        3..=16 => Ok(vec![counted(stack::BLKSWAP, &[1, depth])]),
        // The old one stays below, needed by nobody.
        _ => Ok(vec![copy(depth)?]),
    }
}

/// Exchanges two places, the first one nearer to the top.
fn exchange(near: usize, far: usize) -> Result<Vec<Command>, TooDeep> {
    match (near, far) {
        (0, 1) => Ok(vec![command(stack::SWAP, &[])]),
        (0, 2..=SHORT_MAX) => Ok(vec![command(stack::XCHG_0I, &[far])]),
        (0, 16..=PLACE_MAX) => Ok(vec![command(stack::XCHG_0I_LONG, &[far])]),
        (1, 2..=SHORT_MAX) => Ok(vec![command(stack::XCHG_1I, &[far])]),
        (2..=SHORT_MAX, 3..=SHORT_MAX) => Ok(vec![command(stack::XCHG_IJ, &[near, far])]),
        (_, 0..=PLACE_MAX) => {
            let mut commands = exchange(0, near)?;
            commands.extend(exchange(0, far)?);
            commands.extend(exchange(0, near)?);
            Ok(commands)
        }
        (_, _) => Err(TooDeep),
    }
}

fn drops(count: usize) -> Vec<Command> {
    match count {
        0 => vec![],
        1 => vec![command(stack::DROP, &[])],
        2 => vec![command(stack::DROP2, &[])],
        3..=SHORT_MAX => vec![counted(stack::BLKDROP, &[count])],
        _ => {
            let mut commands = vec![counted(stack::BLKDROP, &[SHORT_MAX])];
            commands.extend(drops(count - SHORT_MAX));
            commands
        }
    }
}

/// The place that the command exchanges with the top, if that is all it does.
fn exchanged_with(command: &Command) -> Option<usize> {
    match command.operands.as_slice() {
        [] if command.op == stack::SWAP => Some(1),
        [Operand::Stack(place)] if [stack::XCHG_0I, stack::XCHG_0I_LONG].contains(&command.op) => {
            usize::try_from(*place).ok()
        }
        _ => None,
    }
}

/// Puts the top value to a deeper place, and what was there is gone.
fn write_over(place: usize) -> Command {
    match place {
        0 => command(stack::DROP, &[]),
        1 => command(stack::NIP, &[]),
        2..=SHORT_MAX => command(stack::POP, &[place]),
        _ => command(stack::POP_LONG, &[place]),
    }
}

/// Drops so many values under the top ones.
fn drop_under(count: usize, top: usize) -> Option<Vec<Command>> {
    match (count, top) {
        (0, _) => Some(vec![]),
        (_, 0) => Some(drops(count)),
        (1, 1) => Some(vec![command(stack::NIP, &[])]),
        (1..=SHORT_MAX, 1..=SHORT_MAX) => Some(vec![counted(stack::BLKDROP2, &[count, top])]),
        (_, 1..=SHORT_MAX) => {
            let mut commands = vec![counted(stack::BLKDROP2, &[SHORT_MAX, top])];
            commands.extend(drop_under(count - SHORT_MAX, top)?);
            Some(commands)
        }
        (_, _) => None,
    }
}

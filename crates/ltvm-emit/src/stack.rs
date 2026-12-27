//! The stack while code is written: which value lies where, and the commands
//! that bring it to what is wanted.
//!
//! There are two wishes. An instruction wants its arguments on top, and what
//! lies below is free. A jump wants the whole stack in a certain order.
//!
//! The commands for it are found by trying. The table tells what each of the
//! rearrangements does, so those that name the wanted places are made on a copy of the
//! stack, the cheapest one first, until one gives what is wanted. The copy has no
//! values in it but only tells which places hold the same, and so an answer is good for
//! every stack that looks like this one.

use alloc::{collections::BTreeMap, vec::Vec};
use core::{array, cell::RefCell};

use ltvm::Value;
use ltvm_asm::{Amount, Command, Effect, Layout, Move, Op, Operand, all, reach, shuffle, stack};

use crate::command::GAS_PER_COMMAND;

/// The deepest place that an instruction can name.
const PLACE_MAX: usize = 255;
/// The deepest one that fits into four bits.
const SHORT_MAX: usize = 15;
/// What is lost if a value nobody needs stays below: it is dropped some day.
pub(crate) const GAS_PER_LEFTOVER: usize = 12;
/// No rearrangement costs less.
const GAS_MIN: usize = GAS_PER_COMMAND + 8;

/// No command that names its places touches a deeper one.
const REACH: usize = SHORT_MAX + 2;
/// So many arguments lie within reach before the command and after it.
const ARGS_MAX: usize = 12;
/// No rearrangement has more operands.
const OPERANDS_MAX: usize = 3;

/// How many ways to fill one command are tried. With three operands these are
/// eight places each, which is enough for as many arguments.
const CHOICES_MAX: usize = 512;
/// Two places above the old top, for the copies that a command has just made, all
/// those that arguments can have, and the three uppermost.
const PLACES_MAX: usize = 2 + ARGS_MAX + 3;
/// The upper one of the two. It also stands where a command has no operand.
const ABOVE: i16 = -2;
/// No command that names its places drops more values.
const DROPPED_MAX: usize = 2;
/// The name of all values that no command moves and that are not asked for.
const STAYS: u8 = 31;

/// The value deeper than an instruction can reach.
pub(crate) struct TooDeep;

#[derive(Clone)]
pub(crate) struct Stack {
    /// The last one is the top.
    pub(crate) slots: Vec<Value>,
}

/// A command that rearranges the stack. Many are tried for one that is written, so
/// it owns no memory.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shift {
    op: Op,
    /// Places or counts, as the table tells. The rest of them mean nothing.
    operands: [i16; OPERANDS_MAX],
}

/// Rearrangements that name places and not counts, the ones that cost least first.
pub(crate) struct Moves {
    ways: Vec<Way>,
    /// So many of the uppermost values are moved by some of them whatever their
    /// operands are.
    moved: usize,
    /// The same question comes again and again, so the answers are kept.
    answers: RefCell<BTreeMap<Question, Answer>>,
}

/// One of the rearrangements, whatever its operands are.
struct Way {
    op: Op,
    steps: &'static [Move],
    gas: usize,
    /// How many values more there are after it.
    growth: isize,
    /// How many there must be before it, if the operands ask for no more.
    reach: usize,
    /// If there are fewer, the first of these are none.
    operands: [Slot; OPERANDS_MAX],
    count: usize,
    /// Whether the last step brings the value to the top that the last operand names.
    ends_with_last: bool,
}

/// The places that an operand can name.
#[derive(Clone, Copy)]
struct Slot {
    from: i16,
    to: i16,
    /// Whether it must lie deeper than the place before it.
    is_deeper: bool,
}

/// What has to be brought to the top, without the names of the values: each is
/// called by the nearest place where it lies. Nothing is in it that no answer depends
/// on, so many stacks ask the same.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Question {
    /// The top is the last one. Zeros follow.
    names: [u8; REACH],
    height: u8,
    /// Topmost is the last one. Zeros follow.
    args: [u8; ARGS_MAX],
    count: u8,
    /// A bit for each name that is needed below and could be lost.
    kept: u32,
}

/// The commands that are tried for one question, in memory that all of them share.
struct Trial<'q> {
    question: &'q Question,
    /// The places that are worth to be named: see [`Question::places`].
    places: &'q [i16],
    /// How the stack looks after a command, and before the last step of it.
    names: Vec<u8>,
    earlier: Vec<u8>,
}

/// How a question is answered with no more than one command.
#[derive(Clone, Copy)]
enum Answer {
    Ready,
    By(Shift),
    /// One command is not enough.
    Never,
}

impl Stack {
    /// How deep the nearest place of a value is, if it is there.
    fn depth_of(&self, value: Value) -> Option<usize> {
        self.slots.iter().rev().position(|slot| *slot == value)
    }

    fn make(&mut self, shift: Shift, made: &mut Vec<Shift>) {
        shift.make(&mut self.slots);
        made.push(shift);
    }

    /// Brings the values to the top, the last one topmost. Those that `is_kept`
    /// tells of are needed below too.
    pub(crate) fn bring(
        &mut self,
        moves: &Moves,
        args: &[Value],
        is_kept: impl Fn(Value) -> bool,
        made: &mut Vec<Shift>,
    ) -> Result<(), TooDeep> {
        let question = Question::new(&self.slots, args, moves.moved, &is_kept);
        match question.map_or(Answer::Never, |question| moves.answer(question)) {
            Answer::Ready => {}
            Answer::By(shift) => self.make(shift, made),
            Answer::Never => self.bring_each(args, is_kept, made)?,
        }
        Ok(())
    }

    /// Brings one value after another. A value that is not needed below is
    /// moved, and the others are copied.
    fn bring_each(
        &mut self,
        args: &[Value],
        is_kept: impl Fn(Value) -> bool,
        made: &mut Vec<Shift>,
    ) -> Result<(), TooDeep> {
        let is_free = |place: usize, value: Value| {
            !is_kept(value) && !args.iter().skip(place + 1).any(|later| *later == value)
        };
        // Some of the first ones can lie right already.
        let ready = (0..=args.len()).rev().find(|count| {
            let first = args.split_at(*count).0;
            let mut places = first.iter().enumerate();
            self.slots.ends_with(first) && places.all(|(place, value)| is_free(place, *value))
        });
        for (place, value) in args.iter().enumerate().skip(ready.unwrap_or(0)) {
            // Those that are brought already must stay where they are.
            let below = self.slots.iter().rev().skip(place);
            match below.clone().position(|slot| slot == value) {
                Some(depth) if is_free(place, *value) => {
                    if let Some(shift) = raise(depth + place)? {
                        self.make(shift, made);
                    }
                }
                Some(_) | None => {
                    let shift = copy(self.depth_of(*value).ok_or(TooDeep)?)?;
                    self.make(shift, made);
                }
            }
        }
        Ok(())
    }

    /// Makes the stack exactly this.
    pub(crate) fn arrange(
        &mut self,
        moves: &Moves,
        wanted: &[Value],
        made: &mut Vec<Shift>,
    ) -> Result<(), TooDeep> {
        if self.slots == wanted {
            return Ok(());
        }
        let mut by_top = self.clone();
        let start = made.len();
        self.exchange(wanted, made)?;
        assert!(self.slots == wanted, "the stack is what was wanted");
        let gas = gas_of(made.split_at(start).1);
        if gas > GAS_MIN {
            let mut other = Vec::new();
            if by_top.replace(moves, wanted, &mut other) && gas_of(&other) < gas {
                made.truncate(start);
                made.extend(other);
            }
        }
        Ok(())
    }

    /// Brings all that is wanted to the top and drops the rest under it, if there
    /// are commands for that.
    fn replace(&mut self, moves: &Moves, wanted: &[Value], made: &mut Vec<Shift>) -> bool {
        if self.bring(moves, wanted, |_| false, made).is_err() {
            return false;
        }
        let Some(below) = self.slots.len().checked_sub(wanted.len()) else {
            return false;
        };
        let is_done = self.drop_under(below, wanted.len(), made);
        assert!(!is_done || self.slots == wanted, "it is as it was wanted");
        is_done
    }

    /// Drops so many values under the top ones, if that can be done.
    fn drop_under(&mut self, count: usize, top: usize, made: &mut Vec<Shift>) -> bool {
        let mut left = count;
        while left > 0 {
            let shift = match (left, top) {
                (_, 0) => {
                    self.drop_top(left, made);
                    return true;
                }
                (1, 1) => Shift::new(stack::NIP, &[]),
                (_, 1..=SHORT_MAX) => Shift::new(stack::BLKDROP2, &[left.min(SHORT_MAX), top]),
                (_, _) => return false,
            };
            self.make(shift, made);
            left = left.saturating_sub(SHORT_MAX);
        }
        true
    }

    fn drop_top(&mut self, count: usize, made: &mut Vec<Shift>) {
        let mut left = count;
        while left > 0 {
            let shift = match left {
                1 => Shift::new(stack::DROP, &[]),
                2 => Shift::new(stack::DROP2, &[]),
                _ => Shift::new(stack::BLKDROP, &[left.min(SHORT_MAX)]),
            };
            self.make(shift, made);
            left = left.saturating_sub(SHORT_MAX);
        }
    }

    /// The order that these values have once the others are gone for the least gas:
    /// the one on top takes the place of each that goes.
    pub(crate) fn settled(&self, wanted: &[Value]) -> Vec<Value> {
        let mut missing = wanted.to_vec();
        let mut take = |slot: &Value| {
            let place = missing.iter().position(|value| value == slot)?;
            Some(missing.remove(place))
        };
        let slots: Vec<Option<Value>> = self.slots.iter().map(&mut take).collect();
        let mut order = Vec::with_capacity(wanted.len());
        let mut slots = slots.into_iter();
        while let Some(deepest) = slots.next() {
            let mut next = deepest;
            while next.is_none()
                && let Some(top) = slots.next_back()
            {
                next = top;
            }
            order.extend(next);
        }
        order.extend(missing);
        order
    }

    /// Puts the values to their places one by one, from the deepest up.
    fn exchange(&mut self, wanted: &[Value], made: &mut Vec<Shift>) -> Result<(), TooDeep> {
        let start = made.len();
        loop {
            let needless = self.needless_on_top(wanted);
            if needless > 0 {
                // To exchange the top one with another and drop it is one command.
                let last = made.split_at(start).1.last();
                if let Some(place) = last.and_then(|shift| shift.exchanged_with()) {
                    made.pop();
                    made.push(write_over(place));
                    self.slots.pop();
                    self.drop_top(needless - 1, made);
                } else {
                    self.drop_top(needless, made);
                }
                continue;
            }
            let Some(place) = first_difference(&self.slots, wanted) else {
                return Ok(());
            };
            let value = wanted.get(place);
            let value = *value.expect("the difference is in what is wanted");
            self.fix(place, value, wanted, made)?;
        }
    }

    /// How many values on the top are more than are wanted of their kind.
    fn needless_on_top(&self, wanted: &[Value]) -> usize {
        let count = |list: &[Value], value: Value| list.iter().filter(|own| **own == value).count();
        let mut left = self.slots.as_slice();
        while let Some((value, below)) = left.split_last()
            && count(left, *value) > count(wanted, *value)
        {
            left = below;
        }
        self.slots.len() - left.len()
    }

    /// Puts the value to a place counted from the bottom.
    fn fix(
        &mut self,
        place: usize,
        value: Value,
        wanted: &[Value],
        made: &mut Vec<Shift>,
    ) -> Result<(), TooDeep> {
        let top = self.slots.len();
        let above = self.slots.iter().enumerate().skip(place);
        let mut above = above.filter(|(at, own)| **own == value && wanted.get(*at) != Some(own));
        if let Some((at, _)) = above.next_back() {
            return self.exchange_two(top - 1 - at, top - 1 - place, made);
        }
        // All that there are stand right, so one more is made.
        let depth = self.depth_of(value).ok_or(TooDeep)?;
        self.make(copy(depth)?, made);
        if place < top {
            self.exchange_two(0, top - place, made)?;
        }
        Ok(())
    }

    /// Exchanges two places, the first one nearer to the top.
    fn exchange_two(
        &mut self,
        near: usize,
        far: usize,
        made: &mut Vec<Shift>,
    ) -> Result<(), TooDeep> {
        match (near, far) {
            (0, _) => self.make(exchange_top(far)?, made),
            (1, 2..=SHORT_MAX) => self.make(Shift::new(stack::XCHG_1I, &[far]), made),
            (2..=SHORT_MAX, 3..=SHORT_MAX) => {
                self.make(Shift::new(stack::XCHG_IJ, &[near, far]), made);
            }
            (_, _) => {
                for place in [near, far, near] {
                    self.make(exchange_top(place)?, made);
                }
            }
        }
        Ok(())
    }

    /// Drops the values on the top that nobody needs, and one right under it.
    pub(crate) fn clean(&mut self, is_needed: impl Fn(Value) -> bool, made: &mut Vec<Shift>) {
        let top = self.slots.iter().rev();
        let needless = top.take_while(|value| !is_needed(**value)).count();
        self.drop_top(needless, made);
        if let [.., below, _] = self.slots.as_slice()
            && !is_needed(*below)
        {
            self.make(Shift::new(stack::NIP, &[]), made);
        }
    }
}

impl Shift {
    fn new(op: Op, operands: &[usize]) -> Self {
        let operand = |at: usize| i16::try_from(operands.get(at).copied().unwrap_or(0));
        let operands = array::from_fn(|at| operand(at).expect("a place is checked to be near"));
        Self { op, operands }
    }

    pub(crate) fn gas(self) -> usize {
        GAS_PER_COMMAND + self.bits()
    }

    pub(crate) fn bits(self) -> usize {
        bits_of(self.op)
    }

    pub(crate) fn command(self) -> Command {
        let count = self.op.layout().len();
        let operands = self.written().into_iter().take(count).collect();
        Command {
            op: self.op,
            operands,
        }
    }

    /// The operands as the command holds them.
    fn written(self) -> [Operand; OPERANDS_MAX] {
        let mut layout = self.op.layout().iter();
        self.operands.map(|operand| match layout.next() {
            Some(Layout::Number(_)) => Operand::Number(i64::from(operand).into()),
            Some(
                Layout::Stack(_)
                | Layout::Deeper(_)
                | Layout::Long
                | Layout::Register
                | Layout::Cell
                | Layout::CodeRef
                | Layout::Data(_)
                | Layout::Code(_)
                | Layout::Text,
            )
            | None => Operand::Stack(operand),
        })
    }

    fn make(self, slots: &mut Vec<Value>) {
        let Effect::Moves(moves) = self.op.effect() else {
            unreachable!("only rearrangements are made here");
        };
        shuffle(slots, moves, &self.written());
    }

    /// The place that it exchanges with the top, if that is all it does.
    fn exchanged_with(self) -> Option<usize> {
        let [place, ..] = self.operands;
        if self.op == stack::SWAP {
            Some(1)
        } else if self.op == stack::XCHG_0I || self.op == stack::XCHG_0I_LONG {
            usize::try_from(place).ok()
        } else {
            None
        }
    }
}

impl Moves {
    pub(crate) fn new() -> Self {
        let mut ways: Vec<Way> = all().filter_map(Way::new).collect();
        ways.sort_by_key(|way| way.gas);
        // Whatever the stack is, the costs of two commands differ by as much.
        ways.sort_by_key(Way::cost);
        let moved = ways.iter().map(|way| way.reach).max().unwrap_or(0);
        let answers = RefCell::new(BTreeMap::new());
        Self {
            ways,
            moved,
            answers,
        }
    }

    fn answer(&self, question: Question) -> Answer {
        if let Some(answer) = self.answers.borrow().get(&question) {
            return *answer;
        }
        let answer = question.search(&self.ways);
        self.answers.borrow_mut().insert(question, answer);
        answer
    }
}

impl Way {
    /// None if the command does not rearrange, or is told how many values to take.
    fn new(op: Op) -> Option<Self> {
        let Effect::Moves(steps) = op.effect() else {
            return None;
        };
        if steps.is_empty() || !names_places(op) {
            return None;
        }
        let count = op.layout().len();
        let mut layout = op.layout().iter();
        let none = OPERANDS_MAX.checked_sub(count)?;
        let operands =
            array::from_fn(|at| Slot::new((at >= none).then(|| layout.next()).flatten()));
        let nowhere = [const { Operand::Stack(ABOVE) }; OPERANDS_MAX];
        let growth = steps.iter().map(|step| match *step {
            Move::Copy(_) => 1,
            Move::Drop { count, .. } => -isize::try_from(count.count_in(&nowhere)).unwrap_or(0),
            Move::Repeat { count, .. } => isize::try_from(count.count_in(&nowhere)).unwrap_or(0),
            Move::Swap(..) | Move::Rotate { .. } | Move::Reverse { .. } => 0,
        });
        Some(Self {
            op,
            steps,
            gas: GAS_PER_COMMAND + bits_of(op),
            growth: growth.sum(),
            reach: reach(steps, &nowhere),
            operands,
            count,
            ends_with_last: ends_with_last(steps, count),
        })
    }

    /// What it costs with the drops of the values that it adds.
    fn cost(&self) -> isize {
        let gas = isize::try_from(self.gas).unwrap_or(isize::MAX);
        gas + self.growth * GAS_PER_LEFTOVER.cast_signed()
    }
}

impl Slot {
    /// A command without the operand names there one place and no other, so that it is
    /// tried once.
    fn new(layout: Option<&Layout>) -> Self {
        let Some(Layout::Stack(field) | Layout::Deeper(field)) = layout else {
            return Self {
                from: ABOVE,
                to: ABOVE,
                is_deeper: false,
            };
        };
        let place = |written: u32| i16::try_from(written).unwrap_or(i16::MAX - 1) + field.plus;
        Self {
            from: place(field.from),
            to: place(field.to),
            is_deeper: matches!(layout, Some(Layout::Deeper(_))),
        }
    }

    fn holds(self, place: i16, before: i16) -> bool {
        (self.from..=self.to).contains(&place) && (!self.is_deeper || before < place)
    }
}

impl Question {
    /// None if an argument lies too deep for a single command, or there are more than
    /// one can bring.
    fn new(
        slots: &[Value],
        args: &[Value],
        moved: usize,
        is_kept: impl Fn(Value) -> bool,
    ) -> Option<Self> {
        let mut own = [0; ARGS_MAX];
        if args.len() > own.len() {
            return None;
        }
        for (own, arg) in own.iter_mut().zip(args) {
            *own = nearest(slots, *arg)?;
        }
        // A deeper value stays where it is and under the arguments, but for the
        // arguments themselves.
        let stays = moved.max(args.len() + DROPPED_MAX);
        let mut question = Self {
            names: [0; REACH],
            height: 0,
            args: own,
            count: u8::try_from(args.len()).ok()?,
            kept: 0,
        };
        let top = slots.split_at(slots.len().saturating_sub(REACH)).1;
        for (slot, depth) in top.iter().zip((0..top.len()).rev()) {
            let is_near = depth < stays;
            let name = if is_near || args.contains(slot) {
                nearest(slots, *slot)?
            } else {
                STAYS
            };
            // Below the deepest one that matters nothing is told.
            if is_near || name != STAYS || question.height > 0 {
                question.push(name)?;
            }
            let is_nearest = usize::from(name) == depth;
            if is_nearest && is_kept(*slot) && !stays_below(slots, *slot, depth, stays) {
                question.kept |= 1 << name;
            }
        }
        Some(question)
    }

    fn push(&mut self, name: u8) -> Option<()> {
        *self.names.get_mut(usize::from(self.height))? = name;
        self.height += 1;
        Some(())
    }

    fn names(&self) -> &[u8] {
        self.names.split_at(usize::from(self.height)).0
    }

    fn args(&self) -> &[u8] {
        self.args.split_at(usize::from(self.count)).0
    }

    /// The cheapest command that does it. What it costs does not depend on its
    /// operands, so the first one that fits is taken.
    fn search(&self, ways: &[Way]) -> Answer {
        let ready = self.is_done(self.names()).then(|| self.left_after(0));
        let ready = ready.flatten().map(|left| left * GAS_PER_LEFTOVER);
        let (places, count) = self.places();
        let mut trial = Trial {
            question: self,
            places: places.split_at(count).0,
            names: Vec::with_capacity(REACH + OPERANDS_MAX),
            earlier: Vec::with_capacity(REACH + OPERANDS_MAX),
        };
        for way in ways {
            let Some(left) = self.left_after(way.growth) else {
                continue;
            };
            let cost = way.gas + left * GAS_PER_LEFTOVER;
            if ready.is_some_and(|ready| ready <= cost) {
                break;
            }
            if let Some(operands) = trial.fill(way) {
                let op = way.op;
                return Answer::By(Shift { op, operands });
            }
        }
        ready.map_or(Answer::Never, |_| Answer::Ready)
    }

    /// How many values lie below the arguments and are needed by nobody. None if
    /// something that is needed is surely lost.
    fn left_after(&self, growth: isize) -> Option<usize> {
        let height = usize::from(self.height).checked_add_signed(growth)?;
        let needed = self.args().len() + usize::try_from(self.kept.count_ones()).ok()?;
        height.checked_sub(needed)
    }

    /// Whether the arguments are on top, and all that is needed lies below.
    fn is_done(&self, names: &[u8]) -> bool {
        let Some(below) = names.strip_suffix(self.args()) else {
            return false;
        };
        let found = below.iter().fold(0_u32, |found, name| found | 1 << *name);
        found & self.kept == self.kept
    }

    /// Makes steps of a command. If it has fewer operands, the first ones are none.
    fn make(&self, names: &mut Vec<u8>, way: &Way, steps: &[Move], operands: [i16; OPERANDS_MAX]) {
        names.clear();
        names.extend_from_slice(self.names());
        let operands = operands.map(Operand::Stack);
        shuffle(names, steps, operands.split_at(OPERANDS_MAX - way.count).1);
    }

    /// The places that are worth to be named: those of the arguments, and the
    /// uppermost. A place above the old top belongs to a copy that the command has just
    /// made.
    fn places(&self) -> ([i16; PLACES_MAX], usize) {
        let named = self
            .args()
            .iter()
            .fold(0b111_u32, |named, arg| named | 1 << *arg);
        let near = (0..i16::from(self.height)).filter(|place| named & 1 << *place != 0);
        let mut places = [ABOVE; PLACES_MAX];
        let mut count = 0;
        for (own, place) in places
            .iter_mut()
            .zip([ABOVE, ABOVE + 1].into_iter().chain(near))
        {
            *own = place;
            count += 1;
        }
        (places, count)
    }
}

impl Trial<'_> {
    /// The first operands with which the command does it.
    fn fill(&mut self, way: &Way) -> Option<[i16; OPERANDS_MAX]> {
        let near = u32::try_from(self.places.len() - 2).unwrap_or(u32::MAX);
        let count = u32::try_from(way.count).unwrap_or(u32::MAX);
        let choices = usize::try_from(near.saturating_pow(count)).unwrap_or(usize::MAX);
        if choices > CHOICES_MAX || way.reach > usize::from(self.question.height) {
            return None;
        }
        let places = self.places;
        let held = |slot: Slot, before: i16| {
            let places = places.iter().copied();
            places.filter(move |place| slot.holds(*place, before))
        };
        let [first, second, third] = way.operands;
        for one in held(first, ABOVE) {
            for two in held(second, one) {
                self.make_earlier(way, one, two);
                for three in held(third, two) {
                    let mut operands = [one, two, three];
                    if self.can_do(way, three) && self.does(way, operands) {
                        operands.rotate_left(OPERANDS_MAX - way.count);
                        return Some(operands);
                    }
                }
            }
        }
        None
    }

    fn make_earlier(&mut self, way: &Way, one: i16, two: i16) {
        if let Some((_, before)) = way.steps.split_last()
            && way.ends_with_last
        {
            self.question
                .make(&mut self.earlier, way, before, [one, two, 0]);
        }
    }

    /// Whether the right value ends on top. That can be told before the last step is
    /// made, and most operands bring another one.
    fn can_do(&self, way: &Way, last: i16) -> bool {
        let top = self.question.args().last();
        let Some(top) = top.filter(|_| way.ends_with_last) else {
            return true;
        };
        let place = i16::from(self.question.height) - 1 - last;
        let place = usize::try_from(place).ok();
        place.and_then(|place| self.earlier.get(place)) == Some(top)
    }

    fn does(&mut self, way: &Way, operands: [i16; OPERANDS_MAX]) -> bool {
        self.question
            .make(&mut self.names, way, way.steps, operands);
        self.question.is_done(&self.names)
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

/// Whether the last of so many operands is only read in the last step, and that step
/// puts what it names on top.
fn ends_with_last(steps: &[Move], count: usize) -> bool {
    let last = count
        .checked_sub(1)
        .and_then(|last| u8::try_from(last).ok());
    let (Some(last), Some((step, before))) = (last, steps.split_last()) else {
        return false;
    };
    // Every copy raises the top over the place from which all others are counted.
    let mut top = 0;
    for step in before {
        let named = match *step {
            Move::Swap(one, other) => [one, other],
            Move::Copy(from) => {
                top -= 1;
                [from, from]
            }
            Move::Repeat { .. }
            | Move::Drop { .. }
            | Move::Rotate { .. }
            | Move::Reverse { .. } => {
                return false;
            }
        };
        if named.contains(&Amount::Operand(last)) {
            return false;
        }
    }
    match *step {
        Move::Swap(one, other) => {
            let ends = [Amount::Known(top), Amount::Operand(last)];
            [one, other] == ends || [other, one] == ends
        }
        Move::Copy(from) => from == Amount::Operand(last),
        Move::Repeat { .. } | Move::Drop { .. } | Move::Rotate { .. } | Move::Reverse { .. } => {
            false
        }
    }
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

/// The nearest place of a value, if a command reaches it.
fn nearest(slots: &[Value], value: Value) -> Option<u8> {
    let mut near = slots.iter().rev().take(REACH);
    let place = near.position(|slot| *slot == value)?;
    u8::try_from(place).ok()
}

/// Whether the value lies somewhere else too, where it surely stays.
fn stays_below(slots: &[Value], value: Value, nearest: usize, stays: usize) -> bool {
    let below = slots.iter().rev().enumerate().skip(stays);
    let mut below = below.filter(|(depth, _)| *depth != nearest);
    below.any(|(_, slot)| *slot == value)
}

fn gas_of(shifts: &[Shift]) -> usize {
    shifts.iter().map(|shift| shift.gas()).sum()
}

fn first_difference(slots: &[Value], wanted: &[Value]) -> Option<usize> {
    (0..wanted.len()).find(|place| slots.get(*place) != wanted.get(*place))
}

fn copy(depth: usize) -> Result<Shift, TooDeep> {
    match depth {
        0 => Ok(Shift::new(stack::DUP, &[])),
        1 => Ok(Shift::new(stack::OVER, &[])),
        2..=SHORT_MAX => Ok(Shift::new(stack::PUSH, &[depth])),
        16..=PLACE_MAX => Ok(Shift::new(stack::PUSH_LONG, &[depth])),
        _ => Err(TooDeep),
    }
}

/// Moves a value to the top, and those above it one place down. None if it is there
/// already.
fn raise(depth: usize) -> Result<Option<Shift>, TooDeep> {
    Ok(Some(match depth {
        0 => return Ok(None),
        1 => Shift::new(stack::SWAP, &[]),
        2 => Shift::new(stack::ROT, &[]),
        3..=16 => Shift::new(stack::BLKSWAP, &[1, depth]),
        // The old one stays below, needed by nobody.
        _ => copy(depth)?,
    }))
}

/// Exchanges the top with a deeper place.
fn exchange_top(place: usize) -> Result<Shift, TooDeep> {
    match place {
        0..=1 => Ok(Shift::new(stack::SWAP, &[])),
        2..=SHORT_MAX => Ok(Shift::new(stack::XCHG_0I, &[place])),
        16..=PLACE_MAX => Ok(Shift::new(stack::XCHG_0I_LONG, &[place])),
        _ => Err(TooDeep),
    }
}

/// Puts the top value to a deeper place, and what was there is gone.
fn write_over(place: usize) -> Shift {
    match place {
        0 => Shift::new(stack::DROP, &[]),
        1 => Shift::new(stack::NIP, &[]),
        2..=SHORT_MAX => Shift::new(stack::POP, &[place]),
        _ => Shift::new(stack::POP_LONG, &[place]),
    }
}

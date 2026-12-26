//! The way of a run over the IR, by the commands that the machine has run.
//!
//! The machine tells every command it runs, but not why it went there. So all
//! ways that fit are followed at once, each by a cursor, and one is dropped as
//! soon as the next command is not the one that comes on its way:
//!
//! ```text
//! dictuget            a key was found     no key was found
//! throwifnot 201      goes on             is sure to throw: dropped if more comes
//! ldu 16              here
//! ```
//!
//! What the machine does without a command, such as a return at the end of the
//! code or a turn of a loop, takes no step: the cursor goes past it on its own.
//!
//! # Errors
//!
//! An error is told as a step of its own, but not if a command throws it on
//! purpose. So if nothing else fits, a cursor that has just gone past such a
//! command is tried at the handler too.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{Exit, FunctionId, Immediate, Inst, Module, Reason, Value};
use ltvm_asm::{Control, Effect, Op, Origin, Type, control, tuple};

use crate::{
    leg::{Leg, LegId},
    map::Map,
    route::{Route, RouteEnd, Visit, What, block_of, visits},
};

/// Far more ways than fit a real run at once.
const CURSORS_MAX: usize = 64;
/// How far before an instruction the numbers and nulls for it are looked for.
/// They are pushed right before it.
const CONSTANTS_NEAR: usize = 8;

/// These throw by the number on top: if it is not zero, or if it is.
const THROWS_IF: [Op; 5] = [
    control::THROWIF_SHORT,
    control::THROWIF,
    control::THROWARGIF,
    control::THROWANYIF,
    control::THROWARGANYIF,
];
const THROWS_IF_NOT: [Op; 5] = [
    control::THROWIFNOT_SHORT,
    control::THROWIFNOT,
    control::THROWARGIFNOT,
    control::THROWANYIFNOT,
    control::THROWARGANYIFNOT,
];

/// What the machine tells of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It runs the command at this place.
    Command(Origin),
    /// The last command has failed.
    Error,
}

struct Follower<'a> {
    map: &'a Map,
    module: &'a Module,
    /// All that is told by now, each with what came before it.
    events: Vec<Event>,
    frames: Vec<Frame>,
    known: BTreeMap<Frame, FrameId>,
    cursors: Vec<Cursor>,
    step: usize,
}

/// A way that fits all that the machine has told.
#[derive(Clone, Copy)]
struct Cursor {
    at: At,
    /// Where the function goes back to.
    caller: Option<FrameId>,
    /// The last thing on the way here.
    trace: Option<EventId>,
    /// The step from which another way led to the same place.
    doubt: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    Leg(Point),
    /// In the code that finds a method, after so many of its commands. The
    /// method is known if an instruction has called it.
    Dispatcher {
        commands: usize,
        method: Option<FunctionId>,
    },
    /// In code that is not in the module, since this step.
    Foreign {
        then: Option<FunctionId>,
        step: usize,
    },
    /// The run ended with an error.
    Over,
    /// The module does not tell what comes, since this step.
    Lost {
        step: usize,
    },
}

/// A place between two commands.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Point {
    function: FunctionId,
    leg: LegId,
    /// How many commands of the leg were run.
    commands: usize,
}

/// A function that waits for another one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Frame {
    point: Point,
    /// Whether it has not started yet: it goes on where another one ends.
    is_new: bool,
    caller: Option<FrameId>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FrameId(usize);

struct Event {
    what: What,
    step: usize,
    before: Option<EventId>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EventId(usize);

/// What is known of the command that a cursor has just gone past.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// It throws nothing on purpose. The machine tells if it fails.
    GoesOn,
    CanThrow,
    /// It is sure to throw, and the machine does not tell it.
    Throws,
    /// It is sure to fail, and the machine tells it.
    Fails,
}

/// How well a cursor fits the end of the run.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The run can end so.
    Ends,
    /// More commands should come. The gas may be over.
    Stops,
    Unknown,
}

impl<'a> Follower<'a> {
    /// Moves every cursor past the command, and drops those that cannot.
    fn command(&mut self, origin: Origin) {
        let before = core::mem::take(&mut self.cursors);
        let mut next = Vec::new();
        for cursor in &before {
            self.advance(*cursor, origin, &mut next);
        }
        if next.is_empty() {
            for cursor in &before {
                if let Outcome::CanThrow | Outcome::Throws = self.outcome(cursor.at) {
                    let failed = self.fail(*cursor);
                    self.advance(failed, origin, &mut next);
                }
            }
        }
        if next.is_empty() {
            // Nothing fits. The first way is shown as far as it did.
            next.extend(before.first().map(|cursor| self.lose(*cursor)));
        }
        self.cursors = self.merge(next);
    }

    fn error(&mut self) {
        let before = core::mem::take(&mut self.cursors);
        let mut failed = Vec::new();
        for cursor in before {
            failed.push(self.fail(cursor));
        }
        self.cursors = self.merge(failed);
    }

    /// Goes from the cursor to every place where this command is the next one,
    /// and past it.
    fn advance(&mut self, cursor: Cursor, origin: Origin, next: &mut Vec<Cursor>) {
        let mut seen = BTreeSet::new();
        let mut left = vec![cursor];
        while let Some(cursor) = left.pop() {
            if !seen.insert((cursor.at, cursor.caller)) {
                continue;
            }
            match cursor.at {
                At::Over => {}
                At::Lost { .. } => next.push(cursor),
                At::Foreign { .. } if !self.map.knows(origin) => next.push(cursor),
                At::Foreign { then, .. } => {
                    left.extend(then.map(|then| self.start(cursor, then)));
                }
                At::Dispatcher { commands, method } => match self.map.dispatcher().get(commands) {
                    Some(own) if *own == Some(origin) => {
                        let commands = commands + 1;
                        let at = At::Dispatcher { commands, method };
                        next.push(Cursor { at, ..cursor });
                    }
                    Some(_) => {}
                    None => left.extend(self.find_method(cursor, method)),
                },
                At::Leg(point) => {
                    if let Outcome::Throws | Outcome::Fails = self.outcome(cursor.at) {
                        continue;
                    }
                    let commands = self.leg(point).map(|leg| &leg.commands);
                    match commands.and_then(|commands| commands.get(point.commands)) {
                        Some(passed) if self.map.origin(passed) == Some(origin) => {
                            next.push(self.pass(cursor, point));
                        }
                        Some(_) => {}
                        None => left.extend(self.leave(cursor, point)),
                    }
                }
            }
        }
    }

    /// Goes past the next command of the leg, and into the function that it
    /// calls.
    fn pass(&mut self, cursor: Cursor, point: Point) -> Cursor {
        let commands = point.commands + 1;
        let point = Point { commands, ..point };
        let Some(method) = self.last_insts(point).iter().find_map(callee_of) else {
            let at = At::Leg(point);
            return Cursor { at, ..cursor };
        };
        let frame = Frame {
            point,
            is_new: false,
            caller: cursor.caller,
        };
        let at = At::Dispatcher {
            commands: 0,
            method: Some(method),
        };
        let caller = Some(self.frame(frame));
        Cursor {
            at,
            caller,
            ..cursor
        }
    }

    /// All ways out of a leg whose commands are over.
    fn leave(&mut self, cursor: Cursor, point: Point) -> Vec<Cursor> {
        let mut next = match self.exit(point) {
            None
            | Some(
                Exit::Jump(_) | Exit::Branch { .. } | Exit::Repeat { .. } | Exit::Either { .. },
            ) => Vec::new(),
            Some(Exit::Method { .. }) => self.find_method(cursor, None),
            Some(Exit::Return(_) | Exit::ReturnOnly(_)) => return self.back(cursor),
            Some(Exit::Run { then, .. }) => return self.run_code(cursor, *then),
            Some(Exit::Unknown { reason, .. }) if *reason != Reason::EmptyStack => {
                let trace = self.note(cursor, What::Gone);
                let at = At::Lost { step: self.step };
                return vec![Cursor {
                    at,
                    trace,
                    ..cursor
                }];
            }
            Some(
                Exit::ReturnAlt(_) | Exit::Throw { .. } | Exit::Unreachable | Exit::Unknown { .. },
            ) => return Vec::new(),
        };
        let ways = self.leg(point).into_iter().flat_map(|leg| &leg.ways);
        for (way, leg) in ways.enumerate() {
            next.push(Cursor {
                at: At::Leg(Point::start(point.function, *leg)),
                trace: self.note(cursor, What::Way(way)),
                ..cursor
            });
        }
        next
    }

    /// To the function that called this one, if there is one.
    fn back(&mut self, cursor: Cursor) -> Vec<Cursor> {
        let Some(frame) = self.caller(cursor.caller) else {
            return Vec::new();
        };
        let what = if frame.is_new {
            What::Instead(frame.point.function)
        } else {
            What::Return
        };
        vec![Cursor {
            at: At::Leg(frame.point),
            caller: frame.caller,
            trace: self.note(cursor, what),
            ..cursor
        }]
    }

    /// Any function whose code can be a value, a method found through `c3`, or
    /// code that is not here. Then the function `then` goes on.
    fn run_code(&mut self, cursor: Cursor, then: Option<FunctionId>) -> Vec<Cursor> {
        let trace = self.note(cursor, What::Gone);
        let gone = Cursor { trace, ..cursor };
        let step = self.step;
        let at = At::Foreign { then, step };
        let mut next = vec![Cursor { at, ..gone }];
        let after = then.map(|function| {
            self.frame(Frame {
                point: Point::start(function, LegId(0)),
                is_new: true,
                caller: cursor.caller,
            })
        });
        let caller = after.or(cursor.caller);
        let gone = Cursor { caller, ..gone };
        if !self.map.dispatcher().is_empty() {
            let (commands, method) = (0, None);
            let at = At::Dispatcher { commands, method };
            next.push(Cursor { at, ..gone });
        }
        let functions = self.module.draft().functions.iter().enumerate().skip(1);
        for (place, _) in functions.filter(|(_, function)| function.method.is_none()) {
            next.push(self.start(gone, FunctionId(place)));
        }
        next
    }

    /// The method that is called, or if it is not known, every one.
    fn find_method(&mut self, cursor: Cursor, method: Option<FunctionId>) -> Vec<Cursor> {
        if let Some(function) = method {
            let after = self.caller(cursor.caller);
            let after = after.map_or(0, |frame| frame.point.commands);
            let trace = self.note(cursor, What::Call { function, after });
            let at = At::Leg(Point::start(function, LegId(0)));
            return vec![Cursor {
                at,
                trace,
                ..cursor
            }];
        }
        let functions = self.module.draft().functions.iter().enumerate();
        let methods = functions.filter(|(_, function)| function.method.is_some());
        methods
            .map(|(place, _)| self.start(cursor, FunctionId(place)))
            .collect()
    }

    /// To the start of a function that goes on in place of this one.
    fn start(&mut self, cursor: Cursor, function: FunctionId) -> Cursor {
        Cursor {
            at: At::Leg(Point::start(function, LegId(0))),
            trace: self.note(cursor, What::Instead(function)),
            ..cursor
        }
    }

    /// To the nearest handler, here or in those that wait for this function.
    fn fail(&mut self, cursor: Cursor) -> Cursor {
        let (point, caller) = match cursor.at {
            At::Leg(point) => (point, cursor.caller),
            At::Dispatcher { .. } | At::Foreign { .. } => match self.caller(cursor.caller) {
                Some(frame) if !frame.is_new => (frame.point, frame.caller),
                Some(_) | None => {
                    let at = At::Over;
                    return Cursor { at, ..cursor };
                }
            },
            At::Over | At::Lost { .. } => return cursor,
        };
        let (left, handler) = self.find_handler(point, caller);
        let what = What::Fail {
            commands: point.commands,
            left,
            is_caught: handler.is_some(),
        };
        let (at, caller) = match handler {
            Some((point, caller)) => (At::Leg(point), caller),
            None => (At::Over, None),
        };
        Cursor {
            at,
            caller,
            trace: self.note(cursor, what),
            ..cursor
        }
    }

    /// How many functions an error leaves, and where it is caught, if it is.
    fn find_handler(
        &self,
        mut point: Point,
        mut caller: Option<FrameId>,
    ) -> (usize, Option<(Point, Option<FrameId>)>) {
        let mut left = 0;
        loop {
            if let Some(leg) = self.leg(point).and_then(|leg| leg.handler) {
                return (left, Some((Point::start(point.function, leg), caller)));
            }
            // One that has not started yet catches nothing.
            while let Some(frame) = self.caller(caller).filter(|frame| frame.is_new) {
                caller = frame.caller;
            }
            let Some(frame) = self.caller(caller) else {
                return (left, None);
            };
            left += 1;
            (point, caller) = (frame.point, frame.caller);
        }
    }

    fn lose(&mut self, cursor: Cursor) -> Cursor {
        let trace = if let At::Leg(Point { commands, .. }) = cursor.at {
            let what = What::Fail {
                commands,
                left: 0,
                is_caught: false,
            };
            self.note(cursor, what)
        } else {
            cursor.trace
        };
        let at = At::Lost { step: self.step };
        Cursor {
            at,
            trace,
            ..cursor
        }
    }

    /// Leaves one cursor for each place. If two ways have led there, it will
    /// never be known which was the one.
    fn merge(&self, cursors: Vec<Cursor>) -> Vec<Cursor> {
        let mut merged: Vec<Cursor> = Vec::new();
        let mut places = BTreeMap::new();
        for cursor in cursors {
            // It does not matter since when one is lost.
            let at = match cursor.at {
                At::Lost { .. } => At::Lost { step: 0 },
                at @ (At::Leg(_) | At::Dispatcher { .. } | At::Foreign { .. } | At::Over) => at,
            };
            let next = merged.len();
            let place = *places.entry((at, cursor.caller)).or_insert(next);
            if let Some(known) = merged.get_mut(place) {
                self.doubt(known, &cursor);
            } else {
                merged.push(cursor);
            }
        }
        if merged.len() > CURSORS_MAX {
            merged.truncate(CURSORS_MAX);
            for cursor in &mut merged {
                cursor.doubt = Some(cursor.doubt.unwrap_or(self.step));
            }
        }
        merged
    }

    /// Notes that another way fits as well.
    fn doubt(&self, known: &mut Cursor, other: &Cursor) {
        let parted = self.parting(known.trace, other.trace);
        let doubts = [known.doubt, other.doubt, Some(parted)];
        known.doubt = doubts.into_iter().flatten().min();
    }

    /// The step at which two ways went apart.
    fn parting(&self, mut one: Option<EventId>, mut other: Option<EventId>) -> usize {
        let mut step = self.step;
        while one != other {
            let later = if one > other { &mut one } else { &mut other };
            let Some(event) = later.and_then(|id| self.events.get(id.0)) else {
                break;
            };
            step = step.min(event.step);
            *later = event.before;
        }
        step
    }

    fn finish(mut self) -> Route {
        let mut ends = Vec::new();
        for cursor in core::mem::take(&mut self.cursors) {
            ends.push(self.ending(cursor));
        }
        // The sort keeps the order of those that fit equally well.
        ends.sort_by_key(|(fit, _)| *fit);
        let mut ends = ends.into_iter();
        let (fit, mut best) = ends.next().expect("a cursor is lost but never gone");
        for (_, other) in ends.filter(|(other, _)| *other == fit || *other == Fit::Unknown) {
            self.doubt(&mut best, &other);
        }
        let end = match (best.at, best.doubt) {
            (At::Lost { step } | At::Foreign { step, .. }, _) => RouteEnd::Lost { step },
            (_, Some(step)) => RouteEnd::Several { step },
            (_, None) => RouteEnd::Whole,
        };
        let visits = self.visits(&best);
        Route { visits, end }
    }

    /// Goes on from the cursor without a command, to where the run can end.
    fn ending(&mut self, cursor: Cursor) -> (Fit, Cursor) {
        let mut seen = BTreeSet::new();
        let mut left = vec![cursor];
        while let Some(cursor) = left.pop() {
            let At::Leg(point) = cursor.at else {
                continue;
            };
            let is_stopped = matches!(self.outcome(cursor.at), Outcome::Throws | Outcome::Fails);
            if !self.is_over(point) || is_stopped || !seen.insert((point, cursor.caller)) {
                continue;
            }
            let returns = matches!(
                self.exit(point),
                Some(Exit::Return(_) | Exit::ReturnOnly(_) | Exit::ReturnAlt(_))
            );
            if returns && cursor.caller.is_none() {
                let trace = self.note(cursor, What::Return);
                let at = At::Over;
                return (
                    Fit::Ends,
                    Cursor {
                        at,
                        trace,
                        ..cursor
                    },
                );
            }
            left.extend(self.leave(cursor, point));
        }
        let fit = match cursor.at {
            At::Over => Fit::Ends,
            At::Lost { .. } | At::Foreign { .. } => Fit::Unknown,
            At::Dispatcher { .. } => Fit::Stops,
            At::Leg(_) => match self.outcome(cursor.at) {
                Outcome::Throws | Outcome::CanThrow => Fit::Ends,
                Outcome::GoesOn | Outcome::Fails => Fit::Stops,
            },
        };
        (fit, cursor)
    }

    /// What the last command of the leg was sure to do.
    fn outcome(&self, at: At) -> Outcome {
        let At::Leg(point) = at else {
            return Outcome::GoesOn;
        };
        let Some(body) = self.body_until(point) else {
            return Outcome::GoesOn;
        };
        let exit = self.exit(point).filter(|_| self.is_over(point));
        let own = match exit {
            Some(Exit::Throw { .. }) => return Outcome::Throws,
            Some(Exit::Either { inst, .. }) => Some(inst),
            Some(_) | None => None,
        };
        let last = self.last_insts(point).iter().chain(own);
        let mut outcomes = last.map(|inst| outcome_of(inst, body));
        let special = outcomes.rfind(|outcome| *outcome != Outcome::GoesOn);
        special.unwrap_or(Outcome::GoesOn)
    }

    /// Whether every command of the leg was run.
    fn is_over(&self, point: Point) -> bool {
        let leg = self.leg(point);
        leg.is_some_and(|leg| leg.commands.len() == point.commands)
    }

    /// The instructions of the block up to this point.
    fn body_until(&self, point: Point) -> Option<&'a [Inst]> {
        let leg = self.leg(point)?;
        let home = leg.home?;
        let next = leg.commands.get(point.commands);
        let count = home.insts + next.map_or(leg.insts, |next| next.insts);
        let block = block_of(self.module, point.function, home.block)?;
        block.body.get(..count)
    }

    /// What the last command has become.
    fn last_insts(&self, point: Point) -> &'a [Inst] {
        let find = || {
            let leg = self.leg(point)?;
            let last = leg.commands.get(point.commands.checked_sub(1)?)?;
            let body = self.body_until(point)?;
            body.get(leg.home?.insts + last.insts..)
        };
        find().unwrap_or(&[])
    }

    /// The exit of the block, if this leg is the one that comes to it.
    fn exit(&self, point: Point) -> Option<&'a Exit> {
        let leg = self.leg(point).filter(|leg| leg.has_exit)?;
        let block = block_of(self.module, point.function, leg.home?.block)?;
        Some(&block.exit)
    }

    fn leg(&self, point: Point) -> Option<&'a Leg> {
        self.map.leg(point.function, point.leg)
    }

    fn caller(&self, id: Option<FrameId>) -> Option<Frame> {
        self.frames.get(id?.0).copied()
    }

    fn frame(&mut self, frame: Frame) -> FrameId {
        let next = FrameId(self.frames.len());
        let id = *self.known.entry(frame).or_insert(next);
        if id == next {
            self.frames.push(frame);
        }
        id
    }

    /// The trace of the cursor with one thing more.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "only the first cursor has no trace"
    )]
    fn note(&mut self, cursor: Cursor, what: What) -> Option<EventId> {
        let id = EventId(self.events.len());
        self.events.push(Event {
            what,
            step: self.step,
            before: cursor.trace,
        });
        Some(id)
    }

    fn visits(&self, cursor: &Cursor) -> Vec<Visit> {
        let mut events = Vec::new();
        let mut last = cursor.trace;
        while let Some(event) = last.and_then(|id| self.events.get(id.0)) {
            events.push(event.what);
            last = event.before;
        }
        events.reverse();
        let commands = match cursor.at {
            At::Leg(point) => Some(point.commands),
            At::Dispatcher { .. } => {
                let frame = self.caller(cursor.caller);
                frame.map(|frame| frame.point.commands)
            }
            At::Foreign { .. } | At::Over | At::Lost { .. } => None,
        };
        visits(self.map, self.module, &events, commands)
    }
}

impl Point {
    fn start(function: FunctionId, leg: LegId) -> Self {
        Self {
            function,
            leg,
            commands: 0,
        }
    }
}

pub(crate) fn follow(map: &Map, module: &Module, run: &[Step]) -> Route {
    let mut follower = Follower {
        map,
        module,
        events: Vec::new(),
        frames: Vec::new(),
        known: BTreeMap::new(),
        cursors: Vec::new(),
        step: 0,
    };
    let nowhere = Cursor {
        at: At::Over,
        caller: None,
        trace: None,
        doubt: None,
    };
    let entry = follower.start(nowhere, FunctionId(0));
    follower.cursors.push(entry);
    for (place, step) in run.iter().enumerate() {
        follower.step = place;
        match step {
            Step::Command(origin) => follower.command(*origin),
            Step::Error => follower.error(),
        }
    }
    follower.step = run.len();
    follower.finish()
}

/// What the instruction is sure to do with the values that were pushed right
/// before it.
fn outcome_of(inst: &Inst, body: &[Inst]) -> Outcome {
    let near = |value: Value| {
        let mut near = body.iter().rev().take(CONSTANTS_NEAR);
        near.find(|inst| inst.results == [value])
    };
    let throws_if = THROWS_IF.contains(&inst.op);
    if throws_if || THROWS_IF_NOT.contains(&inst.op) {
        let flag = inst.args.last().and_then(|flag| near(*flag));
        return match flag.and_then(Inst::pushed_number) {
            None => Outcome::CanThrow,
            Some(flag) if (flag != 0) == throws_if => Outcome::Throws,
            Some(_) => Outcome::GoesOn,
        };
    }
    let (Effect::Fixed { takes, .. } | Effect::Either { takes, .. }) = inst.op.effect() else {
        return Outcome::GoesOn;
    };
    let is_wrong = |(arg, takes): (&Value, &Type)| {
        takes.and(Type::NULL) == Type::NEVER
            && near(*arg).is_some_and(|inst| inst.op == tuple::PUSHNULL)
    };
    if inst.args.iter().zip(takes).any(is_wrong) {
        Outcome::Fails
    } else {
        Outcome::GoesOn
    }
}

fn callee_of(inst: &Inst) -> Option<FunctionId> {
    match (inst.op.effect(), inst.immediates.as_slice()) {
        (Effect::Control(Control::CallMethod), [Immediate::Function(id)]) => Some(*id),
        (_, _) => None,
    }
}

//! What a run was for the IR: the blocks it went through, one after another.
//!
//! [`follow`](crate::follow) finds the way and tells it as events: a function is
//! called, a way out of a leg is taken, an error leaves two functions. Here they
//! become visits. Legs that were joined make one visit, and those of which
//! nothing is left make none.

use alloc::vec::Vec;

use ltvm::{Block, BlockId, FunctionId, Module};

use crate::{
    leg::{Leg, LegId},
    map::Map,
};

/// The blocks that a run has gone through, in the order in which it came there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub visits: Vec<Visit>,
    pub end: RouteEnd,
}

/// One block that was run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visit {
    pub function: FunctionId,
    pub block: BlockId,
    /// How many of its instructions were run to the end.
    pub insts: usize,
    /// Which of [`Block::ways`] was taken. None if the function came back, went
    /// to another one, or if the run ended here.
    pub way: Option<usize>,
}

/// How far the route is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteEnd {
    /// To the end, and no other one fits.
    Whole,
    /// To the end, but from this step on several fit. The first one is told.
    Several { step: usize },
    /// To this step. Then runs code that is not in the module.
    Lost { step: usize },
}

/// A thing that happens on the way.
#[derive(Clone, Copy)]
pub(crate) enum What {
    /// A function is called, after so many commands of the leg that calls it.
    Call {
        function: FunctionId,
        after: usize,
    },
    /// A function goes on in place of the one that was run.
    Instead(FunctionId),
    Way(usize),
    Return,
    /// The function has left for code that is not known by now.
    Gone,
    /// An error after so many commands of the leg. It leaves so many functions.
    Fail {
        commands: usize,
        left: usize,
        is_caught: bool,
    },
}

struct Visits<'a> {
    map: &'a Map,
    module: &'a Module,
    list: Vec<Visit>,
    /// The functions that are not left yet, the one that runs last.
    open: Vec<Open>,
}

/// A function whose blocks are being visited.
struct Open {
    function: FunctionId,
    leg: LegId,
    /// The visit of the block that the leg is in.
    visit: Option<usize>,
}

impl<'a> Visits<'a> {
    fn add(&mut self, what: What) {
        match what {
            What::Call { function, after } => {
                self.count(after);
                self.enter(function);
            }
            What::Instead(function) => {
                self.count_all();
                self.open.pop();
                self.enter(function);
            }
            What::Way(way) => self.go(way),
            What::Return => {
                self.count_all();
                self.open.pop();
            }
            What::Gone => self.count_all(),
            What::Fail {
                commands,
                left,
                is_caught,
            } => {
                self.count(commands);
                self.open.truncate(self.open.len().saturating_sub(left));
                if is_caught {
                    self.go_to_handler();
                }
            }
        }
    }

    fn enter(&mut self, function: FunctionId) {
        let leg = LegId(0);
        self.open.push(Open {
            function,
            leg,
            visit: None,
        });
        self.arrive(leg);
    }

    /// Comes to a leg of the same function. It may be the rest of a block that is
    /// visited already.
    fn arrive(&mut self, leg: LegId) {
        let Some(open) = self.open.last_mut() else {
            return;
        };
        open.leg = leg;
        let home = self.map.leg(open.function, leg).and_then(|leg| leg.home);
        if let Some(home) = home.filter(|home| home.is_first) {
            open.visit = Some(self.list.len());
            self.list.push(Visit {
                function: open.function,
                block: home.block,
                insts: 0,
                way: None,
            });
        }
    }

    fn go(&mut self, way: usize) {
        let Some(leg) = self.leg() else { return };
        if leg.has_exit {
            self.count_all();
            if let Some(visit) = self.visit() {
                visit.way = Some(way);
            }
        }
        if let Some(next) = leg.ways.get(way) {
            self.arrive(*next);
        }
    }

    fn go_to_handler(&mut self) {
        let Some(leg) = self.leg() else { return };
        let function = self.open.last().map(|open| open.function);
        let block = function.zip(leg.home);
        let block = block.and_then(|(id, home)| block_of(self.module, id, home.block));
        // The way of an error is the last one.
        let way = block.and_then(|block| block.ways().count().checked_sub(1));
        if way.is_some()
            && let Some(visit) = self.visit()
        {
            visit.way = way;
        }
        if let Some(handler) = leg.handler {
            self.arrive(handler);
        }
    }

    /// Sets how many instructions of the block were run, after so many commands of
    /// the leg. The last command has not come to its end.
    fn count(&mut self, commands: usize) {
        let Some(leg) = self.leg() else { return };
        let last = commands.checked_sub(1);
        let last = last.and_then(|last| leg.commands.get(last));
        self.set_count(leg, last.map_or(0, |last| last.insts));
    }

    fn count_all(&mut self) {
        if let Some(leg) = self.leg() {
            self.set_count(leg, leg.insts);
        }
    }

    fn set_count(&mut self, leg: &Leg, insts: usize) {
        if let Some(home) = leg.home
            && let Some(visit) = self.visit()
        {
            visit.insts = home.insts + insts;
        }
    }

    fn leg(&self) -> Option<&'a Leg> {
        let open = self.open.last()?;
        self.map.leg(open.function, open.leg)
    }

    fn visit(&mut self) -> Option<&mut Visit> {
        let visit = self.open.last()?.visit?;
        self.list.get_mut(visit)
    }
}

/// The visits that the events make. `commands` tells how many commands of the
/// last leg were run, if the run has ended in the middle of it.
pub(crate) fn visits(
    map: &Map,
    module: &Module,
    events: &[What],
    commands: Option<usize>,
) -> Vec<Visit> {
    let mut visits = Visits {
        map,
        module,
        list: Vec::new(),
        open: Vec::new(),
    };
    for what in events {
        visits.add(*what);
    }
    if let Some(commands) = commands {
        visits.count(commands);
    }
    visits.list
}

pub(crate) fn block_of(module: &Module, function: FunctionId, block: BlockId) -> Option<&Block> {
    let function = module.draft().functions.get(function.0)?;
    function.blocks.get(block.0)
}

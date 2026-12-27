//! In what order the blocks of a function are reached, and which of them every
//! way to another one goes through.
//!
//! The second is how one tells where a value is known. A value made in `b0` can
//! be read in `b3` if no way leads to `b3` around `b0`:
//!
//! ```text
//! b0 ─> b1 ─> b3       every way to b3 goes through b0, but not through b1
//!  └──> b2 ───┘
//! ```
//!
//! # Errors
//!
//! An error can end a block at any of its instructions. So the handler of a
//! block knows what was there as the block started, and nothing that is made
//! inside. For that every block is two points here, its start and its end:
//!
//! ```text
//! start of b0 ─> end of b0 ─> start of b1
//!           └──> start of the handler
//! ```

use alloc::{vec, vec::Vec};

use crate::block::{Block, BlockId};

/// How the blocks lead to each other, from the first one on. Ways to blocks that
/// are not there are left out.
#[derive(Debug)]
pub struct Flow {
    order: Vec<BlockId>,
    /// The points by their numbers. None if a point is not reached.
    points: Vec<Option<Point>>,
}

/// A point among those that every way goes through. They make a tree: above
/// each point is the last one that all ways to it share.
#[derive(Clone, Copy, Debug)]
struct Point {
    above: Option<usize>,
    /// The place in a walk over the tree that takes a point, then all below it.
    place: usize,
    /// How many points are in its part of the tree, with itself.
    size: usize,
}

/// For each point of the order, the places in it of those that lead there. The lists
/// lie one after another, and each point has the start of its own.
struct Before {
    starts: Vec<usize>,
    list: Vec<usize>,
}

impl Flow {
    #[must_use]
    pub fn new(blocks: &[Block]) -> Self {
        let after = after_points(blocks);
        let order = order_of(&after);
        let above = find_above(&order, &after);
        let points = number(&order, &above);
        let starts = order.iter().filter(|point| is_start(**point));
        Self {
            order: starts.map(|point| block_of(*point)).collect(),
            points,
        }
    }

    /// Every block that is reached, after all that lead to it but for the ways
    /// back in loops.
    #[must_use]
    pub fn order(&self) -> &[BlockId] {
        &self.order
    }

    #[must_use]
    pub fn is_reached(&self, block: BlockId) -> bool {
        self.point(start_of(block)).is_some()
    }

    /// The last other block that every way to this one goes through.
    #[must_use]
    pub fn above(&self, block: BlockId) -> Option<BlockId> {
        let point = self.point(start_of(block))?;
        point.above.map(block_of)
    }

    /// Whether every way to a block goes through the first one. False if the
    /// block is not reached.
    #[must_use]
    pub fn dominates(&self, first: BlockId, block: BlockId) -> bool {
        self.is_above(start_of(first), start_of(block))
    }

    /// Whether every way to a block goes through the first one to its very end,
    /// and so past all that is made there.
    #[must_use]
    pub fn passes(&self, first: BlockId, block: BlockId) -> bool {
        self.is_above(end_of(first), start_of(block))
    }

    fn point(&self, point: usize) -> Option<Point> {
        self.points.get(point).copied().flatten()
    }

    fn is_above(&self, first: usize, point: usize) -> bool {
        let points = self.point(first).zip(self.point(point));
        points.is_some_and(|(first, point)| {
            (first.place..first.place + first.size).contains(&point.place)
        })
    }
}

impl Before {
    fn new(order: &[usize], after: &[[Option<usize>; 2]]) -> Self {
        let mut places = vec![None; after.len()];
        for (place, point) in order.iter().enumerate() {
            if let Some(own) = places.get_mut(*point) {
                *own = Some(place);
            }
        }
        let ways = || {
            let ways = order.iter().enumerate().flat_map(|(place, point)| {
                let targets = after.get(*point).into_iter().flatten().flatten();
                targets.map(move |target| (place, *target))
            });
            ways.filter_map(|(from, target)| Some((from, places.get(target).copied()??)))
        };
        // First how many there are for the point before, then where the next one goes.
        let mut starts = vec![0; order.len() + 2];
        for (_, target) in ways() {
            if let Some(count) = starts.get_mut(target + 2) {
                *count += 1;
            }
        }
        let mut sum = 0;
        for start in &mut starts {
            sum += *start;
            *start = sum;
        }
        let mut list = vec![0; sum];
        for (from, target) in ways() {
            if let Some(next) = starts.get_mut(target + 1)
                && let Some(own) = list.get_mut(*next)
            {
                *own = from;
                *next += 1;
            }
        }
        Self { starts, list }
    }

    fn of(&self, place: usize) -> &[usize] {
        let ends = self.starts.get(place).zip(self.starts.get(place + 1));
        let own = ends.and_then(|(start, end)| self.list.get(*start..*end));
        own.unwrap_or_default()
    }
}

fn start_of(BlockId(block): BlockId) -> usize {
    block.saturating_mul(2)
}

fn end_of(block: BlockId) -> usize {
    start_of(block).saturating_add(1)
}

fn is_start(point: usize) -> bool {
    point.is_multiple_of(2)
}

fn block_of(point: usize) -> BlockId {
    BlockId(point / 2)
}

/// Where each point leads. The way of an error is the last one.
fn after_points(blocks: &[Block]) -> Vec<[Option<usize>; 2]> {
    let is_there = |target: &BlockId| target.0 < blocks.len();
    let mut after = Vec::with_capacity(2 * blocks.len());
    for (place, block) in blocks.iter().enumerate() {
        let handler = block.handler.as_ref().map(|target| target.block);
        let handler = handler.filter(is_there).map(start_of);
        after.push([Some(end_of(BlockId(place))), handler]);
        let exits = block.exit_ways().map(|way| way.target.block);
        let mut exits = exits.filter(is_there).map(start_of);
        after.push([exits.next(), exits.next()]);
    }
    after
}

/// The points that are reached from the first one. A point is done after all it
/// leads to, and the order is that from its end.
fn order_of(after: &[[Option<usize>; 2]]) -> Vec<usize> {
    let mut done = Vec::with_capacity(after.len());
    let mut seen = vec![false; after.len()];
    let mut left = Vec::new();
    if let Some(first) = seen.first_mut() {
        *first = true;
        left.push((0, 0));
    }
    while let Some((point, next)) = left.pop() {
        let Some(target) = after.get(point).and_then(|targets| targets.get(next)) else {
            done.push(point);
            continue;
        };
        left.push((point, next + 1));
        if let Some(target) = *target
            && let Some(is_seen) = seen.get_mut(target)
            && !*is_seen
        {
            *is_seen = true;
            left.push((target, 0));
        }
    }
    done.reverse();
    done
}

/// For each point of the order, the place in it of the last point that all ways
/// share. The first point has itself.
///
/// Goes over the points until nothing changes: what is above two points is found
/// by going up from the one that comes later.
fn find_above(order: &[usize], after: &[[Option<usize>; 2]]) -> Vec<Option<usize>> {
    let before = Before::new(order, after);
    let mut above: Vec<Option<usize>> = vec![None; order.len()];
    if let Some(first) = above.first_mut() {
        *first = Some(0);
    }
    let mut is_changed = true;
    while is_changed {
        is_changed = false;
        for place in 1..order.len() {
            let known = before.of(place).iter().copied();
            let known = known.filter(|from| above.get(*from).is_some_and(Option::is_some));
            let found = known.reduce(|one, other| meet(&above, one, other));
            if let Some(own) = above.get_mut(place)
                && *own != found
            {
                *own = found;
                is_changed = true;
            }
        }
    }
    above
}

fn meet(above: &[Option<usize>], mut one: usize, mut other: usize) -> usize {
    while one != other {
        let later = if one > other { &mut one } else { &mut other };
        let next = above.get(*later).copied().flatten();
        *later = next.expect("the first point is above all");
    }
    one
}

/// Gives every point its place in the tree. A point comes in the order after the
/// one above it, so its size is known when the order is walked from the end, and
/// its place when it is walked from the start.
fn number(order: &[usize], above: &[Option<usize>]) -> Vec<Option<Point>> {
    let above_of = |place: usize| {
        let above = above.get(place).copied().flatten();
        above.filter(|_| place > 0)
    };
    let mut sizes = vec![1; order.len()];
    for place in (0..order.len()).rev() {
        let size = sizes.get(place).copied().unwrap_or(1);
        if let Some(whole) = above_of(place).and_then(|above| sizes.get_mut(above)) {
            *whole += size;
        }
    }
    // Where the next point under each of them goes.
    let mut free = vec![0; order.len()];
    let mut points = vec![None; order.iter().max().map_or(0, |last| last + 1)];
    for (place, (point, size)) in order.iter().zip(sizes).enumerate() {
        let above = above_of(place);
        let next = above.and_then(|above| free.get_mut(above));
        let own = next.map_or(0, |next| {
            let own = *next;
            *next += size;
            own
        });
        if let Some(free) = free.get_mut(place) {
            *free = own + 1;
        }
        if let Some(slot) = points.get_mut(*point) {
            *slot = Some(Point {
                above: above.and_then(|above| order.get(above)).copied(),
                place: own,
                size,
            });
        }
    }
    points
}

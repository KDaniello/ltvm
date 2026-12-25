//! The instructions of TVM, grouped by what they work with.
//!
//! A group helps a reader find an instruction and means nothing to the
//! machine: bytecode carries no groups. An instruction is written once, in
//! its group, and [`all`] gathers the groups.
//!
//! To be found by its code, an instruction also stands in [`SORTED`]. The
//! compiler builds that list, so nothing is sorted when a contract is read.
//!
//! The description of a group tells how to find an instruction in it. The
//! words follow the TON specification. Where the machine disagrees with
//! them, the machine is right.

#[macro_use]
mod ops_macros;

pub mod arithmetic;
pub mod cell;
pub mod context;
pub mod control;
pub mod crypto;
pub mod debug;
pub mod dictionary;
pub mod message;
pub mod stack;
pub mod tuple;

use crate::op::Op;

const GROUPS: &[&[Op]] = &[
    arithmetic::OPS,
    cell::OPS,
    context::OPS,
    control::OPS,
    crypto::OPS,
    debug::OPS,
    dictionary::OPS,
    message::OPS,
    stack::OPS,
    tuple::OPS,
];
const COUNT: usize = count();
/// Every instruction in the order of codes.
static SORTED: [&Op; COUNT] = sorted();

/// Every instruction, group after group.
pub fn all() -> impl Iterator<Item = Op> {
    GROUPS.iter().copied().flatten().copied()
}

/// The instruction that these 24 bits open, by halving the list.
pub(crate) fn find(window: u32) -> Option<Op> {
    let after = SORTED.partition_point(|op| *op.codes().start() <= window);
    let op = **SORTED.get(after.checked_sub(1)?)?;
    op.codes().contains(&window).then_some(op)
}

const fn count() -> usize {
    let mut count = 0;
    let mut groups = GROUPS;
    while let Some((group, after)) = groups.split_first() {
        count += group.len();
        groups = after;
    }
    count
}

/// Puts the instructions one by one before those with greater codes.
#[expect(
    clippy::indexing_slicing,
    reason = "the compiler runs it, so a wrong index does not compile"
)]
const fn sorted() -> [&'static Op; COUNT] {
    let mut ops = [&stack::NOP; COUNT];
    let mut taken = 0;
    let mut groups = GROUPS;
    while let Some((group, after)) = groups.split_first() {
        let mut rest = *group;
        while let Some((op, others)) = rest.split_first() {
            let mut place = taken;
            while place > 0 && *op.codes().start() < *ops[place - 1].codes().start() {
                ops[place] = ops[place - 1];
                place -= 1;
            }
            ops[place] = op;
            taken += 1;
            rest = others;
        }
        groups = after;
    }
    let mut place = 1;
    while place < COUNT {
        let is_apart = *ops[place - 1].codes().end() < *ops[place].codes().start();
        assert!(is_apart, "two instructions share a code");
        place += 1;
    }
    ops
}

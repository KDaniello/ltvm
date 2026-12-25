//! Commands that only rearrange the stack, done on any list.
//!
//! The one who reads code moves names, the one who writes it moves what it
//! wants to have on top. Both do what the table tells.

use alloc::vec::Vec;

use crate::{
    code::Operand,
    effect::{Amount, Move},
};

/// How many values a stack must have for these moves.
#[must_use]
pub fn reach(moves: &[Move], operands: &[Operand]) -> usize {
    let place = |amount: Amount| amount.in_command(operands) + 1;
    let count = |amount: Amount| amount.in_command(operands);
    let reach = moves.iter().map(|step| match *step {
        Move::Swap(one, other) => place(one).max(place(other)),
        Move::Copy(from) | Move::Repeat { place: from, .. } => place(from),
        Move::Drop {
            count: values,
            under,
        }
        | Move::Reverse {
            count: values,
            under,
        } => count(values) + count(under),
        Move::Rotate { lower, upper } => count(lower) + count(upper),
    });
    usize::try_from(reach.max().unwrap_or(0)).unwrap_or(0)
}

/// Makes the moves one by one. The last item is the top, and there are as many
/// as [`reach`] tells.
pub fn shuffle<T: Copy>(stack: &mut Vec<T>, moves: &[Move], operands: &[Operand]) {
    // The table counts places from the old top, and every copy lies above it.
    let mut copies = 0;
    for step in moves {
        let length = i64::try_from(stack.len()).expect("a stack is short");
        let place = |amount: Amount| {
            let place = length - 1 - copies - amount.in_command(operands);
            usize::try_from(place).expect("the stack is as high as it must be")
        };
        match *step {
            Move::Swap(one, other) => stack.swap(place(one), place(other)),
            Move::Copy(from) => {
                stack.extend_from_within(place(from)..=place(from));
                copies += 1;
            }
            Move::Repeat { count, place: from } => {
                let start = place(from);
                for next in start..start + count.count_in(operands) {
                    stack.extend_from_within(next..=next);
                }
            }
            Move::Drop { .. } | Move::Rotate { .. } | Move::Reverse { .. } => {
                move_group(stack, *step, operands);
            }
        }
    }
}

/// A move of several values at once.
fn move_group<T: Copy>(stack: &mut Vec<T>, step: Move, operands: &[Operand]) {
    let (lower, upper) = match step {
        Move::Drop { count, under } | Move::Reverse { count, under } => (count, under),
        Move::Rotate { lower, upper } => (lower, upper),
        Move::Swap(..) | Move::Copy(_) | Move::Repeat { .. } => {
            unreachable!("these take one value at a time")
        }
    };
    let (lower, upper) = (lower.count_in(operands), upper.count_in(operands));
    let start = stack.len() - lower - upper;
    let group = stack.split_at_mut(start).1;
    if let Move::Reverse { .. } = step {
        group.split_at_mut(lower).0.reverse();
    } else {
        group.rotate_left(lower);
    }
    if let Move::Drop { .. } = step {
        stack.truncate(start + upper);
    }
}

//! The stack itself: copying, swapping and dropping values, measuring how
//! many there are.
//!
//! The top of the stack is `s0`, the value under it is `s1`, and so on. If a
//! value is asked for and the stack is too short, the contract fails with exit
//! code 2.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `XCHG`                   | exchanges two values                                |
//! | `XC`, `PU` inside a name | exchanges, copies to the top; read left to right    |
//! | `2` or `3` after a part  | does that part two or three times                   |
//! | `2` in front             | works on pairs of values                            |
//! | `BLK`                    | works on several values in a row                    |
//! | `X` after a whole word   | takes the count or the place from the stack         |
//! | `_0I`, `_1I`, `_IJ`      | the places it exchanges: `s0`, `s1` or any          |
//! | `_LONG`, `_ALT`          | the same work, encoded another way                  |
//!
//! So `XC2PU` exchanges twice and then copies one value to the top.
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | copy                     | `PUSH` `PUSH_LONG` `DUP` `OVER` `2DUP` `2OVER`      |
//! |                          | `TUCK` `PICK` `PUSH2` `PUSH3` `BLKPUSH`             |
//! | drop                     | `DROP` `NIP` `2DROP` `POP` `POP_LONG` `BLKDROP`     |
//! |                          | `BLKDROP2` `DROPX` `ONLYTOPX` `ONLYX`               |
//! | exchange                 | `SWAP` `XCHG_0I` `XCHG_0I_LONG` `XCHG_1I` `XCHG_IJ` |
//! |                          | `XCHGX` `XCHG2` `XCHG3` `XCHG3_ALT`                 |
//! | exchange and copy        | `XCPU` `PUXC` `XC2PU` `XCPUXC` `XCPU2` `PUXC2`      |
//! |                          | `PUXCPU` `PU2XC`                                    |
//! | turn around              | `ROT` `ROTREV` `ROLL` `ROLLREV` `2SWAP` `BLKSWAP`   |
//! |                          | `BLKSWX` `REVERSE` `REVX`                           |
//! | measure                  | `DEPTH` `CHKDEPTH`                                  |
//! | nothing                  | `NOP`                                               |
//!
//! `PICK`, `ROLL` and `ROLLREV` take the place from the stack too, without an
//! `X`. `POP` writes the top value over a deeper one. `ONLYTOPX` keeps the top of
//! the stack, `ONLYX` keeps the bottom.
//!
//! # Several places in one instruction
//!
//! An instruction made of `XC` and `PU` brings the values it names to the top
//! in the order of naming, the last one topmost. `XC` moves a value, and what
//! stood in its new place goes where it was. `PU` copies it.
//!
//! After a copy the others lie one place deeper, but places are still counted
//! from where the top was before it. The top itself is then `s-1`, and after
//! two copies `s-2`.
//!
//! The constants of `2SWAP`, `2DROP`, `2DUP` and `2OVER` are [`SWAP2`],
//! [`DROP2`], [`DUP2`] and [`OVER2`]: a name in Rust cannot open with a digit.

use crate::{
    effect::{
        FIRST, SECOND, THIRD, copy, count, drop, drop_under, repeat, reverse, rotate, s, swap,
    },
    layout::{deeper, number, stack},
};

ops! {
    /// Copies a value to the top. The two nearest have codes of their own,
    /// `DUP` and `OVER`.
    PUSH = 0x2, 4, "push", [stack(4).within(2, 15)],
        [copy(FIRST)];
    /// The same for a place up to 255.
    PUSH_LONG = 0x56, 8, "push_long", [stack(8)],
        [copy(FIRST)];
    /// Copies the top value.
    DUP = 0x20, 8, "dup", [],
        [copy(s(0))];
    /// Copies the second value to the top.
    OVER = 0x21, 8, "over", [],
        [copy(s(1))];
    /// Copies the top two values.
    DUP2 = 0x5C, 8, "2dup", [],
        [copy(s(1)), copy(s(0))];
    /// Copies the third and the fourth value to the top.
    OVER2 = 0x5D, 8, "2over", [],
        [copy(s(3)), copy(s(2))];
    /// Copies the top value under the second one.
    TUCK = 0x66, 8, "tuck", [],
        [swap(s(0), s(1)), copy(s(1))];
    /// Copies a value to the top. Its place is taken from the stack.
    PICK = 0x60, 8, "pick", [];
    /// Copies two values to the top, each from its place before the copying.
    PUSH2 = 0x53, 8, "push2", [stack(4), stack(4)],
        [copy(FIRST), copy(SECOND)];
    /// Copies three values to the top, each from its place before the copying.
    PUSH3 = 0x547, 12, "push3", [stack(4), stack(4), stack(4)],
        [copy(FIRST), copy(SECOND), copy(THIRD)];
    /// Copies the value at one place so many times. Every copy moves the
    /// others down, so the next one is of the value above.
    BLKPUSH = 0x5F, 8, "blkpush", [number(4).within(1, 15), stack(4)],
        [repeat(FIRST, SECOND)];

    /// Drops the top value.
    DROP = 0x30, 8, "drop", [],
        [drop(count(1))];
    /// Drops the second value.
    NIP = 0x31, 8, "nip", [],
        [drop_under(count(1), count(1))];
    /// Drops the top two values.
    DROP2 = 0x5B, 8, "2drop", [],
        [drop(count(2))];
    /// Takes the top value and writes it over another one. The two nearest have
    /// codes of their own, `DROP` and `NIP`.
    POP = 0x3, 4, "pop", [stack(4).within(2, 15)],
        [swap(s(0), FIRST), drop(count(1))];
    /// The same for a place up to 255.
    POP_LONG = 0x57, 8, "pop_long", [stack(8)],
        [swap(s(0), FIRST), drop(count(1))];
    /// Drops so many values from the top.
    BLKDROP = 0x5F0, 12, "blkdrop", [number(4)],
        [drop(FIRST)];
    /// Drops so many values under the top ones, whose number comes second.
    BLKDROP2 = 0x6C, 8, "blkdrop2", [number(4).within(1, 15), number(4)],
        [drop_under(FIRST, SECOND)];
    /// Drops values from the top. Their number is taken from the stack.
    DROPX = 0x65, 8, "dropx", [];
    /// Keeps values at the top. Their number is taken from the stack.
    ONLYTOPX = 0x6A, 8, "onlytopx", [];
    /// Keeps values at the bottom. Their number is taken from the stack.
    ONLYX = 0x6B, 8, "onlyx", [];

    /// Exchanges the top two values.
    SWAP = 0x01, 8, "swap", [],
        [swap(s(0), s(1))];
    /// Exchanges the top value with another one. The nearest has a code of its
    /// own, `SWAP`.
    XCHG_0I = 0x0, 4, "xchg_0i", [stack(4).within(2, 15)],
        [swap(s(0), FIRST)];
    /// The same for a place up to 255.
    XCHG_0I_LONG = 0x11, 8, "xchg_0i_long", [stack(8)],
        [swap(s(0), FIRST)];
    /// Exchanges the second value with a deeper one.
    XCHG_1I = 0x1, 4, "xchg_1i", [stack(4).within(2, 15)],
        [swap(s(1), FIRST)];
    /// Exchanges two values. The first place is neither zero nor below the
    /// second one: other bits are no instruction.
    XCHG_IJ = 0x10, 8, "xchg_ij", [stack(4).within(1, 14), deeper(4)],
        [swap(FIRST, SECOND)];
    /// Exchanges the top value with another one. The place is taken from the
    /// stack.
    XCHGX = 0x67, 8, "xchgx", [];
    /// Exchanges the second value with the first place, then the top one with
    /// the second place.
    XCHG2 = 0x50, 8, "xchg2", [stack(4), stack(4)],
        [swap(s(1), FIRST), swap(s(0), SECOND)];
    /// Exchanges the third value, then the second, then the top one with the
    /// places in the order they are written.
    XCHG3 = 0x4, 4, "xchg3", [stack(4), stack(4), stack(4)],
        [swap(s(2), FIRST), swap(s(1), SECOND), swap(s(0), THIRD)];
    /// The same, encoded longer.
    XCHG3_ALT = 0x540, 12, "xchg3_alt", [stack(4), stack(4), stack(4)],
        [swap(s(2), FIRST), swap(s(1), SECOND), swap(s(0), THIRD)];

    /// Moves the first value to the top, then copies the second one there.
    XCPU = 0x51, 8, "xcpu", [stack(4), stack(4)],
        [swap(s(0), FIRST), copy(SECOND)];
    /// Copies the first value and puts it under the top, then exchanges the
    /// top with the second one.
    PUXC = 0x52, 8, "puxc", [stack(4), stack(4).plus(-1)],
        [copy(FIRST), swap(s(-1), s(0)), swap(s(-1), SECOND)];
    /// Moves two values, then copies the third one to the top.
    XC2PU = 0x541, 12, "xc2pu", [stack(4), stack(4), stack(4)],
        [swap(s(1), FIRST), swap(s(0), SECOND), copy(THIRD)];
    /// Moves a value, copies the second one, then moves the third.
    XCPUXC = 0x542, 12, "xcpuxc", [stack(4), stack(4), stack(4).plus(-1)],
        [swap(s(1), FIRST), copy(SECOND), swap(s(-1), s(0)), swap(s(-1), THIRD)];
    /// Moves a value, then copies two others.
    XCPU2 = 0x543, 12, "xcpu2", [stack(4), stack(4), stack(4)],
        [swap(s(0), FIRST), copy(SECOND), copy(THIRD)];
    /// Copies a value, then moves two others.
    PUXC2 = 0x544, 12, "puxc2", [stack(4), stack(4).plus(-1), stack(4).plus(-1)],
        [copy(FIRST), swap(s(1), s(-1)), swap(s(0), SECOND), swap(s(-1), THIRD)];
    /// Copies a value, moves the second one, then copies the third.
    PUXCPU = 0x545, 12, "puxcpu", [stack(4), stack(4).plus(-1), stack(4).plus(-1)],
        [copy(FIRST), swap(s(-1), s(0)), swap(s(-1), SECOND), copy(THIRD)];
    /// Copies two values, then moves the third one.
    PU2XC = 0x546, 12, "pu2xc", [stack(4), stack(4).plus(-1), stack(4).plus(-2)],
        [copy(FIRST), swap(s(-1), s(0)), copy(SECOND), swap(s(-2), s(-1)), swap(s(-2), THIRD)];

    /// Brings the third value to the top.
    ROT = 0x58, 8, "rot", [],
        [swap(s(1), s(2)), swap(s(0), s(1))];
    /// Puts the top value under the next two.
    ROTREV = 0x59, 8, "rotrev", [],
        [swap(s(0), s(1)), swap(s(1), s(2))];
    /// Brings a value to the top. Its place is taken from the stack.
    ROLL = 0x61, 8, "roll", [];
    /// Puts the top value to a place taken from the stack.
    ROLLREV = 0x62, 8, "rollrev", [];
    /// Exchanges the top pair of values with the pair under it.
    SWAP2 = 0x5A, 8, "2swap", [],
        [swap(s(1), s(3)), swap(s(0), s(2))];
    /// Exchanges the top values with those under them. The number of the lower
    /// ones comes first.
    BLKSWAP = 0x55, 8, "blkswap", [number(4).plus(1), number(4).plus(1)],
        [rotate(FIRST, SECOND)];
    /// The same with both numbers taken from the stack.
    BLKSWX = 0x63, 8, "blkswx", [];
    /// Turns so many values around, under the top ones, whose number comes
    /// second.
    REVERSE = 0x5E, 8, "reverse", [number(4).plus(2), number(4)],
        [reverse(FIRST, SECOND)];
    /// The same with both numbers taken from the stack.
    REVX = 0x64, 8, "revx", [];

    /// Tells how many values there are.
    DEPTH = 0x68, 8, "depth", [];
    /// Fails if there are fewer values than the number on top.
    CHKDEPTH = 0x69, 8, "chkdepth", [];

    /// Does nothing.
    NOP = 0x00, 8, "nop", [],
        [];
}

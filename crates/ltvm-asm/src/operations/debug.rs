//! Help for the author of a contract: printing values and the stack.
//!
//! These instructions cost gas and leave the stack as it was. Those that look at
//! it name places, not values, so they are not kept when the code is lifted.
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | print the stack          | `DUMPSTK` `DUMP`                                    |
//! | print text               | `STRDUMP` `DEBUGSTR`                                |
//! | nothing                  | `DEBUG` `DEBUG_1` `DEBUG_2`                         |
//!
//! `DUMP` prints one value, `STRDUMP` a slice read as text, `DEBUGSTR` a text
//! written into the code.
//!
//! `EXTCALL` stands in the TON specification, but the machine does not know
//! it: its code fails with exit code 6.

use crate::{
    effect::Effect::Moves,
    layout::{Layout::Text, number, stack},
};

ops! {
    /// Prints the whole stack.
    DUMPSTK = 0xFE00, 16, "dumpstk", [],
        does Moves(&[]);
    /// Prints a value by its place.
    DUMP = 0xFE2, 12, "dump", [stack(4)],
        does Moves(&[]);
    /// Prints the slice on top as text, if it has whole bytes.
    STRDUMP = 0xFE14, 16, "strdump", [],
        does Moves(&[]);
    /// Prints a text written into the code, of up to 16 bytes.
    DEBUGSTR = 0xFEF, 12, "debugstr", [Text], () -> ();

    /// Does nothing. The number may be from 1 to 19.
    DEBUG = 0xFE, 8, "debug", [number(8).within(0x01, 0x13)], () -> ();
    /// The same for a number from 21 to 31.
    DEBUG_1 = 0xFE, 8, "debug_1", [number(8).within(0x15, 0x1F)], () -> ();
    /// The same for a number from 48 to 239.
    DEBUG_2 = 0xFE, 8, "debug_2", [number(8).within(0x30, 0xEF)], () -> ();
}

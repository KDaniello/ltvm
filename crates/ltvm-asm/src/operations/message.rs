//! What a contract does to the outside: sending messages, reserving coins,
//! replacing its own code. Taking message addresses apart belongs here too.
//!
//! Nothing is sent at once. An instruction adds an action to the list in
//! register `c5`, and the network carries the list out after the run succeeds.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `Q` at the end           | quiet: answers `0` for a bad address, `-1` if done  |
//! | `X` at the end           | takes extra currencies as well                      |
//! | `STD`, `VAR`             | gives the address as a number, as a slice           |
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | send                     | `SENDRAWMSG` `SENDMSG`                              |
//! | keep coins               | `RAWRESERVE` `RAWRESERVEX`                          |
//! | change own code          | `SETCODE`                                           |
//! | libraries                | `SETLIBCODE` `CHANGELIB`                            |
//! | take an address apart    | `PARSEMSGADDR` `PARSEMSGADDRQ` `REWRITESTDADDR`     |
//! |                          | `REWRITESTDADDRQ` `REWRITEVARADDR`                  |
//! |                          | `REWRITEVARADDRQ`                                   |
//!
//! `SENDMSG` also returns the fee of the message. `SETLIBCODE` takes a library
//! as a cell, `CHANGELIB` names it by its hash.

use crate::{
    touch::{ACTIONS, CONTEXT},
    value::{CELL, DICT, INT, SLICE, TUPLE},
};

ops! {
    /// Sends a message given as a cell. The mode on top tells how.
    SENDRAWMSG = 0xFB00, 16, "sendrawmsg", [], (CELL, INT) -> (), touches ACTIONS => ACTIONS;
    /// Sends a message and returns its fee. With 1024 added to the mode it
    /// only counts the fee.
    SENDMSG = 0xFB08, 16, "sendmsg", [], (CELL, INT) -> (INT),
        touches CONTEXT.or(ACTIONS) => ACTIONS, since 4;

    /// Reserves coins of the balance. The mode on top tells how the amount
    /// under it is counted.
    RAWRESERVE = 0xFB02, 16, "rawreserve", [], (INT, INT) -> (), touches ACTIONS => ACTIONS;
    /// The same with extra currencies: their dictionary or null lies between
    /// the amount and the mode.
    RAWRESERVEX = 0xFB03, 16, "rawreservex", [], (INT, DICT, INT) -> (), touches ACTIONS => ACTIONS;

    /// Replaces the code of the contract. The new code works from the next run.
    SETCODE = 0xFB04, 16, "setcode", [], (CELL) -> (), touches ACTIONS => ACTIONS, is never_failing;

    /// Adds or removes a library, given as a cell. The mode on top tells which.
    SETLIBCODE = 0xFB06, 16, "setlibcode", [], (CELL, INT) -> (), touches ACTIONS => ACTIONS;
    /// The same for a library named by its hash.
    CHANGELIB = 0xFB07, 16, "changelib", [], (INT, INT) -> (), touches ACTIONS => ACTIONS;

    /// Takes an address apart into a tuple: its kind, then its fields.
    PARSEMSGADDR = 0xFA42, 16, "parsemsgaddr", [], (SLICE) -> (TUPLE);
    /// The same, with `-1` over the tuple. A bad address gives only `0`.
    PARSEMSGADDRQ = 0xFA43, 16, "parsemsgaddrq", [], (SLICE) -> (TUPLE) or ();
    /// Splits an address into the workchain and 256 bits as a number.
    REWRITESTDADDR = 0xFA44, 16, "rewritestdaddr", [], (SLICE) -> (INT, INT);
    /// The same, with `-1` over both. A bad address gives only `0`.
    REWRITESTDADDRQ = 0xFA45, 16, "rewritestdaddrq", [], (SLICE) -> (INT, INT) or ();
    /// Splits an address into the workchain and the rest as a slice.
    REWRITEVARADDR = 0xFA46, 16, "rewritevaraddr", [], (SLICE) -> (INT, SLICE);
    /// The same, with `-1` over both. A bad address gives only `0`.
    REWRITEVARADDRQ = 0xFA47, 16, "rewritevaraddrq", [], (SLICE) -> (INT, SLICE) or ();
}

//! What the contract knows about its run: time, balance, network settings,
//! random numbers, gas, global variables and the codepage.
//!
//! Most of it lies in one tuple in register `c7`, and most instructions here
//! read one of its fields.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `INMSG`                  | a field of the message being handled                |
//! | `GETPARAM`               | a field of the tuple, by its number                 |
//! | `CONFIG`                 | a setting of the network                            |
//! | `SIMPLE`                 | counts a fee without its flat part                  |
//! | `VAR`, `X`               | takes the number from the stack                     |
//! | `LONG`, `LONG2`, `_SHORT` | the same work, encoded another way                  |
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | time and block           | `NOW` `BLOCKLT` `LTIME` `PREVBLOCKSINFOTUPLE`       |
//! |                          | `PREVMCBLOCKS` `PREVMCBLOCKS_100` `PREVKEYBLOCK`    |
//! | the contract itself      | `MYADDR` `MYCODE` `BALANCE` `STORAGEFEES`           |
//! |                          | `GETEXTRABALANCE` `DUEPAYMENT` `GETPRECOMPILEDGAS`  |
//! | the incoming message     | `INCOMINGVALUE` `INMSGPARAMS` `INMSGPARAM`          |
//! |                          | `INMSG_BOUNCE` `INMSG_BOUNCED` `INMSG_SRC`          |
//! |                          | `INMSG_FWDFEE` `INMSG_LT` `INMSG_UTIME`             |
//! |                          | `INMSG_ORIGVALUE` `INMSG_VALUE` `INMSG_VALUEEXTRA`  |
//! |                          | `INMSG_STATEINIT`                                   |
//! | network settings         | `CONFIGROOT` `CONFIGDICT` `CONFIGPARAM`             |
//! |                          | `CONFIGOPTPARAM` `UNPACKEDCONFIGTUPLE` `GLOBALID`   |
//! | fees                     | `GETGASFEE` `GETGASFEESIMPLE` `GETSTORAGEFEE`       |
//! |                          | `GETFORWARDFEE` `GETFORWARDFEESIMPLE`               |
//! |                          | `GETORIGINALFWDFEE`                                 |
//! | any field by number      | `GETPARAM` `GETPARAMLONG` `GETPARAMLONG2`           |
//! | random numbers           | `RANDU256` `RAND` `RANDSEED` `SETRAND` `ADDRAND`    |
//! | gas                      | `ACCEPT` `SETGASLIMIT` `GASCONSUMED` `COMMIT`       |
//! | global variables         | `GETGLOB` `GETGLOBVAR` `SETGLOB` `SETGLOBVAR`       |
//! | codepage                 | `SETCP` `SETCP_SHORT` `SETCPX`                      |
//!
//! `INMSG_BOUNCE` tells whether the message asks to come back on a failure,
//! `INMSG_BOUNCED` whether it is itself one that came back. A global variable
//! never written reads as null. The machine knows one codepage, number zero.
//!
//! A description that names a thing says what the instruction pushes.
//! `GETEXTRABALANCE` is not in the specification of TON, but the machine has
//! it.

use crate::{
    layout::number,
    touch::{ACTIONS, CONTEXT, GAS, GLOBALS, NOTHING, RANDOM, STORAGE},
    value::{ANY, CELL, DICT, INT, NULL, SLICE, TUPLE},
};

ops! {
    /// The time of the block, in seconds since 1970.
    NOW = 0xF823, 16, "now", [], () -> (INT), touches CONTEXT => NOTHING;
    /// The logical time at which the block starts.
    BLOCKLT = 0xF824, 16, "blocklt", [], () -> (INT), touches CONTEXT => NOTHING;
    /// The logical time of the transaction.
    LTIME = 0xF825, 16, "ltime", [], () -> (INT), touches CONTEXT => NOTHING;
    /// All that is known of the blocks before this one, as a tuple. Null where
    /// the contract is run outside of the network.
    PREVBLOCKSINFOTUPLE = 0xF82D, 16, "prevblocksinfotuple", [], () -> (TUPLE.or(NULL)),
        touches CONTEXT => NOTHING;
    /// The last 16 blocks of the masterchain, as a tuple.
    PREVMCBLOCKS = 0xF8_3400, 24, "prevmcblocks", [], () -> (TUPLE),
        touches CONTEXT => NOTHING, since 4;
    /// The last key block.
    PREVKEYBLOCK = 0xF8_3401, 24, "prevkeyblock", [], () -> (TUPLE),
        touches CONTEXT => NOTHING, since 4;
    /// The last 16 blocks of the masterchain whose number divides by 100, as a
    /// tuple.
    PREVMCBLOCKS_100 = 0xF8_3402, 24, "prevmcblocks_100", [], () -> (TUPLE),
        touches CONTEXT => NOTHING, since 9;

    /// The address of the contract, as a slice.
    MYADDR = 0xF828, 16, "myaddr", [], () -> (SLICE), touches CONTEXT => NOTHING;
    /// The code of the contract, as a cell.
    MYCODE = 0xF82A, 16, "mycode", [], () -> (CELL), touches CONTEXT => NOTHING;
    /// The balance: a tuple of the coins and a dictionary of extra currencies.
    BALANCE = 0xF827, 16, "balance", [], () -> (TUPLE), touches CONTEXT => NOTHING;
    /// The balance in one extra currency, whose number is taken from the
    /// stack. Zero if there is none.
    GETEXTRABALANCE = 0xF880, 16, "getextrabalance", [], (INT) -> (INT),
        touches CONTEXT => NOTHING, since 10;
    /// What was taken for storage before this run.
    STORAGEFEES = 0xF82C, 16, "storagefees", [], () -> (INT), touches CONTEXT => NOTHING;
    /// What the contract still owes for storage.
    DUEPAYMENT = 0xF82F, 16, "duepayment", [], () -> (INT), touches CONTEXT => NOTHING;
    /// The fixed gas of the contract if the network runs it natively, or null.
    GETPRECOMPILEDGAS = 0xF839, 16, "getprecompiledgas", [], () -> (INT.or(NULL)),
        touches CONTEXT => NOTHING, since 6;

    /// The value of the message: a tuple of the coins and a dictionary of extra
    /// currencies.
    INCOMINGVALUE = 0xF82B, 16, "incomingvalue", [], () -> (TUPLE), touches CONTEXT => NOTHING;
    /// All the fields below, as a tuple.
    INMSGPARAMS = 0xF8_8111, 24, "inmsgparams", [], () -> (TUPLE),
        touches CONTEXT => NOTHING, since 11;
    /// Does the message ask to come back on a failure? `-1` if so, `0` if not.
    INMSG_BOUNCE = 0xF890, 16, "inmsg_bounce", [], () -> (INT),
        touches CONTEXT => NOTHING, since 11;
    /// Is the message itself one that came back? `-1` if so, `0` if not.
    INMSG_BOUNCED = 0xF891, 16, "inmsg_bounced", [], () -> (INT),
        touches CONTEXT => NOTHING, since 11;
    /// The address of the sender, as a slice.
    INMSG_SRC = 0xF892, 16, "inmsg_src", [], () -> (SLICE), touches CONTEXT => NOTHING, since 11;
    /// The fee written in the message.
    INMSG_FWDFEE = 0xF893, 16, "inmsg_fwdfee", [], () -> (INT),
        touches CONTEXT => NOTHING, since 11;
    /// The logical time at which the message was made.
    INMSG_LT = 0xF894, 16, "inmsg_lt", [], () -> (INT), touches CONTEXT => NOTHING, since 11;
    /// The time at which the message was made, in seconds since 1970.
    INMSG_UTIME = 0xF895, 16, "inmsg_utime", [], () -> (INT), touches CONTEXT => NOTHING, since 11;
    /// The coins the message was sent with.
    INMSG_ORIGVALUE = 0xF896, 16, "inmsg_origvalue", [], () -> (INT),
        touches CONTEXT => NOTHING, since 11;
    /// The coins that are left of them after the fee for storage.
    INMSG_VALUE = 0xF897, 16, "inmsg_value", [], () -> (INT), touches CONTEXT => NOTHING, since 11;
    /// The extra currencies of the message: a dictionary or null.
    INMSG_VALUEEXTRA = 0xF898, 16, "inmsg_valueextra", [], () -> (DICT),
        touches CONTEXT => NOTHING, since 11;
    /// The code and the data the message brings for a new contract, or null.
    INMSG_STATEINIT = 0xF899, 16, "inmsg_stateinit", [], () -> (DICT),
        touches CONTEXT => NOTHING, since 11;
    /// A field of the message by its number. Those before 10 have codes of
    /// their own.
    INMSGPARAM = 0xF89, 12, "inmsgparam", [number(4).within(10, 15)], () -> (ANY),
        touches CONTEXT => NOTHING, since 11;

    /// The settings of the network: a dictionary or null.
    CONFIGROOT = 0xF829, 16, "configroot", [], () -> (DICT), touches CONTEXT => NOTHING;
    /// The same, with 32 on top, the length of its keys.
    CONFIGDICT = 0xF830, 16, "configdict", [], () -> (DICT, INT), touches CONTEXT => NOTHING;
    /// By a number, finds a setting and puts `-1` over it, or gives only `0`.
    CONFIGPARAM = 0xF832, 16, "configparam", [], (INT) -> (CELL) or (), touches CONTEXT => NOTHING;
    /// By a number, finds a setting, or gives null.
    CONFIGOPTPARAM = 0xF833, 16, "configoptparam", [], (INT) -> (DICT), touches CONTEXT => NOTHING;
    /// The settings needed most often, already taken apart, as a tuple. Null
    /// where the contract is run outside of the network.
    UNPACKEDCONFIGTUPLE = 0xF82E, 16, "unpackedconfigtuple", [], () -> (TUPLE.or(NULL)),
        touches CONTEXT => NOTHING;
    /// The number of the network.
    GLOBALID = 0xF835, 16, "globalid", [], () -> (INT), touches CONTEXT => NOTHING, since 4;

    /// Counts the price of gas. On top it takes whether this is the
    /// masterchain, and under it the gas. So do all of these.
    GETGASFEE = 0xF836, 16, "getgasfee", [], (INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;
    /// The same without the flat part.
    GETGASFEESIMPLE = 0xF83B, 16, "getgasfeesimple", [], (INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;
    /// Counts the price of storage. Under the flag lie the seconds, the bits
    /// and the cells.
    GETSTORAGEFEE = 0xF837, 16, "getstoragefee", [], (INT, INT, INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;
    /// Counts the price of sending a message. Under the flag lie the bits and
    /// the cells.
    GETFORWARDFEE = 0xF838, 16, "getforwardfee", [], (INT, INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;
    /// The same without the flat part.
    GETFORWARDFEESIMPLE = 0xF83C, 16, "getforwardfeesimple", [], (INT, INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;
    /// Tells the whole price of sending by the part that is written in a
    /// message. That part lies under the flag.
    GETORIGINALFWDFEE = 0xF83A, 16, "getoriginalfwdfee", [], (INT, INT) -> (INT),
        touches CONTEXT => NOTHING, since 6;

    /// A field of the tuple by its number. Those from 3 to 15 have codes of
    /// their own.
    GETPARAM = 0xF82, 12, "getparam", [number(4).within(0, 2)], () -> (ANY),
        touches CONTEXT => NOTHING;
    /// The same for a number up to 16.
    GETPARAMLONG = 0xF881, 16, "getparamlong", [number(8).within(0, 16)], () -> (ANY),
        touches CONTEXT.or(RANDOM) => NOTHING, since 11;
    /// The same for a number from 18 to 254. Number 17 is `INMSGPARAMS`.
    GETPARAMLONG2 = 0xF881, 16, "getparamlong2", [number(8).within(18, 254)], () -> (ANY),
        touches CONTEXT => NOTHING, since 11;

    /// A random number of 256 bits.
    RANDU256 = 0xF810, 16, "randu256", [], () -> (INT), touches RANDOM => RANDOM;
    /// A random number from zero up to the one on top, which itself is never
    /// given.
    RAND = 0xF811, 16, "rand", [], (INT) -> (INT), touches RANDOM => RANDOM;
    /// The seed from which random numbers are made.
    RANDSEED = 0xF826, 16, "randseed", [], () -> (INT), touches RANDOM => NOTHING;
    /// Replaces the seed.
    SETRAND = 0xF814, 16, "setrand", [], (INT) -> (), touches NOTHING => RANDOM;
    /// Mixes a number into the seed.
    ADDRAND = 0xF815, 16, "addrand", [], (INT) -> (), touches RANDOM => RANDOM;

    /// Raises the gas limit to the maximum: the contract agrees to pay.
    ACCEPT = 0xF800, 16, "accept", [], () -> (), touches NOTHING => GAS, is never_failing;
    /// Sets the gas limit, but not above the maximum. If more is already spent,
    /// the run ends.
    SETGASLIMIT = 0xF801, 16, "setgaslimit", [], (INT) -> (), touches GAS => GAS;
    /// How much gas is spent, this instruction included.
    GASCONSUMED = 0xF807, 16, "gasconsumed", [], () -> (INT),
        touches GAS => NOTHING, is never_failing, since 4;
    /// Keeps the storage and the actions made so far even if the run fails
    /// later.
    COMMIT = 0xF80F, 16, "commit", [], () -> (), touches STORAGE.or(ACTIONS) => STORAGE.or(ACTIONS);

    /// Reads a global variable by its number, or gives null.
    GETGLOB = 0x7C2, 11, "getglob", [number(5).within(1, 31)], () -> (ANY),
        touches GLOBALS => NOTHING, is never_failing;
    /// The same. The number is taken from the stack.
    GETGLOBVAR = 0xF840, 16, "getglobvar", [], (INT) -> (ANY),
        touches GLOBALS.or(CONTEXT).or(RANDOM) => NOTHING;
    /// Writes a global variable by its number.
    SETGLOB = 0x7C3, 11, "setglob", [number(5).within(1, 31)], (ANY) -> (),
        touches NOTHING => GLOBALS, is never_failing;
    /// The same. The number is taken from the stack.
    SETGLOBVAR = 0xF860, 16, "setglobvar", [], (ANY, INT) -> (),
        touches NOTHING => GLOBALS.or(CONTEXT).or(RANDOM);

    /// Chooses the codepage, the table by which the code after it is read. Any
    /// but zero fails with exit code 6.
    SETCP = 0xFF, 8, "setcp", [number(8).within(0, 239)], () -> ();
    /// The same for a number below zero, from -15 to -1.
    SETCP_SHORT = 0xFF, 8, "setcp_short", [number(8).within(241, 255).plus(-256)], () -> ();
    /// The same. The number is taken from the stack.
    SETCPX = 0xFFF0, 16, "setcpx", [], (INT) -> ();
}

//! Where the code goes next: calls, jumps, returns, branches, loops, thrown
//! errors and the control registers.
//!
//! A piece of code is a value called a continuation. A call comes back, a jump
//! does not. The registers hold what the machine needs in between:
//!
//! | Register                 | Holds                                               |
//! |--------------------------|-----------------------------------------------------|
//! | `c0`                     | where a return goes                                 |
//! | `c1`                     | where an alternative return goes                    |
//! | `c2`                     | what runs if an error is thrown                     |
//! | `c3`                     | the code that finds a method by its number          |
//! | `c4`, `c5`               | the storage, the actions to do after the run        |
//! | `c7`                     | what the contract knows about its run               |
//!
//! Code can bring its own `c0` along, as `BOOLAND` and `THENRET` make it do.
//! Then it knows where to return, and a call of it is a jump: it does not come
//! back to the caller.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `CALL`, `JMP`, `RET`     | comes back, does not come back, returns             |
//! | `IF`, `IFNOT`            | acts if the top integer is not zero, is zero        |
//! | `REF`                    | the code is in a cell written into this code        |
//! | `ALT`                    | uses `c1` where the plain one uses `c0`             |
//! | `END`                    | takes the rest of this code as the body             |
//! | `BRK`                    | lets `RETALT` leave the loop                        |
//! | `ARGS`                   | passes only the named number of values              |
//! | `VARARGS`, `X`           | takes that number from the stack                    |
//! | `DATA`                   | passes the rest of this code as a slice             |
//! | `CC`                     | passes the rest of this code as a continuation      |
//! | `BIT`                    | tests one bit of a number                           |
//! | `CTR`                    | works on a control register                         |
//! | `MANY`                   | works on several registers at once                  |
//! | `ANY`                    | takes the error code from the stack                 |
//! | `ARG` after `THROW`      | throws a value along with the code                  |
//! | `_1`, `_SHORT`, `_LONG`  | the same work, encoded another way                  |
//!
//! In `JMPX`, `CALLXARGS` and `JMPXARGS` the `X` says that the code itself is
//! taken from the stack.
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | call                     | `EXECUTE` `CALLREF` `CALLXARGS` `CALLXARGS_1`       |
//! |                          | `CALLXVARARGS` `CALLCC` `CALLCCARGS`                |
//! |                          | `CALLCCVARARGS`                                     |
//! | jump                     | `JMPX` `JMPREF` `JMPXARGS` `JMPXVARARGS` `JMPXDATA` |
//! |                          | `JMPREFDATA`                                        |
//! | return                   | `RET` `RETALT` `RETBOOL` `RETARGS` `RETVARARGS`     |
//! |                          | `RETDATA`                                           |
//! | call a method by number  | `CALLDICT` `CALLDICT_LONG` `JMPDICT` `PREPAREDICT`  |
//! | run a machine inside     | `RUNVM` `RUNVMX`                                    |
//! | branch by calling        | `IF` `IFNOT` `IFELSE` `IFREF` `IFNOTREF`            |
//! |                          | `IFREFELSE` `IFELSEREF` `IFREFELSEREF`              |
//! | branch by jumping        | `IFJMP` `IFNOTJMP` `IFJMPREF` `IFNOTJMPREF`         |
//! |                          | `IFBITJMP` `IFNBITJMP` `IFBITJMPREF` `IFNBITJMPREF` |
//! | branch by returning      | `IFRET` `IFNOTRET` `IFRETALT` `IFNOTRETALT`         |
//! | choose a value           | `CONDSEL` `CONDSELCHK`                              |
//! | repeat `n` times         | `REPEAT` `REPEATEND` `REPEATBRK` `REPEATENDBRK`     |
//! | repeat until non-zero    | `UNTIL` `UNTILEND` `UNTILBRK` `UNTILENDBRK`         |
//! | repeat while non-zero    | `WHILE` `WHILEEND` `WHILEBRK` `WHILEENDBRK`         |
//! | repeat forever           | `AGAIN` `AGAINEND` `AGAINBRK` `AGAINENDBRK`         |
//! | throw                    | `THROW` `THROW_SHORT` `THROWARG` `THROWANY`         |
//! |                          | `THROWARGANY`                                       |
//! | throw if not zero        | `THROWIF` `THROWIF_SHORT` `THROWARGIF` `THROWANYIF` |
//! |                          | `THROWARGANYIF`                                     |
//! | throw if zero            | `THROWIFNOT` `THROWIFNOT_SHORT` `THROWARGIFNOT`     |
//! |                          | `THROWANYIFNOT` `THROWARGANYIFNOT`                  |
//! | catch                    | `TRY` `TRYARGS`                                     |
//!
//! After a catch the thrown value and the error code lie on the stack, the
//! code on top.
//!
//! # Continuations and registers
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | make code from a slice   | `BLESS` `BLESSARGS` `BLESSVARARGS`                  |
//! | give it values           | `SETCONTARGS` `SETCONTVARARGS` `SETNUMVARARGS`      |
//! |                          | `RETURNARGS` `RETURNVARARGS`                        |
//! | read and write a register | `PUSHCTR` `PUSHCTRX` `POPCTR` `POPCTRX` `POPSAVE`   |
//! | save a register          | `SAVECTR` `SAVEALTCTR` `SAVEBOTHCTR`                |
//! | set it in a continuation | `SETCONTCTR` `SETCONTCTRX` `SETCONTCTRMANY`         |
//! |                          | `SETCONTCTRMANYX` `SETRETCTR` `SETALTCTR`           |
//! | join two pieces of code  | `BOOLAND` `BOOLOR` `COMPOSBOTH` `THENRET`           |
//! |                          | `THENRETALT` `BOOLEVAL`                             |
//! | do before returning      | `ATEXIT` `ATEXITALT` `SETEXITALT`                   |
//! | change `c0` and `c1`     | `INVERT` `SAMEALT` `SAMEALTSAVE`                    |

use crate::{
    effect::{
        Change, Control, Counts, Cycle, Effect, FIRST, HERE, Joint, Leaving, SECOND, Saving,
        Source, THERE, Way, When, choose, count, cycle, go, save, throw,
    },
    layout::{
        Layout::{CodeRef, Register},
        number,
    },
    value::{ANY, CELL, CONT, INT, SLICE, TUPLE},
};

ops! {
    /// Calls the code on top of the stack.
    EXECUTE = 0xD8, 8, "execute", [],
        does go(When::Always, Way::Call(Source::Stack));
    /// Calls code that lies in a cell of its own.
    CALLREF = 0xDB3C, 16, "callref", [CodeRef],
        does go(When::Always, Way::Call(HERE));
    /// Calls the code on top and gives it only so many values. How many results
    /// it has to give back comes second.
    CALLXARGS_1 = 0xDA, 8, "callxargs_1", [number(4), number(4)],
        does Effect::Control(Control::CallWith(Counts::Known(FIRST, SECOND)));
    /// Calls the code on top and gives it only so many values. It gives back as
    /// many results as it likes.
    CALLXARGS = 0xDB0, 12, "callxargs", [number(4)],
        does Effect::Control(Control::CallWith(Counts::Known(FIRST, count(-1))));
    /// Calls code with both numbers taken from the stack, the number of results
    /// on top. `-1` stands for any number.
    CALLXVARARGS = 0xDB38, 16, "callxvarargs", [],
        does Effect::Control(Control::CallWith(Counts::Stack));
    /// Jumps to the code on top and pushes the rest of this code, so that it
    /// can be called later.
    CALLCC = 0xDB34, 16, "callcc", [];
    /// The same, but gives only so many values. How many the rest of this code
    /// will take comes second, `-1` for any number.
    CALLCCARGS = 0xDB36, 16, "callccargs", [number(4), number(4).least(-1)];
    /// The same with both numbers taken from the stack.
    CALLCCVARARGS = 0xDB3B, 16, "callccvarargs", [];

    /// Jumps to the code on top of the stack.
    JMPX = 0xD9, 8, "jmpx", [],
        does go(When::Always, Way::Jump(Source::Stack));
    /// Jumps to code that lies in a cell of its own.
    JMPREF = 0xDB3D, 16, "jmpref", [CodeRef],
        does go(When::Always, Way::Jump(HERE));
    /// Jumps to the code on top and gives it only so many values.
    JMPXARGS = 0xDB1, 12, "jmpxargs", [number(4)];
    /// The same. How many is taken from the stack, `-1` for all.
    JMPXVARARGS = 0xDB3A, 16, "jmpxvarargs", [];
    /// Jumps to the code on top and pushes the rest of this code as a slice.
    JMPXDATA = 0xDB35, 16, "jmpxdata", [];
    /// Jumps to code in a cell of its own and pushes the rest of this code as a
    /// slice.
    JMPREFDATA = 0xDB3E, 16, "jmprefdata", [CodeRef];

    /// Returns: jumps to `c0`.
    RET = 0xDB30, 16, "ret", [],
        does go(When::Always, Way::Return);
    /// Returns the other way: jumps to `c1`.
    RETALT = 0xDB31, 16, "retalt", [],
        does go(When::Always, Way::ReturnAlt);
    /// Returns to `c0` if the top number is not zero, to `c1` if it is.
    RETBOOL = 0xDB32, 16, "retbool", [],
        does Effect::Control(Control::ReturnEither);
    /// Returns with only so many values.
    RETARGS = 0xDB2, 12, "retargs", [number(4)];
    /// The same. How many is taken from the stack, `-1` for all.
    RETVARARGS = 0xDB39, 16, "retvarargs", [];
    /// Returns and pushes the rest of this code as a slice.
    RETDATA = 0xDB3F, 16, "retdata", [];

    /// Pushes a number up to 255 and calls `c3`, which finds a method by it.
    CALLDICT = 0xF0, 8, "calldict", [number(8)],
        does Effect::Control(Control::CallMethod);
    /// The same for a number up to 16383.
    CALLDICT_LONG = 0x3C4, 10, "calldict_long", [number(14)],
        does Effect::Control(Control::CallMethod);
    /// The same, but jumps to `c3`.
    JMPDICT = 0x3C5, 10, "jmpdict", [number(14)],
        does Effect::Control(Control::JumpMethod);
    /// Pushes the number and `c3`, and goes on.
    PREPAREDICT = 0x3C6, 10, "preparedict", [number(14)],
        does Effect::Control(Control::PushMethod);

    /// Runs code on a machine of its own. The number is a set of flags: what
    /// the code is given and what is taken back.
    RUNVM = 0xDB4, 12, "runvm", [number(12)];
    /// The same. The flags are taken from the stack.
    RUNVMX = 0xDB50, 16, "runvmx", [], since 4;

    /// Calls the code on top if the number under it is not zero.
    IF = 0xDE, 8, "if", [],
        does go(When::NotZero, Way::Call(Source::Stack));
    /// Calls the code on top if the number under it is zero.
    IFNOT = 0xDF, 8, "ifnot", [],
        does go(When::Zero, Way::Call(Source::Stack));
    /// Of two codes calls the lower one if the number under them is not zero,
    /// else the top one.
    IFELSE = 0xE2, 8, "ifelse", [],
        does choose(Source::Stack, Source::Stack);
    /// Calls code in a cell of its own if the top number is not zero.
    IFREF = 0xE300, 16, "ifref", [CodeRef],
        does go(When::NotZero, Way::Call(HERE));
    /// Calls code in a cell of its own if the top number is zero.
    IFNOTREF = 0xE301, 16, "ifnotref", [CodeRef],
        does go(When::Zero, Way::Call(HERE));
    /// Calls code in a cell of its own if the number under the top is not zero,
    /// else the code on top.
    IFREFELSE = 0xE30D, 16, "ifrefelse", [CodeRef],
        does choose(HERE, Source::Stack);
    /// Calls the code on top if the number under it is not zero, else code in a
    /// cell of its own.
    IFELSEREF = 0xE30E, 16, "ifelseref", [CodeRef],
        does choose(Source::Stack, HERE);
    /// Of two codes in cells calls the first one if the top number is not zero,
    /// else the second one.
    IFREFELSEREF = 0xE30F, 16, "ifrefelseref", [CodeRef, CodeRef],
        does choose(HERE, THERE);

    /// Jumps to the code on top if the number under it is not zero.
    IFJMP = 0xE0, 8, "ifjmp", [],
        does go(When::NotZero, Way::Jump(Source::Stack));
    /// Jumps to the code on top if the number under it is zero.
    IFNOTJMP = 0xE1, 8, "ifnotjmp", [],
        does go(When::Zero, Way::Jump(Source::Stack));
    /// Jumps to code in a cell of its own if the top number is not zero.
    IFJMPREF = 0xE302, 16, "ifjmpref", [CodeRef],
        does go(When::NotZero, Way::Jump(HERE));
    /// Jumps to code in a cell of its own if the top number is zero.
    IFNOTJMPREF = 0xE303, 16, "ifnotjmpref", [CodeRef],
        does go(When::Zero, Way::Jump(HERE));
    /// Jumps to the code on top if this bit of the number under it is one. The
    /// lowest bit is zero. The number stays.
    IFBITJMP = 0x71C, 11, "ifbitjmp", [number(5)];
    /// The same if the bit is zero.
    IFNBITJMP = 0x71D, 11, "ifnbitjmp", [number(5)];
    /// Jumps to code in a cell of its own if this bit of the top number is one.
    /// The number stays.
    IFBITJMPREF = 0x71E, 11, "ifbitjmpref", [number(5), CodeRef];
    /// The same if the bit is zero.
    IFNBITJMPREF = 0x71F, 11, "ifnbitjmpref", [number(5), CodeRef];

    /// Returns to `c0` if the top number is not zero.
    IFRET = 0xDC, 8, "ifret", [],
        does go(When::NotZero, Way::Return);
    /// Returns to `c0` if the top number is zero.
    IFNOTRET = 0xDD, 8, "ifnotret", [],
        does go(When::Zero, Way::Return);
    /// Returns to `c1` if the top number is not zero.
    IFRETALT = 0xE308, 16, "ifretalt", [],
        does go(When::NotZero, Way::ReturnAlt);
    /// Returns to `c1` if the top number is zero.
    IFNOTRETALT = 0xE309, 16, "ifnotretalt", [],
        does go(When::Zero, Way::ReturnAlt);

    /// Of the two top values leaves the lower one if the number under them is
    /// not zero, else the top one.
    CONDSEL = 0xE304, 16, "condsel", [], (INT, ANY, ANY) -> (ANY);
    /// The same, but fails with exit code 7 if the values are of different
    /// types.
    CONDSELCHK = 0xE305, 16, "condselchk", [], (INT, ANY, ANY) -> (ANY);

    /// Calls the code on top as many times as the number under it says.
    REPEAT = 0xE4, 8, "repeat", [],
        does cycle(Cycle::Repeat, Source::Stack, Leaving::Plain);
    /// Does the rest of this code as many times as the top number says, then
    /// returns.
    REPEATEND = 0xE5, 8, "repeatend", [],
        does cycle(Cycle::Repeat, Source::Rest, Leaving::Plain);
    /// Calls the code on top until it leaves a number that is not zero.
    UNTIL = 0xE6, 8, "until", [],
        does cycle(Cycle::Until, Source::Stack, Leaving::Plain);
    /// Does the rest of this code until it leaves a number that is not zero,
    /// then returns.
    UNTILEND = 0xE7, 8, "untilend", [],
        does cycle(Cycle::Until, Source::Rest, Leaving::Plain);
    /// Of two codes calls the lower one, and as long as it leaves a number that
    /// is not zero, calls the top one and begins again.
    WHILE = 0xE8, 8, "while", [],
        does cycle(Cycle::While, Source::Stack, Leaving::Plain);
    /// The same, but the rest of this code stands for the top one. Then
    /// returns.
    WHILEEND = 0xE9, 8, "whileend", [],
        does cycle(Cycle::While, Source::Rest, Leaving::Plain);
    /// Calls the code on top without end. Only an error or a jump out of it
    /// stops the loop.
    AGAIN = 0xEA, 8, "again", [],
        does cycle(Cycle::Again, Source::Stack, Leaving::Plain);
    /// Does the rest of this code without end.
    AGAINEND = 0xEB, 8, "againend", [],
        does cycle(Cycle::Again, Source::Rest, Leaving::Plain);
    /// Like `REPEAT`, but `RETALT` leaves the loop.
    REPEATBRK = 0xE314, 16, "repeatbrk", [],
        does cycle(Cycle::Repeat, Source::Stack, Leaving::ByAlt);
    /// Like `REPEATEND`, but `RETALT` leaves the loop.
    REPEATENDBRK = 0xE315, 16, "repeatendbrk", [],
        does cycle(Cycle::Repeat, Source::Rest, Leaving::ByAlt);
    /// Like `UNTIL`, but `RETALT` leaves the loop.
    UNTILBRK = 0xE316, 16, "untilbrk", [],
        does cycle(Cycle::Until, Source::Stack, Leaving::ByAlt);
    /// Like `UNTILEND`, but `RETALT` leaves the loop.
    UNTILENDBRK = 0xE317, 16, "untilendbrk", [],
        does cycle(Cycle::Until, Source::Rest, Leaving::ByAlt);
    /// Like `WHILE`, but `RETALT` leaves the loop.
    WHILEBRK = 0xE318, 16, "whilebrk", [],
        does cycle(Cycle::While, Source::Stack, Leaving::ByAlt);
    /// Like `WHILEEND`, but `RETALT` leaves the loop.
    WHILEENDBRK = 0xE319, 16, "whileendbrk", [],
        does cycle(Cycle::While, Source::Rest, Leaving::ByAlt);
    /// Like `AGAIN`, but `RETALT` leaves the loop.
    AGAINBRK = 0xE31A, 16, "againbrk", [],
        does cycle(Cycle::Again, Source::Stack, Leaving::ByAlt);
    /// Like `AGAINEND`, but `RETALT` leaves the loop.
    AGAINENDBRK = 0xE31B, 16, "againendbrk", [],
        does cycle(Cycle::Again, Source::Rest, Leaving::ByAlt);

    /// Fails with an error code up to 63.
    THROW_SHORT = 0x3C8, 10, "throw_short", [number(6)],
        does throw(0, HERE);
    /// Fails with an error code up to 2047.
    THROW = 0x1E58, 13, "throw", [number(11)],
        does throw(0, HERE);
    /// Fails with an error code and throws the top value along.
    THROWARG = 0x1E59, 13, "throwarg", [number(11)],
        does throw(1, HERE);
    /// Fails with the error code on top.
    THROWANY = 0xF2F0, 16, "throwany", [],
        does throw(1, Source::Stack);
    /// Fails with the error code on top and throws the value under it along.
    THROWARGANY = 0xF2F1, 16, "throwargany", [],
        does throw(2, Source::Stack);
    /// Fails with an error code up to 63 if the top number is not zero.
    THROWIF_SHORT = 0x3C9, 10, "throwif_short", [number(6)], (INT) -> ();
    /// Fails with an error code up to 2047 if the top number is not zero.
    THROWIF = 0x1E5A, 13, "throwif", [number(11)], (INT) -> ();
    /// The same, and throws the value under that number along. If it does not
    /// fail, the value is dropped.
    THROWARGIF = 0x1E5B, 13, "throwargif", [number(11)], (ANY, INT) -> ();
    /// Fails with the error code under the top if the top number is not zero.
    THROWANYIF = 0xF2F2, 16, "throwanyif", [], (INT, INT) -> ();
    /// The same, and throws the value under both along. If it does not fail,
    /// the value is dropped.
    THROWARGANYIF = 0xF2F3, 16, "throwarganyif", [], (ANY, INT, INT) -> ();
    /// Fails with an error code up to 63 if the top number is zero.
    THROWIFNOT_SHORT = 0x3CA, 10, "throwifnot_short", [number(6)], (INT) -> ();
    /// Fails with an error code up to 2047 if the top number is zero.
    THROWIFNOT = 0x1E5C, 13, "throwifnot", [number(11)], (INT) -> ();
    /// The same, and throws the value under that number along. If it does not
    /// fail, the value is dropped.
    THROWARGIFNOT = 0x1E5D, 13, "throwargifnot", [number(11)], (ANY, INT) -> ();
    /// Fails with the error code under the top if the top number is zero.
    THROWANYIFNOT = 0xF2F4, 16, "throwanyifnot", [], (INT, INT) -> ();
    /// The same, and throws the value under both along. If it does not fail,
    /// the value is dropped.
    THROWARGANYIFNOT = 0xF2F5, 16, "throwarganyifnot", [], (ANY, INT, INT) -> ();

    /// Calls the lower of two codes. If it fails, calls the top one with the
    /// thrown value and the error code on its stack.
    TRY = 0xF2FF, 16, "try", [],
        does Effect::Control(Control::Try);
    /// The same, but gives the code only so many values. How many the rest of
    /// this code will take comes second.
    TRYARGS = 0xF3, 8, "tryargs", [number(4), number(4)];

    /// Makes code out of a slice.
    BLESS = 0xED1E, 16, "bless", [], (SLICE) -> (CONT), is never_failing;
    /// The same, and puts so many values from under the slice into it. How many
    /// more it will take when it runs comes second, `-1` for all.
    BLESSARGS = 0xEE, 8, "blessargs", [number(4), number(4).least(-1)];
    /// The same with both numbers taken from the stack.
    BLESSVARARGS = 0xED1F, 16, "blessvarargs", [];
    /// Puts so many values from under the code on top into it. How many more it
    /// will take when it runs comes second, `-1` for all.
    SETCONTARGS = 0xEC, 8, "setcontargs", [number(4), number(4).least(-1)],
        does Effect::Control(Control::Change(Change::Give(Counts::Known(FIRST, SECOND))));
    /// The same with both numbers taken from the stack.
    SETCONTVARARGS = 0xED11, 16, "setcontvarargs", [],
        does Effect::Control(Control::Change(Change::Give(Counts::Stack)));
    /// Sets how many more values the code will take when it runs. The number is
    /// on top, `-1` for all.
    SETNUMVARARGS = 0xED12, 16, "setnumvarargs", [], (CONT, INT) -> (CONT);
    /// Leaves only so many values. The others wait in `c0` and come back after
    /// the return.
    RETURNARGS = 0xED0, 12, "returnargs", [number(4)];
    /// The same. How many is taken from the stack.
    RETURNVARARGS = 0xED10, 16, "returnvarargs", [];

    /// Pushes a register.
    PUSHCTR = 0xED4, 12, "pushctr", [Register],
        does Effect::Control(Control::PushRegister);
    /// The same. The number of the register is taken from the stack.
    PUSHCTRX = 0xEDE0, 16, "pushctrx", [];
    /// Takes a value from the stack into a register.
    POPCTR = 0xED5, 12, "popctr", [Register],
        does Effect::Control(Control::PopRegister);
    /// The same. The number of the register is on top of the value.
    POPCTRX = 0xEDE1, 16, "popctrx", [];
    /// Like `POPCTR`, and the return to `c0` puts the old value back.
    POPSAVE = 0xED9, 12, "popsave", [Register];
    /// Makes the return to `c0` put this register back.
    SAVECTR = 0xEDA, 12, "savectr", [Register],
        does save(Saving::Kept, Saving::Lost);
    /// Makes the return to `c1` put this register back.
    SAVEALTCTR = 0xEDB, 12, "savealtctr", [Register],
        does save(Saving::Lost, Saving::Kept);
    /// Makes both returns put this register back.
    SAVEBOTHCTR = 0xEDC, 12, "savebothctr", [Register],
        does save(Saving::Kept, Saving::Kept);
    /// Makes the code on top begin with a register set to the value under it.
    SETCONTCTR = 0xED6, 12, "setcontctr", [Register],
        does Effect::Control(Control::Change(Change::WriteRegister));
    /// The same. The number of the register lies over the code.
    SETCONTCTRX = 0xEDE2, 16, "setcontctrx", [], (CONT.or(CELL).or(TUPLE), CONT, INT) -> (CONT);
    /// Makes the return to `c0` set a register to the value on top.
    SETRETCTR = 0xED7, 12, "setretctr", [Register];
    /// Makes the return to `c1` set a register to the value on top.
    SETALTCTR = 0xED8, 12, "setaltctr", [Register];
    /// Makes the code on top begin with several registers set to what they hold
    /// now. Bit `i` of the number stands for the register `i`.
    SETCONTCTRMANY = 0xEDE3, 16, "setcontctrmany", [number(8)],
        does Effect::Control(Control::Change(Change::WriteRegisters)), since 9;
    /// The same. The number is taken from the stack.
    SETCONTCTRMANYX = 0xEDE4, 16, "setcontctrmanyx", [], since 9;

    /// Joins two codes: when the lower one returns to `c0`, the top one runs.
    BOOLAND = 0xEDF0, 16, "booland", [],
        does Effect::Control(Control::Change(Change::Join(Joint::Return)));
    /// Joins two codes: when the lower one returns to `c1`, the top one runs.
    BOOLOR = 0xEDF1, 16, "boolor", [],
        does Effect::Control(Control::Change(Change::Join(Joint::ReturnAlt)));
    /// Joins two codes: when the lower one returns either way, the top one
    /// runs.
    COMPOSBOTH = 0xEDF2, 16, "composboth", [],
        does Effect::Control(Control::Change(Change::Join(Joint::Both)));
    /// Makes the code on top return to the present `c0`.
    THENRET = 0xEDF6, 16, "thenret", [];
    /// Makes the code on top return to the present `c1`.
    THENRETALT = 0xEDF7, 16, "thenretalt", [];
    /// Calls the code on top and pushes `-1` if it returns to `c0`, `0` if to
    /// `c1`.
    BOOLEVAL = 0xEDF9, 16, "booleval", [];
    /// Makes the code on top run before the return to `c0`.
    ATEXIT = 0xEDF3, 16, "atexit", [],
        does Effect::Control(Control::AtExit);
    /// Makes the code on top run before the return to `c1`.
    ATEXITALT = 0xEDF4, 16, "atexitalt", [],
        does Effect::Control(Control::AtExitAlt);
    /// Puts the code on top into `c1`. When it is over, it returns the way this
    /// code would.
    SETEXITALT = 0xEDF5, 16, "setexitalt", [],
        does Effect::Control(Control::SetExitAlt);
    /// Exchanges `c0` and `c1`.
    INVERT = 0xEDF8, 16, "invert", [],
        does Effect::Control(Control::ExchangeReturns);
    /// Makes `c1` the same as `c0`.
    SAMEALT = 0xEDFA, 16, "samealt", [],
        does Effect::Control(Control::SameAlt(Saving::Lost));
    /// The same, and the return to `c0` puts the old `c1` back.
    SAMEALTSAVE = 0xEDFB, 16, "samealtsave", [],
        does Effect::Control(Control::SameAlt(Saving::Kept));
}

//! Numbers: constants, sums, products, division, shifts, bit logic and
//! comparison.
//!
//! An integer takes 257 bits, sign included. If a result does not fit, or a
//! number is divided by zero, the contract fails with exit code 4. Truth is
//! `-1` and falsehood is `0`.
//!
//! # How to read a name
//!
//! A long name lists its work from left to right.
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `Q` in front             | quiet: gives `NaN` where the plain one fails        |
//! | `MUL`                    | multiplies before dividing                          |
//! | `LSHIFT` in front        | multiplies by a power of two before dividing        |
//! | `ADD`                    | adds one more number before dividing                |
//! | `DIV`                    | divides and gives the quotient                      |
//! | `RSHIFT`                 | the same, by a power of two                         |
//! | `MOD`, `MODPOW2`         | gives the remainder; `MODPOW2`, by a power of two   |
//! | `DIVMOD`, `RSHIFTMOD`    | gives both the quotient and the remainder           |
//! | `R` or `C`               | rounds to the nearest or up; without them, down     |
//! | `#`                      | the power of two is written in the code             |
//! | `INT` at the end         | the second number is written in the code            |
//! | `_VAR`                   | the shift is taken from the stack                   |
//! | `_4` to `_LONG`, `_ALT`  | the same work, encoded another way                  |
//!
//! So `QMULRSHIFTR` multiplies, divides by a power of two, rounds to the
//! nearest and does not fail.
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | constants                | `PUSHINT_4` `PUSHINT_8` `PUSHINT_16` `PUSHINT_LONG` |
//! |                          | `PUSHPOW2` `PUSHPOW2DEC` `PUSHNEGPOW2` `PUSHNAN`    |
//! | sums and products        | `ADD` `SUB` `SUBR` `MUL` `ADDINT` `MULINT`          |
//! |                          | `INC` `DEC` `NEGATE`                                |
//! | comparison               | `LESS` `LEQ` `EQUAL` `NEQ` `GEQ` `GREATER`          |
//! |                          | `LESSINT` `EQINT` `NEQINT` `GTINT` `CMP` `SGN`      |
//! | checks                   | `ISNAN` `CHKNAN` `FITS` `UFITS` `FITSX` `UFITSX`    |
//! | size in bits             | `BITSIZE` `UBITSIZE`                                |
//! | choice                   | `MIN` `MAX` `MINMAX` `ABS`                          |
//! | bit logic                | `AND` `OR` `XOR` `NOT`                              |
//! | shifts                   | `LSHIFT` `RSHIFT` `LSHIFT_VAR` `RSHIFT_VAR` `POW2`  |
//!
//! Division has a form for each way to round, so `DIV` below stands for
//! `DIV`, `DIVR` and `DIVC`. The letter goes last or before a final `MOD`.
//!
//! | Division                 | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | by a number              | `DIV` `MOD` `DIVMOD` `ADDDIVMOD`                    |
//! | by a power of two        | `RSHIFT` `MODPOW2` `RSHIFTMOD` `ADDRSHIFTMOD`       |
//! | of a product             | `MULDIV` `MULMOD` `MULDIVMOD` `MULADDDIVMOD`        |
//! |                          | `MULRSHIFT` `MULMODPOW2` `MULRSHIFTMOD`             |
//! |                          | `MULADDRSHIFTMOD`                                   |
//! | after a left shift       | `LSHIFTDIV` `LSHIFTMOD` `LSHIFTDIVMOD`              |
//! |                          | `LSHIFTADDDIVMOD`                                   |
//!
//! Every division with a shift has a form with `#`. Everything has a quiet
//! form except the constants, `ISNAN`, `CHKNAN` and the forms with `#`.
//!
//! # How a division is described
//!
//! `From x y z` names the values on the stack, the last one on top. `n` is the
//! number written in the code. If both parts are given, the remainder lies on
//! top.
//!
//! The quotient is rounded, and the remainder is what is then left: `x - q * y`.
//! So `7 / 2` rounded up is 4, and the remainder is -1. A half is rounded to
//! the nearest by going up. The product in the middle may be longer than 257
//! bits, only the result has to fit.
//!
//! A name in Rust cannot hold `#`, so in a constant it is `_N`: `RSHIFT#MOD` is
//! [`RSHIFT_N_MOD`].

use crate::layout::{Layout::Long, number, signed};

ops! {
    /// Pushes a number from -5 to 10.
    PUSHINT_4 = 0x7, 4, "pushint_4", [number(4).least(-5)], 0 -> 1;
    /// Pushes a number of 8 bits, the sign included.
    PUSHINT_8 = 0x80, 8, "pushint_8", [signed(8)], 0 -> 1;
    /// Pushes a number of 16 bits, the sign included.
    PUSHINT_16 = 0x81, 8, "pushint_16", [signed(16)], 0 -> 1;
    /// Pushes a number of up to 259 bits. One that does not fit into 257 fails
    /// with exit code 4.
    PUSHINT_LONG = 0x82, 8, "pushint_long", [Long], 0 -> 1;
    /// Pushes `2^n`, where `n` is from 1 to 255.
    PUSHPOW2 = 0x83, 8, "pushpow2", [number(8).within(0, 254).plus(1)], 0 -> 1;
    /// Pushes `2^n - 1`, where `n` is from 1 to 256.
    PUSHPOW2DEC = 0x84, 8, "pushpow2dec", [number(8).plus(1)], 0 -> 1;
    /// Pushes `-2^n`, where `n` is from 1 to 256.
    PUSHNEGPOW2 = 0x85, 8, "pushnegpow2", [number(8).plus(1)], 0 -> 1;
    /// Pushes `NaN`, which is not a number.
    PUSHNAN = 0x83FF, 16, "pushnan", [], 0 -> 1;

    /// Adds two numbers.
    ADD = 0xA0, 8, "add", [], 2 -> 1;
    /// Subtracts the top number from the one under it.
    SUB = 0xA1, 8, "sub", [], 2 -> 1;
    /// Subtracts from the top number the one under it.
    SUBR = 0xA2, 8, "subr", [], 2 -> 1;
    /// Multiplies two numbers.
    MUL = 0xA8, 8, "mul", [], 2 -> 1;
    /// Adds the number written in it.
    ADDINT = 0xA6, 8, "addint", [signed(8)], 1 -> 1;
    /// Multiplies by the number written in it.
    MULINT = 0xA7, 8, "mulint", [signed(8)], 1 -> 1;
    /// Adds one.
    INC = 0xA4, 8, "inc", [], 1 -> 1;
    /// Subtracts one.
    DEC = 0xA5, 8, "dec", [], 1 -> 1;
    /// Changes the sign.
    NEGATE = 0xA3, 8, "negate", [], 1 -> 1;

    /// Quiet `ADD`.
    QADD = 0xB7A0, 16, "qadd", [], 2 -> 1;
    /// Quiet `SUB`.
    QSUB = 0xB7A1, 16, "qsub", [], 2 -> 1;
    /// Quiet `SUBR`.
    QSUBR = 0xB7A2, 16, "qsubr", [], 2 -> 1;
    /// Quiet `MUL`.
    QMUL = 0xB7A8, 16, "qmul", [], 2 -> 1;
    /// Quiet `ADDINT`.
    QADDINT = 0xB7A6, 16, "qaddint", [signed(8)], 1 -> 1;
    /// Quiet `MULINT`.
    QMULINT = 0xB7A7, 16, "qmulint", [signed(8)], 1 -> 1;
    /// Quiet `INC`.
    QINC = 0xB7A4, 16, "qinc", [], 1 -> 1;
    /// Quiet `DEC`.
    QDEC = 0xB7A5, 16, "qdec", [], 1 -> 1;
    /// Quiet `NEGATE`.
    QNEGATE = 0xB7A3, 16, "qnegate", [], 1 -> 1;

    /// Is the number under the top less than the top? `-1` if so, `0` if not.
    LESS = 0xB9, 8, "less", [], 2 -> 1;
    /// Is the number under the top less than the top or equal? `-1` if so, `0`
    /// if not.
    LEQ = 0xBB, 8, "leq", [], 2 -> 1;
    /// Are the two numbers equal? `-1` if so, `0` if not.
    EQUAL = 0xBA, 8, "equal", [], 2 -> 1;
    /// Are the two numbers different? `-1` if so, `0` if not.
    NEQ = 0xBD, 8, "neq", [], 2 -> 1;
    /// Is the number under the top greater than the top or equal? `-1` if so,
    /// `0` if not.
    GEQ = 0xBE, 8, "geq", [], 2 -> 1;
    /// Is the number under the top greater than the top? `-1` if so, `0` if
    /// not.
    GREATER = 0xBC, 8, "greater", [], 2 -> 1;
    /// Is the number less than the one written here? `-1` if so, `0` if not.
    LESSINT = 0xC1, 8, "lessint", [signed(8)], 1 -> 1;
    /// Is the number equal to the one written here? `-1` if so, `0` if not.
    EQINT = 0xC0, 8, "eqint", [signed(8)], 1 -> 1;
    /// Is the number different from the one written here? `-1` if so, `0` if
    /// not.
    NEQINT = 0xC3, 8, "neqint", [signed(8)], 1 -> 1;
    /// Is the number greater than the one written here? `-1` if so, `0` if not.
    GTINT = 0xC2, 8, "gtint", [signed(8)], 1 -> 1;
    /// Compares the number under the top with the top: `-1` if it is less, `0`
    /// if they are equal, `1` if it is greater.
    CMP = 0xBF, 8, "cmp", [], 2 -> 1;
    /// Tells the sign: `-1`, `0` or `1`.
    SGN = 0xB8, 8, "sgn", [], 1 -> 1;

    /// Quiet `LESS`.
    QLESS = 0xB7B9, 16, "qless", [], 2 -> 1;
    /// Quiet `LEQ`.
    QLEQ = 0xB7BB, 16, "qleq", [], 2 -> 1;
    /// Quiet `EQUAL`.
    QEQUAL = 0xB7BA, 16, "qequal", [], 2 -> 1;
    /// Quiet `NEQ`.
    QNEQ = 0xB7BD, 16, "qneq", [], 2 -> 1;
    /// Quiet `GEQ`.
    QGEQ = 0xB7BE, 16, "qgeq", [], 2 -> 1;
    /// Quiet `GREATER`.
    QGREATER = 0xB7BC, 16, "qgreater", [], 2 -> 1;
    /// Quiet `LESSINT`.
    QLESSINT = 0xB7C1, 16, "qlessint", [signed(8)], 1 -> 1;
    /// Quiet `EQINT`.
    QEQINT = 0xB7C0, 16, "qeqint", [signed(8)], 1 -> 1;
    /// Quiet `NEQINT`.
    QNEQINT = 0xB7C3, 16, "qneqint", [signed(8)], 1 -> 1;
    /// Quiet `GTINT`.
    QGTINT = 0xB7C2, 16, "qgtint", [signed(8)], 1 -> 1;
    /// Quiet `CMP`.
    QCMP = 0xB7BF, 16, "qcmp", [], 2 -> 1;
    /// Quiet `SGN`.
    QSGN = 0xB7B8, 16, "qsgn", [], 1 -> 1;

    /// Is it `NaN`? `-1` if so, `0` if not.
    ISNAN = 0xC4, 8, "isnan", [], 1 -> 1;
    /// Fails with exit code 4 if it is `NaN`, else leaves the number.
    CHKNAN = 0xC5, 8, "chknan", [], 1 -> 1;

    /// Fails with exit code 4 if the number needs more than `n` bits, the sign
    /// included. Else leaves it.
    FITS = 0xB4, 8, "fits", [number(8).plus(1)], 1 -> 1;
    /// Fails with exit code 4 if the number is negative or needs more than `n`
    /// bits. Else leaves it.
    UFITS = 0xB5, 8, "ufits", [number(8).plus(1)], 1 -> 1;
    /// Like `FITS`, with the count of bits taken from the stack.
    FITSX = 0xB600, 16, "fitsx", [], 2 -> 1;
    /// Like `UFITS`, with the count of bits taken from the stack.
    UFITSX = 0xB601, 16, "ufitsx", [], 2 -> 1;

    /// Quiet `FITS`.
    QFITS = 0xB7B4, 16, "qfits", [number(8).plus(1)], 1 -> 1;
    /// Quiet `UFITS`.
    QUFITS = 0xB7B5, 16, "qufits", [number(8).plus(1)], 1 -> 1;
    /// Quiet `FITSX`.
    QFITSX = 0xB7_B600, 24, "qfitsx", [], 2 -> 1;
    /// Quiet `UFITSX`.
    QUFITSX = 0xB7_B601, 24, "qufitsx", [], 2 -> 1;

    /// Tells how many bits a number needs, the sign included. Zero needs none.
    BITSIZE = 0xB602, 16, "bitsize", [], 1 -> 1;
    /// Tells how many bits a number needs without a sign. A negative one fails
    /// with exit code 5.
    UBITSIZE = 0xB603, 16, "ubitsize", [], 1 -> 1;

    /// Quiet `BITSIZE`.
    QBITSIZE = 0xB7_B602, 24, "qbitsize", [], 1 -> 1;
    /// Quiet `UBITSIZE`.
    QUBITSIZE = 0xB7_B603, 24, "qubitsize", [], 1 -> 1;

    /// Leaves the lesser of two numbers.
    MIN = 0xB608, 16, "min", [], 2 -> 1;
    /// Leaves the greater of two numbers.
    MAX = 0xB609, 16, "max", [], 2 -> 1;
    /// Puts two numbers in order, the greater one on top.
    MINMAX = 0xB60A, 16, "minmax", [], 2 -> 2;
    /// Drops the minus.
    ABS = 0xB60B, 16, "abs", [], 1 -> 1;

    /// Quiet `MIN`.
    QMIN = 0xB7_B608, 24, "qmin", [], 2 -> 1;
    /// Quiet `MAX`.
    QMAX = 0xB7_B609, 24, "qmax", [], 2 -> 1;
    /// Quiet `MINMAX`.
    QMINMAX = 0xB7_B60A, 24, "qminmax", [], 2 -> 2;
    /// Quiet `ABS`.
    QABS = 0xB7_B60B, 24, "qabs", [], 1 -> 1;

    /// Leaves the bits that both numbers have.
    AND = 0xB0, 8, "and", [], 2 -> 1;
    /// Joins the bits of both numbers.
    OR = 0xB1, 8, "or", [], 2 -> 1;
    /// Leaves the bits that only one of the numbers has.
    XOR = 0xB2, 8, "xor", [], 2 -> 1;
    /// Turns every bit over.
    NOT = 0xB3, 8, "not", [], 1 -> 1;

    /// Quiet `AND`.
    QAND = 0xB7B0, 16, "qand", [], 2 -> 1;
    /// Quiet `OR`.
    QOR = 0xB7B1, 16, "qor", [], 2 -> 1;
    /// Quiet `XOR`.
    QXOR = 0xB7B2, 16, "qxor", [], 2 -> 1;
    /// Quiet `NOT`.
    QNOT = 0xB7B3, 16, "qnot", [], 1 -> 1;

    /// Multiplies by `2^n`.
    LSHIFT = 0xAA, 8, "lshift", [number(8).plus(1)], 1 -> 1;
    /// The same. The power is taken from the stack, from 0 to 1023.
    LSHIFT_VAR = 0xAC, 8, "lshift_var", [], 2 -> 1;
    /// Divides by `2^n` and rounds down.
    RSHIFT = 0xAB, 8, "rshift", [number(8).plus(1)], 1 -> 1;
    /// The same. The power is taken from the stack, from 0 to 1023.
    RSHIFT_VAR = 0xAD, 8, "rshift_var", [], 2 -> 1;
    /// Like `RSHIFT_VAR`, but the power is from 0 to 256.
    RSHIFT_ALT = 0xA924, 16, "rshift_alt", [], 2 -> 1;
    /// Raises two to a power from 0 to 1023.
    POW2 = 0xAE, 8, "pow2", [], 1 -> 1;

    /// Quiet `LSHIFT`.
    QLSHIFT = 0xB7AA, 16, "qlshift", [number(8).plus(1)], 1 -> 1;
    /// Quiet `LSHIFT_VAR`.
    QLSHIFT_VAR = 0xB7AC, 16, "qlshift_var", [], 2 -> 1;
    /// Quiet `RSHIFT`.
    QRSHIFT = 0xB7AB, 16, "qrshift", [number(8).plus(1)], 1 -> 1;
    /// Quiet `RSHIFT_VAR`.
    QRSHIFT_VAR = 0xB7AD, 16, "qrshift_var", [], 2 -> 1;
    /// Quiet `RSHIFT_ALT`.
    QRSHIFT_ALT = 0xB7_A924, 24, "qrshift_alt", [], 2 -> 1;
    /// Quiet `POW2`.
    QPOW2 = 0xB7AE, 16, "qpow2", [], 1 -> 1;

    /// From `x y`: the quotient of `x / y`, rounded down.
    DIV = 0xA904, 16, "div", [], 2 -> 1;
    /// From `x y`: the quotient of `x / y`, rounded to the nearest.
    DIVR = 0xA905, 16, "divr", [], 2 -> 1;
    /// From `x y`: the quotient of `x / y`, rounded up.
    DIVC = 0xA906, 16, "divc", [], 2 -> 1;
    /// From `x y`: the remainder of `x / y`, rounded down.
    MOD = 0xA908, 16, "mod", [], 2 -> 1;
    /// From `x y`: the remainder of `x / y`, rounded to the nearest.
    MODR = 0xA909, 16, "modr", [], 2 -> 1;
    /// From `x y`: the remainder of `x / y`, rounded up.
    MODC = 0xA90A, 16, "modc", [], 2 -> 1;
    /// From `x y`: the quotient and the remainder of `x / y`, rounded down.
    DIVMOD = 0xA90C, 16, "divmod", [], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x / y`, rounded to the
    /// nearest.
    DIVMODR = 0xA90D, 16, "divmodr", [], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x / y`, rounded up.
    DIVMODC = 0xA90E, 16, "divmodc", [], 2 -> 2;

    /// Quiet `DIV`.
    QDIV = 0xB7_A904, 24, "qdiv", [], 2 -> 1;
    /// Quiet `DIVR`.
    QDIVR = 0xB7_A905, 24, "qdivr", [], 2 -> 1;
    /// Quiet `DIVC`.
    QDIVC = 0xB7_A906, 24, "qdivc", [], 2 -> 1;
    /// Quiet `MOD`.
    QMOD = 0xB7_A908, 24, "qmod", [], 2 -> 1;
    /// Quiet `MODR`.
    QMODR = 0xB7_A909, 24, "qmodr", [], 2 -> 1;
    /// Quiet `MODC`.
    QMODC = 0xB7_A90A, 24, "qmodc", [], 2 -> 1;
    /// Quiet `DIVMOD`.
    QDIVMOD = 0xB7_A90C, 24, "qdivmod", [], 2 -> 2;
    /// Quiet `DIVMODR`.
    QDIVMODR = 0xB7_A90D, 24, "qdivmodr", [], 2 -> 2;
    /// Quiet `DIVMODC`.
    QDIVMODC = 0xB7_A90E, 24, "qdivmodc", [], 2 -> 2;

    /// From `x w z`: the quotient and the remainder of `(x + w) / z`, rounded
    /// down.
    ADDDIVMOD = 0xA900, 16, "adddivmod", [], 3 -> 2, since 4;
    /// From `x w z`: the quotient and the remainder of `(x + w) / z`, rounded
    /// to the nearest.
    ADDDIVMODR = 0xA901, 16, "adddivmodr", [], 3 -> 2, since 4;
    /// From `x w z`: the quotient and the remainder of `(x + w) / z`, rounded
    /// up.
    ADDDIVMODC = 0xA902, 16, "adddivmodc", [], 3 -> 2, since 4;

    /// Quiet `ADDDIVMOD`.
    QADDDIVMOD = 0xB7_A900, 24, "qadddivmod", [], 3 -> 2, since 4;
    /// Quiet `ADDDIVMODR`.
    QADDDIVMODR = 0xB7_A901, 24, "qadddivmodr", [], 3 -> 2, since 4;
    /// Quiet `ADDDIVMODC`.
    QADDDIVMODC = 0xB7_A902, 24, "qadddivmodc", [], 3 -> 2, since 4;

    /// From `x y z`: the quotient of `x * y / z`, rounded down.
    MULDIV = 0xA984, 16, "muldiv", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * y / z`, rounded to the nearest.
    MULDIVR = 0xA985, 16, "muldivr", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * y / z`, rounded up.
    MULDIVC = 0xA986, 16, "muldivc", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / z`, rounded down.
    MULMOD = 0xA988, 16, "mulmod", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / z`, rounded to the nearest.
    MULMODR = 0xA989, 16, "mulmodr", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / z`, rounded up.
    MULMODC = 0xA98A, 16, "mulmodc", [], 3 -> 1;
    /// From `x y z`: the quotient and the remainder of `x * y / z`, rounded
    /// down.
    MULDIVMOD = 0xA98C, 16, "muldivmod", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * y / z`, rounded to
    /// the nearest.
    MULDIVMODR = 0xA98D, 16, "muldivmodr", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * y / z`, rounded up.
    MULDIVMODC = 0xA98E, 16, "muldivmodc", [], 3 -> 2;

    /// Quiet `MULDIV`.
    QMULDIV = 0xB7_A984, 24, "qmuldiv", [], 3 -> 1;
    /// Quiet `MULDIVR`.
    QMULDIVR = 0xB7_A985, 24, "qmuldivr", [], 3 -> 1;
    /// Quiet `MULDIVC`.
    QMULDIVC = 0xB7_A986, 24, "qmuldivc", [], 3 -> 1;
    /// Quiet `MULMOD`.
    QMULMOD = 0xB7_A988, 24, "qmulmod", [], 3 -> 1;
    /// Quiet `MULMODR`.
    QMULMODR = 0xB7_A989, 24, "qmulmodr", [], 3 -> 1;
    /// Quiet `MULMODC`.
    QMULMODC = 0xB7_A98A, 24, "qmulmodc", [], 3 -> 1;
    /// Quiet `MULDIVMOD`.
    QMULDIVMOD = 0xB7_A98C, 24, "qmuldivmod", [], 3 -> 2;
    /// Quiet `MULDIVMODR`.
    QMULDIVMODR = 0xB7_A98D, 24, "qmuldivmodr", [], 3 -> 2;
    /// Quiet `MULDIVMODC`.
    QMULDIVMODC = 0xB7_A98E, 24, "qmuldivmodc", [], 3 -> 2;

    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / z`,
    /// rounded down.
    MULADDDIVMOD = 0xA980, 16, "muladddivmod", [], 4 -> 2, since 4;
    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / z`,
    /// rounded to the nearest.
    MULADDDIVMODR = 0xA981, 16, "muladddivmodr", [], 4 -> 2, since 4;
    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / z`,
    /// rounded up.
    MULADDDIVMODC = 0xA982, 16, "muladddivmodc", [], 4 -> 2, since 4;

    /// Quiet `MULADDDIVMOD`.
    QMULADDDIVMOD = 0xB7_A980, 24, "qmuladddivmod", [], 4 -> 2, since 4;
    /// Quiet `MULADDDIVMODR`.
    QMULADDDIVMODR = 0xB7_A981, 24, "qmuladddivmodr", [], 4 -> 2, since 4;
    /// Quiet `MULADDDIVMODC`.
    QMULADDDIVMODC = 0xB7_A982, 24, "qmuladddivmodc", [], 4 -> 2, since 4;

    /// From `x y`: the quotient of `x / 2^y`, rounded to the nearest.
    RSHIFTR = 0xA925, 16, "rshiftr", [], 2 -> 1;
    /// From `x y`: the quotient of `x / 2^y`, rounded up.
    RSHIFTC = 0xA926, 16, "rshiftc", [], 2 -> 1;
    /// From `x y`: the remainder of `x / 2^y`, rounded down.
    MODPOW2 = 0xA928, 16, "modpow2", [], 2 -> 1;
    /// From `x y`: the remainder of `x / 2^y`, rounded to the nearest.
    MODPOW2R = 0xA929, 16, "modpow2r", [], 2 -> 1;
    /// From `x y`: the remainder of `x / 2^y`, rounded up.
    MODPOW2C = 0xA92A, 16, "modpow2c", [], 2 -> 1;
    /// From `x y`: the quotient and the remainder of `x / 2^y`, rounded down.
    RSHIFTMOD = 0xA92C, 16, "rshiftmod", [], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x / 2^y`, rounded to the
    /// nearest.
    RSHIFTMODR = 0xA92D, 16, "rshiftmodr", [], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x / 2^y`, rounded up.
    RSHIFTMODC = 0xA92E, 16, "rshiftmodc", [], 2 -> 2;

    /// Quiet `RSHIFTR`.
    QRSHIFTR = 0xB7_A925, 24, "qrshiftr", [], 2 -> 1;
    /// Quiet `RSHIFTC`.
    QRSHIFTC = 0xB7_A926, 24, "qrshiftc", [], 2 -> 1;
    /// Quiet `MODPOW2`.
    QMODPOW2 = 0xB7_A928, 24, "qmodpow2", [], 2 -> 1;
    /// Quiet `MODPOW2R`.
    QMODPOW2R = 0xB7_A929, 24, "qmodpow2r", [], 2 -> 1;
    /// Quiet `MODPOW2C`.
    QMODPOW2C = 0xB7_A92A, 24, "qmodpow2c", [], 2 -> 1;
    /// Quiet `RSHIFTMOD`.
    QRSHIFTMOD = 0xB7_A92C, 24, "qrshiftmod", [], 2 -> 2;
    /// Quiet `RSHIFTMODR`.
    QRSHIFTMODR = 0xB7_A92D, 24, "qrshiftmodr", [], 2 -> 2;
    /// Quiet `RSHIFTMODC`.
    QRSHIFTMODC = 0xB7_A92E, 24, "qrshiftmodc", [], 2 -> 2;

    /// From `x w z`: the quotient and the remainder of `(x + w) / 2^z`, rounded
    /// down.
    ADDRSHIFTMOD = 0xA920, 16, "addrshiftmod", [], 3 -> 2, since 4;
    /// From `x w z`: the quotient and the remainder of `(x + w) / 2^z`, rounded
    /// to the nearest.
    ADDRSHIFTMODR = 0xA921, 16, "addrshiftmodr", [], 3 -> 2, since 4;
    /// From `x w z`: the quotient and the remainder of `(x + w) / 2^z`, rounded
    /// up.
    ADDRSHIFTMODC = 0xA922, 16, "addrshiftmodc", [], 3 -> 2, since 4;

    /// Quiet `ADDRSHIFTMOD`.
    QADDRSHIFTMOD = 0xB7_A920, 24, "qaddrshiftmod", [], 3 -> 2, since 4;
    /// Quiet `ADDRSHIFTMODR`.
    QADDRSHIFTMODR = 0xB7_A921, 24, "qaddrshiftmodr", [], 3 -> 2, since 4;
    /// Quiet `ADDRSHIFTMODC`.
    QADDRSHIFTMODC = 0xB7_A922, 24, "qaddrshiftmodc", [], 3 -> 2, since 4;

    /// From `x y z`: the quotient of `x * y / 2^z`, rounded down.
    MULRSHIFT = 0xA9A4, 16, "mulrshift", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * y / 2^z`, rounded to the nearest.
    MULRSHIFTR = 0xA9A5, 16, "mulrshiftr", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * y / 2^z`, rounded up.
    MULRSHIFTC = 0xA9A6, 16, "mulrshiftc", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / 2^z`, rounded down.
    MULMODPOW2 = 0xA9A8, 16, "mulmodpow2", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / 2^z`, rounded to the nearest.
    MULMODPOW2R = 0xA9A9, 16, "mulmodpow2r", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * y / 2^z`, rounded up.
    MULMODPOW2C = 0xA9AA, 16, "mulmodpow2c", [], 3 -> 1;
    /// From `x y z`: the quotient and the remainder of `x * y / 2^z`, rounded
    /// down.
    MULRSHIFTMOD = 0xA9AC, 16, "mulrshiftmod", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * y / 2^z`, rounded
    /// to the nearest.
    MULRSHIFTRMOD = 0xA9AD, 16, "mulrshiftrmod", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * y / 2^z`, rounded
    /// up.
    MULRSHIFTCMOD = 0xA9AE, 16, "mulrshiftcmod", [], 3 -> 2;

    /// Quiet `MULRSHIFT`.
    QMULRSHIFT = 0xB7_A9A4, 24, "qmulrshift", [], 3 -> 1;
    /// Quiet `MULRSHIFTR`.
    QMULRSHIFTR = 0xB7_A9A5, 24, "qmulrshiftr", [], 3 -> 1;
    /// Quiet `MULRSHIFTC`.
    QMULRSHIFTC = 0xB7_A9A6, 24, "qmulrshiftc", [], 3 -> 1;
    /// Quiet `MULMODPOW2`.
    QMULMODPOW2 = 0xB7_A9A8, 24, "qmulmodpow2", [], 3 -> 1;
    /// Quiet `MULMODPOW2R`.
    QMULMODPOW2R = 0xB7_A9A9, 24, "qmulmodpow2r", [], 3 -> 1;
    /// Quiet `MULMODPOW2C`.
    QMULMODPOW2C = 0xB7_A9AA, 24, "qmulmodpow2c", [], 3 -> 1;
    /// Quiet `MULRSHIFTMOD`.
    QMULRSHIFTMOD = 0xB7_A9AC, 24, "qmulrshiftmod", [], 3 -> 2;
    /// Quiet `MULRSHIFTRMOD`.
    QMULRSHIFTRMOD = 0xB7_A9AD, 24, "qmulrshiftrmod", [], 3 -> 2;
    /// Quiet `MULRSHIFTCMOD`.
    QMULRSHIFTCMOD = 0xB7_A9AE, 24, "qmulrshiftcmod", [], 3 -> 2;

    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / 2^z`,
    /// rounded down.
    MULADDRSHIFTMOD = 0xA9A0, 16, "muladdrshiftmod", [], 4 -> 2, since 4;
    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / 2^z`,
    /// rounded to the nearest.
    MULADDRSHIFTRMOD = 0xA9A1, 16, "muladdrshiftrmod", [], 4 -> 2, since 4;
    /// From `x y w z`: the quotient and the remainder of `(x * y + w) / 2^z`,
    /// rounded up.
    MULADDRSHIFTCMOD = 0xA9A2, 16, "muladdrshiftcmod", [], 4 -> 2, since 4;

    /// Quiet `MULADDRSHIFTMOD`.
    QMULADDRSHIFTMOD = 0xB7_A9A0, 24, "qmuladdrshiftmod", [], 4 -> 2, since 4;
    /// Quiet `MULADDRSHIFTRMOD`.
    QMULADDRSHIFTRMOD = 0xB7_A9A1, 24, "qmuladdrshiftrmod", [], 4 -> 2, since 4;
    /// Quiet `MULADDRSHIFTCMOD`.
    QMULADDRSHIFTCMOD = 0xB7_A9A2, 24, "qmuladdrshiftcmod", [], 4 -> 2, since 4;

    /// From `x y z`: the quotient of `x * 2^z / y`, rounded down.
    LSHIFTDIV = 0xA9C4, 16, "lshiftdiv", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * 2^z / y`, rounded to the nearest.
    LSHIFTDIVR = 0xA9C5, 16, "lshiftdivr", [], 3 -> 1;
    /// From `x y z`: the quotient of `x * 2^z / y`, rounded up.
    LSHIFTDIVC = 0xA9C6, 16, "lshiftdivc", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * 2^z / y`, rounded down.
    LSHIFTMOD = 0xA9C8, 16, "lshiftmod", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * 2^z / y`, rounded to the nearest.
    LSHIFTMODR = 0xA9C9, 16, "lshiftmodr", [], 3 -> 1;
    /// From `x y z`: the remainder of `x * 2^z / y`, rounded up.
    LSHIFTMODC = 0xA9CA, 16, "lshiftmodc", [], 3 -> 1;
    /// From `x y z`: the quotient and the remainder of `x * 2^z / y`, rounded
    /// down.
    LSHIFTDIVMOD = 0xA9CC, 16, "lshiftdivmod", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * 2^z / y`, rounded
    /// to the nearest.
    LSHIFTDIVMODR = 0xA9CD, 16, "lshiftdivmodr", [], 3 -> 2;
    /// From `x y z`: the quotient and the remainder of `x * 2^z / y`, rounded
    /// up.
    LSHIFTDIVMODC = 0xA9CE, 16, "lshiftdivmodc", [], 3 -> 2;

    /// Quiet `LSHIFTDIV`.
    QLSHIFTDIV = 0xB7_A9C4, 24, "qlshiftdiv", [], 3 -> 1;
    /// Quiet `LSHIFTDIVR`.
    QLSHIFTDIVR = 0xB7_A9C5, 24, "qlshiftdivr", [], 3 -> 1;
    /// Quiet `LSHIFTDIVC`.
    QLSHIFTDIVC = 0xB7_A9C6, 24, "qlshiftdivc", [], 3 -> 1;
    /// Quiet `LSHIFTMOD`.
    QLSHIFTMOD = 0xB7_A9C8, 24, "qlshiftmod", [], 3 -> 1;
    /// Quiet `LSHIFTMODR`.
    QLSHIFTMODR = 0xB7_A9C9, 24, "qlshiftmodr", [], 3 -> 1;
    /// Quiet `LSHIFTMODC`.
    QLSHIFTMODC = 0xB7_A9CA, 24, "qlshiftmodc", [], 3 -> 1;
    /// Quiet `LSHIFTDIVMOD`.
    QLSHIFTDIVMOD = 0xB7_A9CC, 24, "qlshiftdivmod", [], 3 -> 2;
    /// Quiet `LSHIFTDIVMODR`.
    QLSHIFTDIVMODR = 0xB7_A9CD, 24, "qlshiftdivmodr", [], 3 -> 2;
    /// Quiet `LSHIFTDIVMODC`.
    QLSHIFTDIVMODC = 0xB7_A9CE, 24, "qlshiftdivmodc", [], 3 -> 2;

    /// From `x w y z`: the quotient and the remainder of `(x * 2^z + w) / y`,
    /// rounded down.
    LSHIFTADDDIVMOD = 0xA9C0, 16, "lshiftadddivmod", [], 4 -> 2, since 4;
    /// From `x w y z`: the quotient and the remainder of `(x * 2^z + w) / y`,
    /// rounded to the nearest.
    LSHIFTADDDIVMODR = 0xA9C1, 16, "lshiftadddivmodr", [], 4 -> 2, since 4;
    /// From `x w y z`: the quotient and the remainder of `(x * 2^z + w) / y`,
    /// rounded up.
    LSHIFTADDDIVMODC = 0xA9C2, 16, "lshiftadddivmodc", [], 4 -> 2, since 4;

    /// Quiet `LSHIFTADDDIVMOD`.
    QLSHIFTADDDIVMOD = 0xB7_A9C0, 24, "qlshiftadddivmod", [], 4 -> 2, since 4;
    /// Quiet `LSHIFTADDDIVMODR`.
    QLSHIFTADDDIVMODR = 0xB7_A9C1, 24, "qlshiftadddivmodr", [], 4 -> 2, since 4;
    /// Quiet `LSHIFTADDDIVMODC`.
    QLSHIFTADDDIVMODC = 0xB7_A9C2, 24, "qlshiftadddivmodc", [], 4 -> 2, since 4;

    /// From `x`: the quotient of `x / 2^n`, rounded down.
    RSHIFT_N = 0xA934, 16, "rshift#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the quotient of `x / 2^n`, rounded to the nearest.
    RSHIFTR_N = 0xA935, 16, "rshiftr#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the quotient of `x / 2^n`, rounded up.
    RSHIFTC_N = 0xA936, 16, "rshiftc#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the remainder of `x / 2^n`, rounded down.
    MODPOW2_N = 0xA938, 16, "modpow2#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the remainder of `x / 2^n`, rounded to the nearest.
    MODPOW2R_N = 0xA939, 16, "modpow2r#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the remainder of `x / 2^n`, rounded up.
    MODPOW2C_N = 0xA93A, 16, "modpow2c#", [number(8).plus(1)], 1 -> 1;
    /// From `x`: the quotient and the remainder of `x / 2^n`, rounded down.
    RSHIFT_N_MOD = 0xA93C, 16, "rshift#mod", [number(8).plus(1)], 1 -> 2;
    /// From `x`: the quotient and the remainder of `x / 2^n`, rounded to the
    /// nearest.
    RSHIFTR_N_MOD = 0xA93D, 16, "rshiftr#mod", [number(8).plus(1)], 1 -> 2;
    /// From `x`: the quotient and the remainder of `x / 2^n`, rounded up.
    RSHIFTC_N_MOD = 0xA93E, 16, "rshiftc#mod", [number(8).plus(1)], 1 -> 2;

    /// From `x w`: the quotient and the remainder of `(x + w) / 2^n`, rounded
    /// down.
    ADDRSHIFT_N_MOD = 0xA930, 16, "addrshift#mod", [number(8).plus(1)], 2 -> 2, since 4;
    /// From `x w`: the quotient and the remainder of `(x + w) / 2^n`, rounded
    /// to the nearest.
    ADDRSHIFTR_N_MOD = 0xA931, 16, "addrshiftr#mod", [number(8).plus(1)], 2 -> 2, since 4;
    /// From `x w`: the quotient and the remainder of `(x + w) / 2^n`, rounded
    /// up.
    ADDRSHIFTC_N_MOD = 0xA932, 16, "addrshiftc#mod", [number(8).plus(1)], 2 -> 2, since 4;

    /// From `x y`: the quotient of `x * y / 2^n`, rounded down.
    MULRSHIFT_N = 0xA9B4, 16, "mulrshift#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient of `x * y / 2^n`, rounded to the nearest.
    MULRSHIFTR_N = 0xA9B5, 16, "mulrshiftr#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient of `x * y / 2^n`, rounded up.
    MULRSHIFTC_N = 0xA9B6, 16, "mulrshiftc#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * y / 2^n`, rounded down.
    MULMODPOW2_N = 0xA9B8, 16, "mulmodpow2#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * y / 2^n`, rounded to the nearest.
    MULMODPOW2R_N = 0xA9B9, 16, "mulmodpow2r#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * y / 2^n`, rounded up.
    MULMODPOW2C_N = 0xA9BA, 16, "mulmodpow2c#", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient and the remainder of `x * y / 2^n`, rounded
    /// down.
    MULRSHIFT_N_MOD = 0xA9BC, 16, "mulrshift#mod", [number(8).plus(1)], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x * y / 2^n`, rounded to
    /// the nearest.
    MULRSHIFTR_N_MOD = 0xA9BD, 16, "mulrshiftr#mod", [number(8).plus(1)], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x * y / 2^n`, rounded up.
    MULRSHIFTC_N_MOD = 0xA9BE, 16, "mulrshiftc#mod", [number(8).plus(1)], 2 -> 2;

    /// From `x y w`: the quotient and the remainder of `(x * y + w) / 2^n`,
    /// rounded down.
    MULADDRSHIFT_N_MOD = 0xA9B0, 16, "muladdrshift#mod", [number(8).plus(1)], 3 -> 2, since 4;
    /// From `x y w`: the quotient and the remainder of `(x * y + w) / 2^n`,
    /// rounded to the nearest.
    MULADDRSHIFTR_N_MOD = 0xA9B1, 16, "muladdrshiftr#mod", [number(8).plus(1)], 3 -> 2, since 4;
    /// From `x y w`: the quotient and the remainder of `(x * y + w) / 2^n`,
    /// rounded up.
    MULADDRSHIFTC_N_MOD = 0xA9B2, 16, "muladdrshiftc#mod", [number(8).plus(1)], 3 -> 2, since 4;

    /// From `x y`: the quotient of `x * 2^n / y`, rounded down.
    LSHIFT_N_DIV = 0xA9D4, 16, "lshift#div", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient of `x * 2^n / y`, rounded to the nearest.
    LSHIFT_N_DIVR = 0xA9D5, 16, "lshift#divr", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient of `x * 2^n / y`, rounded up.
    LSHIFT_N_DIVC = 0xA9D6, 16, "lshift#divc", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * 2^n / y`, rounded down.
    LSHIFT_N_MOD = 0xA9D8, 16, "lshift#mod", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * 2^n / y`, rounded to the nearest.
    LSHIFT_N_MODR = 0xA9D9, 16, "lshift#modr", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the remainder of `x * 2^n / y`, rounded up.
    LSHIFT_N_MODC = 0xA9DA, 16, "lshift#modc", [number(8).plus(1)], 2 -> 1;
    /// From `x y`: the quotient and the remainder of `x * 2^n / y`, rounded
    /// down.
    LSHIFT_N_DIVMOD = 0xA9DC, 16, "lshift#divmod", [number(8).plus(1)], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x * 2^n / y`, rounded to
    /// the nearest.
    LSHIFT_N_DIVMODR = 0xA9DD, 16, "lshift#divmodr", [number(8).plus(1)], 2 -> 2;
    /// From `x y`: the quotient and the remainder of `x * 2^n / y`, rounded up.
    LSHIFT_N_DIVMODC = 0xA9DE, 16, "lshift#divmodc", [number(8).plus(1)], 2 -> 2;

    /// From `x w y`: the quotient and the remainder of `(x * 2^n + w) / y`,
    /// rounded down.
    LSHIFT_N_ADDDIVMOD = 0xA9D0, 16, "lshift#adddivmod", [number(8).plus(1)], 3 -> 2, since 4;
    /// From `x w y`: the quotient and the remainder of `(x * 2^n + w) / y`,
    /// rounded to the nearest.
    LSHIFT_N_ADDDIVMODR = 0xA9D1, 16, "lshift#adddivmodr", [number(8).plus(1)], 3 -> 2, since 4;
    /// From `x w y`: the quotient and the remainder of `(x * 2^n + w) / y`,
    /// rounded up.
    LSHIFT_N_ADDDIVMODC = 0xA9D2, 16, "lshift#adddivmodc", [number(8).plus(1)], 3 -> 2, since 4;
}

//! Tuples and null: packing values together, taking them out and replacing
//! one of them.
//!
//! A tuple holds up to 255 values of any type, numbered from zero. A number
//! outside it fails with exit code 5.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `VAR`                    | takes the number or the length from the stack       |
//! | `Q` at the end           | quiet: reads null where there is no value           |
//! | `IF`, `IFNOT`            | acts if the top integer is not zero, is zero        |
//! | `2` after `IF`, `IFNOT`  | puts two nulls instead of one                       |
//! | `INDEX2`, `INDEX3`       | reads from a tuple inside a tuple                   |
//!
//! A quiet `SETINDEXQ` makes the tuple longer if it is too short.
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | pack                     | `TUPLE` `TUPLEVAR`                                  |
//! | unpack everything        | `UNTUPLE` `UNTUPLEVAR` `EXPLODE` `EXPLODEVAR`       |
//! | unpack the first ones    | `UNPACKFIRST` `UNPACKFIRSTVAR`                      |
//! | read one value           | `INDEX` `INDEXVAR` `INDEXQ` `INDEXVARQ` `INDEX2`    |
//! |                          | `INDEX3` `LAST`                                     |
//! | replace one value        | `SETINDEX` `SETINDEXVAR` `SETINDEXQ` `SETINDEXVARQ` |
//! | grow and shrink          | `TPUSH` `TPOP`                                      |
//! | ask                      | `TLEN` `QTLEN` `ISTUPLE` `ISNULL`                   |
//! | put null                 | `PUSHNULL` `NULLSWAPIF` `NULLSWAPIFNOT`             |
//! |                          | `NULLSWAPIF2` `NULLSWAPIFNOT2` `NULLROTRIF`         |
//! |                          | `NULLROTRIFNOT` `NULLROTRIF2` `NULLROTRIFNOT2`      |
//!
//! `UNTUPLE` wants the exact length, `EXPLODE` accepts any up to its limit and
//! returns it. `QTLEN` answers `-1` if the value is not a tuple. `NULLSWAP`
//! puts null under the top value, `NULLROTR` under the two top values.

use crate::{
    effect::{FIRST, When, count, counted, gathered, many, nulls},
    layout::number,
    value::{ANY, INT, NULL, Type},
};

ops! {
    /// Packs so many values into a tuple. The deepest one gets number zero.
    TUPLE = 0x6F0, 12, "tuple", [number(4)],
        does counted(many(FIRST, ANY), many(count(1), Type::TUPLE)), is never_failing;
    /// The same. How many is taken from the stack.
    TUPLEVAR = 0x6F80, 16, "tuplevar", [],
        does gathered(&[], ANY, &[Type::TUPLE]);

    /// Unpacks a tuple of exactly this length.
    UNTUPLE = 0x6F2, 12, "untuple", [number(4)],
        does counted(many(count(1), Type::TUPLE), many(FIRST, ANY));
    /// The same. The length is taken from the stack.
    UNTUPLEVAR = 0x6F82, 16, "untuplevar", [];
    /// Unpacks a tuple no longer than this and puts its length on top.
    EXPLODE = 0x6F4, 12, "explode", [number(4)];
    /// The same. The greatest length is taken from the stack.
    EXPLODEVAR = 0x6F84, 16, "explodevar", [];
    /// Unpacks so many first values of a tuple. The rest is dropped.
    UNPACKFIRST = 0x6F3, 12, "unpackfirst", [number(4)],
        does counted(many(count(1), Type::TUPLE), many(FIRST, ANY));
    /// The same. How many is taken from the stack.
    UNPACKFIRSTVAR = 0x6F83, 16, "unpackfirstvar", [];

    /// Reads a value from a tuple by its number.
    INDEX = 0x6F1, 12, "index", [number(4)], (Type::TUPLE) -> (ANY);
    /// The same. The number is taken from the stack.
    INDEXVAR = 0x6F81, 16, "indexvar", [], (Type::TUPLE, INT) -> (ANY);
    /// Like `INDEX`, but gives null if there is no such value, or if null
    /// stands in place of the tuple.
    INDEXQ = 0x6F6, 12, "indexq", [number(4)], (Type::TUPLE.or(NULL)) -> (ANY);
    /// The same. The number is taken from the stack.
    INDEXVARQ = 0x6F86, 16, "indexvarq", [], (Type::TUPLE.or(NULL), INT) -> (ANY);
    /// Reads a value from a tuple inside a tuple. The outer number is first.
    INDEX2 = 0x6FB, 12, "index2", [number(2), number(2)], (Type::TUPLE) -> (ANY);
    /// The same, one tuple deeper.
    INDEX3 = 0x1BF, 10, "index3", [number(2), number(2), number(2)], (Type::TUPLE) -> (ANY);
    /// Reads the last value of a tuple.
    LAST = 0x6F8B, 16, "last", [], (Type::TUPLE) -> (ANY);

    /// Replaces a value of a tuple by its number.
    SETINDEX = 0x6F5, 12, "setindex", [number(4)], (Type::TUPLE, ANY) -> (Type::TUPLE);
    /// The same. The number is taken from the stack.
    SETINDEXVAR = 0x6F85, 16, "setindexvar", [], (Type::TUPLE, ANY, INT) -> (Type::TUPLE);
    /// Like `SETINDEX`, but a tuple that is too short grows, filled with nulls,
    /// unless the value itself is null. Null counts as an empty tuple.
    SETINDEXQ = 0x6F7, 12, "setindexq", [number(4)], (Type::TUPLE.or(NULL), ANY) -> (Type::TUPLE.or(NULL));
    /// The same. The number is taken from the stack.
    SETINDEXVARQ = 0x6F87, 16, "setindexvarq", [], (Type::TUPLE.or(NULL), ANY, INT) -> (Type::TUPLE.or(NULL));

    /// Adds a value to the end of a tuple.
    TPUSH = 0x6F8C, 16, "tpush", [], (Type::TUPLE, ANY) -> (Type::TUPLE);
    /// Takes the last value off a tuple and puts it over the tuple.
    TPOP = 0x6F8D, 16, "tpop", [], (Type::TUPLE) -> (ANY, ANY);

    /// Tells the length of a tuple.
    TLEN = 0x6F88, 16, "tlen", [], (Type::TUPLE) -> (INT), is never_failing;
    /// The same, but gives `-1` if it is not a tuple.
    QTLEN = 0x6F89, 16, "qtlen", [], (ANY) -> (INT), is never_failing;
    /// Tells whether a value is a tuple: `-1` or `0`.
    ISTUPLE = 0x6F8A, 16, "istuple", [], (ANY) -> (INT), is never_failing;
    /// Tells whether a value is null: `-1` or `0`.
    ISNULL = 0x6E, 8, "isnull", [], (ANY) -> (INT), is never_failing;

    /// Pushes null.
    PUSHNULL = 0x6D, 8, "pushnull", [], () -> (NULL), is never_failing;
    /// Puts null under the top number if it is not zero.
    NULLSWAPIF = 0x6FA0, 16, "nullswapif", [],
        does nulls(1, When::NotZero, 0);
    /// Puts null under the top number if it is zero.
    NULLSWAPIFNOT = 0x6FA1, 16, "nullswapifnot", [],
        does nulls(1, When::Zero, 0);
    /// Puts two nulls under the top number if it is not zero.
    NULLSWAPIF2 = 0x6FA4, 16, "nullswapif2", [],
        does nulls(2, When::NotZero, 0);
    /// Puts two nulls under the top number if it is zero.
    NULLSWAPIFNOT2 = 0x6FA5, 16, "nullswapifnot2", [],
        does nulls(2, When::Zero, 0);
    /// Puts null under the top two values if the top number is not zero.
    NULLROTRIF = 0x6FA2, 16, "nullrotrif", [],
        does nulls(1, When::NotZero, 1);
    /// Puts null under the top two values if the top number is zero.
    NULLROTRIFNOT = 0x6FA3, 16, "nullrotrifnot", [],
        does nulls(1, When::Zero, 1);
    /// Puts two nulls under the top two values if the top number is not zero.
    NULLROTRIF2 = 0x6FA6, 16, "nullrotrif2", [],
        does nulls(2, When::NotZero, 1);
    /// Puts two nulls under the top two values if the top number is zero.
    NULLROTRIFNOT2 = 0x6FA7, 16, "nullrotrifnot2", [],
        does nulls(2, When::Zero, 1);
}

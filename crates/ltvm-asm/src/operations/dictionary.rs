//! Dictionaries: finding, adding, replacing and removing entries, and jumps
//! to code stored in a dictionary.
//!
//! A dictionary is a cell, an empty one is null. All its keys have the same
//! length in bits, and that length is taken from the top of the stack. Only
//! in a `PFX` dictionary it is the longest a key may be.
//!
//! # How to read a name
//!
//! A name is `DICT`, the kind of key, the work and the kind of value.
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | none, `I`, `U`           | the key is a slice, a signed, an unsigned integer   |
//! | `GET`                    | finds the value of a key                            |
//! | `SET`                    | writes it, whether the key is there or not          |
//! | `ADD`, `REPLACE`         | writes only if the key is absent, is present        |
//! | `DEL`                    | deletes the key                                     |
//! | `GET` after another work | returns the old value too                           |
//! | `MIN`, `MAX`             | finds the smallest, the largest key                 |
//! | `REM` before them        | finds it and deletes it                             |
//! | `GETNEXT`, `GETPREV`     | finds the nearest key above, below                  |
//! | `EQ` at the end          | accepts the given key itself                        |
//! | `REF`                    | the value is a cell                                 |
//! | `B`                      | the value comes from a builder                      |
//! | `OPTREF`                 | the value is a cell; null stands for no entry       |
//! | `JMP`, `EXEC`            | the value is code: jumps to it, calls it            |
//! | `Z`                      | leaves the key on the stack if it is absent         |
//!
//! So `DICTUADDGETREF` takes an unsigned key, writes a cell if the key is
//! absent, and otherwise returns the cell that is there.
//!
//! Most of these leave a flag on top: `-1` if the key was found, written or
//! deleted, `0` if not. `SETGET` writes always, so its flag only tells whether
//! there was an old value. `SET` and `OPTREF` leave no flag.
//!
//! # Families
//!
//! Each line has a form for all three kinds of key; `DICTI` and `DICTU` have
//! the same endings as `DICT`.
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | find                     | `DICTGET` `DICTGETREF` `DICTGETOPTREF`              |
//! | write                    | `DICTSET` `DICTSETREF` `DICTSETB`                   |
//! | write and return the old | `DICTSETGET` `DICTSETGETREF` `DICTSETGETB`          |
//! |                          | `DICTSETGETOPTREF`                                  |
//! | write if absent          | `DICTADD` `DICTADDREF` `DICTADDB` `DICTADDGET`      |
//! |                          | `DICTADDGETREF` `DICTADDGETB`                       |
//! | write if present         | `DICTREPLACE` `DICTREPLACEREF` `DICTREPLACEB`       |
//! |                          | `DICTREPLACEGET` `DICTREPLACEGETREF`                |
//! |                          | `DICTREPLACEGETB`                                   |
//! | delete                   | `DICTDEL` `DICTDELGET` `DICTDELGETREF`              |
//! | smallest and largest     | `DICTMIN` `DICTMINREF` `DICTMAX` `DICTMAXREF`       |
//! | the same, and delete     | `DICTREMMIN` `DICTREMMINREF` `DICTREMMAX`           |
//! |                          | `DICTREMMAXREF`                                     |
//! | neighbours               | `DICTGETNEXT` `DICTGETNEXTEQ` `DICTGETPREV`         |
//! |                          | `DICTGETPREVEQ`                                     |
//! | keys with a prefix       | `SUBDICTGET` `SUBDICTRPGET`                         |
//!
//! `SUBDICTGET` keeps the keys that open with a prefix, `SUBDICTRPGET` also
//! cuts the prefix off them. Their integer forms are `SUBDICTIGET` and
//! `SUBDICTUGET`, `SUBDICTIRPGET` and `SUBDICTURPGET`.
//!
//! The rest stands apart.
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | run code by a number     | `DICTIGETJMP` `DICTUGETJMP` `DICTIGETEXEC`          |
//! |                          | `DICTUGETEXEC` `DICTIGETJMPZ` `DICTUGETJMPZ`        |
//! |                          | `DICTIGETEXECZ` `DICTUGETEXECZ`                     |
//! | store and load           | `STDICT` `SKIPDICT` `LDDICT` `PLDDICT` `LDDICTS`    |
//! |                          | `PLDDICTS` `LDDICTQ` `PLDDICTQ`                     |
//! | written into the code    | `DICTPUSHCONST`                                     |
//! | keys of any length       | `PFXDICTSET` `PFXDICTREPLACE` `PFXDICTADD`          |
//! |                          | `PFXDICTDEL` `PFXDICTGET` `PFXDICTGETQ`             |
//! |                          | `PFXDICTGETJMP` `PFXDICTGETEXEC` `PFXDICTSWITCH`    |
//!
//! In such a dictionary no key opens another one, so the start of a slice is
//! enough to find its key. The method table of a contract is usually
//! `DICTPUSHCONST` followed by `DICTIGETJMPZ`.
//!
//! # What lies on the stack
//!
//! An instruction takes, from the deepest up: the new value if it writes one,
//! the key if it needs one, the dictionary or null, and the length of a key on
//! top. If it changes the dictionary, the changed one is the deepest thing it
//! leaves, and it is left even if nothing was changed.

use crate::{
    effect::{Control, Effect, Saving},
    layout::{Layout::Cell, number},
};

ops! {
    /// By a slice, finds a slice and puts `-1` over it, or gives only `0`.
    DICTGET = 0xF40A, 16, "dictget", [], 3 -> 1 or 0;
    /// By a signed number, finds a slice and puts `-1` over it, or gives only
    /// `0`.
    DICTIGET = 0xF40C, 16, "dictiget", [], 3 -> 1 or 0;
    /// By an unsigned number, finds a slice and puts `-1` over it, or gives
    /// only `0`.
    DICTUGET = 0xF40E, 16, "dictuget", [], 3 -> 1 or 0;
    /// By a slice, finds a cell and puts `-1` over it, or gives only `0`.
    DICTGETREF = 0xF40B, 16, "dictgetref", [], 3 -> 1 or 0;
    /// By a signed number, finds a cell and puts `-1` over it, or gives only
    /// `0`.
    DICTIGETREF = 0xF40D, 16, "dictigetref", [], 3 -> 1 or 0;
    /// By an unsigned number, finds a cell and puts `-1` over it, or gives only
    /// `0`.
    DICTUGETREF = 0xF40F, 16, "dictugetref", [], 3 -> 1 or 0;

    /// By a slice, finds a cell, or gives null.
    DICTGETOPTREF = 0xF469, 16, "dictgetoptref", [], 3 -> 1;
    /// By a signed number, finds a cell, or gives null.
    DICTIGETOPTREF = 0xF46A, 16, "dictigetoptref", [], 3 -> 1;
    /// By an unsigned number, finds a cell, or gives null.
    DICTUGETOPTREF = 0xF46B, 16, "dictugetoptref", [], 3 -> 1;

    /// By a slice, writes a slice.
    DICTSET = 0xF412, 16, "dictset", [], 4 -> 1;
    /// By a signed number, writes a slice.
    DICTISET = 0xF414, 16, "dictiset", [], 4 -> 1;
    /// By an unsigned number, writes a slice.
    DICTUSET = 0xF416, 16, "dictuset", [], 4 -> 1;
    /// By a slice, writes a cell.
    DICTSETREF = 0xF413, 16, "dictsetref", [], 4 -> 1;
    /// By a signed number, writes a cell.
    DICTISETREF = 0xF415, 16, "dictisetref", [], 4 -> 1;
    /// By an unsigned number, writes a cell.
    DICTUSETREF = 0xF417, 16, "dictusetref", [], 4 -> 1;
    /// By a slice, writes a builder.
    DICTSETB = 0xF441, 16, "dictsetb", [], 4 -> 1;
    /// By a signed number, writes a builder.
    DICTISETB = 0xF442, 16, "dictisetb", [], 4 -> 1;
    /// By an unsigned number, writes a builder.
    DICTUSETB = 0xF443, 16, "dictusetb", [], 4 -> 1;

    /// By a slice, writes a slice. Over the dictionary goes the old value and
    /// `-1`, or only `0`.
    DICTSETGET = 0xF41A, 16, "dictsetget", [], 4 -> 2 or 1;
    /// By a signed number, writes a slice. Over the dictionary goes the old
    /// value and `-1`, or only `0`.
    DICTISETGET = 0xF41C, 16, "dictisetget", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a slice. Over the dictionary goes the old
    /// value and `-1`, or only `0`.
    DICTUSETGET = 0xF41E, 16, "dictusetget", [], 4 -> 2 or 1;
    /// By a slice, writes a cell. Over the dictionary goes the old value and
    /// `-1`, or only `0`.
    DICTSETGETREF = 0xF41B, 16, "dictsetgetref", [], 4 -> 2 or 1;
    /// By a signed number, writes a cell. Over the dictionary goes the old
    /// value and `-1`, or only `0`.
    DICTISETGETREF = 0xF41D, 16, "dictisetgetref", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a cell. Over the dictionary goes the old
    /// value and `-1`, or only `0`.
    DICTUSETGETREF = 0xF41F, 16, "dictusetgetref", [], 4 -> 2 or 1;
    /// By a slice, writes a builder. Over the dictionary goes the old value and
    /// `-1`, or only `0`.
    DICTSETGETB = 0xF445, 16, "dictsetgetb", [], 4 -> 2 or 1;
    /// By a signed number, writes a builder. Over the dictionary goes the old
    /// value and `-1`, or only `0`.
    DICTISETGETB = 0xF446, 16, "dictisetgetb", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a builder. Over the dictionary goes the
    /// old value and `-1`, or only `0`.
    DICTUSETGETB = 0xF447, 16, "dictusetgetb", [], 4 -> 2 or 1;

    /// By a slice, writes a cell, or deletes the key if null is given. The old
    /// cell or null goes over the dictionary.
    DICTSETGETOPTREF = 0xF46D, 16, "dictsetgetoptref", [], 4 -> 2;
    /// By a signed number, writes a cell, or deletes the key if null is given.
    /// The old cell or null goes over the dictionary.
    DICTISETGETOPTREF = 0xF46E, 16, "dictisetgetoptref", [], 4 -> 2;
    /// By an unsigned number, writes a cell, or deletes the key if null is
    /// given. The old cell or null goes over the dictionary.
    DICTUSETGETOPTREF = 0xF46F, 16, "dictusetgetoptref", [], 4 -> 2;

    /// By a slice, writes a slice if the key is absent: `-1` if done, `0` if
    /// not.
    DICTADD = 0xF432, 16, "dictadd", [], 4 -> 2;
    /// By a signed number, writes a slice if the key is absent: `-1` if done,
    /// `0` if not.
    DICTIADD = 0xF434, 16, "dictiadd", [], 4 -> 2;
    /// By an unsigned number, writes a slice if the key is absent: `-1` if
    /// done, `0` if not.
    DICTUADD = 0xF436, 16, "dictuadd", [], 4 -> 2;
    /// By a slice, writes a cell if the key is absent: `-1` if done, `0` if
    /// not.
    DICTADDREF = 0xF433, 16, "dictaddref", [], 4 -> 2;
    /// By a signed number, writes a cell if the key is absent: `-1` if done,
    /// `0` if not.
    DICTIADDREF = 0xF435, 16, "dictiaddref", [], 4 -> 2;
    /// By an unsigned number, writes a cell if the key is absent: `-1` if done,
    /// `0` if not.
    DICTUADDREF = 0xF437, 16, "dictuaddref", [], 4 -> 2;
    /// By a slice, writes a builder if the key is absent: `-1` if done, `0` if
    /// not.
    DICTADDB = 0xF451, 16, "dictaddb", [], 4 -> 2;
    /// By a signed number, writes a builder if the key is absent: `-1` if done,
    /// `0` if not.
    DICTIADDB = 0xF452, 16, "dictiaddb", [], 4 -> 2;
    /// By an unsigned number, writes a builder if the key is absent: `-1` if
    /// done, `0` if not.
    DICTUADDB = 0xF453, 16, "dictuaddb", [], 4 -> 2;

    /// By a slice, writes a slice if the key is absent, with `-1` over the
    /// dictionary. Else the old value and `0` go there.
    DICTADDGET = 0xF43A, 16, "dictaddget", [], 4 -> 1 or 2;
    /// By a signed number, writes a slice if the key is absent, with `-1` over
    /// the dictionary. Else the old value and `0` go there.
    DICTIADDGET = 0xF43C, 16, "dictiaddget", [], 4 -> 1 or 2;
    /// By an unsigned number, writes a slice if the key is absent, with `-1`
    /// over the dictionary. Else the old value and `0` go there.
    DICTUADDGET = 0xF43E, 16, "dictuaddget", [], 4 -> 1 or 2;
    /// By a slice, writes a cell if the key is absent, with `-1` over the
    /// dictionary. Else the old value and `0` go there.
    DICTADDGETREF = 0xF43B, 16, "dictaddgetref", [], 4 -> 1 or 2;
    /// By a signed number, writes a cell if the key is absent, with `-1` over
    /// the dictionary. Else the old value and `0` go there.
    DICTIADDGETREF = 0xF43D, 16, "dictiaddgetref", [], 4 -> 1 or 2;
    /// By an unsigned number, writes a cell if the key is absent, with `-1`
    /// over the dictionary. Else the old value and `0` go there.
    DICTUADDGETREF = 0xF43F, 16, "dictuaddgetref", [], 4 -> 1 or 2;
    /// By a slice, writes a builder if the key is absent, with `-1` over the
    /// dictionary. Else the old value and `0` go there.
    DICTADDGETB = 0xF455, 16, "dictaddgetb", [], 4 -> 1 or 2;
    /// By a signed number, writes a builder if the key is absent, with `-1`
    /// over the dictionary. Else the old value and `0` go there.
    DICTIADDGETB = 0xF456, 16, "dictiaddgetb", [], 4 -> 1 or 2;
    /// By an unsigned number, writes a builder if the key is absent, with `-1`
    /// over the dictionary. Else the old value and `0` go there.
    DICTUADDGETB = 0xF457, 16, "dictuaddgetb", [], 4 -> 1 or 2;

    /// By a slice, writes a slice if the key is present: `-1` if done, `0` if
    /// not.
    DICTREPLACE = 0xF422, 16, "dictreplace", [], 4 -> 2;
    /// By a signed number, writes a slice if the key is present: `-1` if done,
    /// `0` if not.
    DICTIREPLACE = 0xF424, 16, "dictireplace", [], 4 -> 2;
    /// By an unsigned number, writes a slice if the key is present: `-1` if
    /// done, `0` if not.
    DICTUREPLACE = 0xF426, 16, "dictureplace", [], 4 -> 2;
    /// By a slice, writes a cell if the key is present: `-1` if done, `0` if
    /// not.
    DICTREPLACEREF = 0xF423, 16, "dictreplaceref", [], 4 -> 2;
    /// By a signed number, writes a cell if the key is present: `-1` if done,
    /// `0` if not.
    DICTIREPLACEREF = 0xF425, 16, "dictireplaceref", [], 4 -> 2;
    /// By an unsigned number, writes a cell if the key is present: `-1` if
    /// done, `0` if not.
    DICTUREPLACEREF = 0xF427, 16, "dictureplaceref", [], 4 -> 2;
    /// By a slice, writes a builder if the key is present: `-1` if done, `0` if
    /// not.
    DICTREPLACEB = 0xF449, 16, "dictreplaceb", [], 4 -> 2;
    /// By a signed number, writes a builder if the key is present: `-1` if
    /// done, `0` if not.
    DICTIREPLACEB = 0xF44A, 16, "dictireplaceb", [], 4 -> 2;
    /// By an unsigned number, writes a builder if the key is present: `-1` if
    /// done, `0` if not.
    DICTUREPLACEB = 0xF44B, 16, "dictureplaceb", [], 4 -> 2;

    /// By a slice, writes a slice if the key is present. Over the dictionary
    /// goes the old value and `-1`, or only `0`.
    DICTREPLACEGET = 0xF42A, 16, "dictreplaceget", [], 4 -> 2 or 1;
    /// By a signed number, writes a slice if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTIREPLACEGET = 0xF42C, 16, "dictireplaceget", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a slice if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTUREPLACEGET = 0xF42E, 16, "dictureplaceget", [], 4 -> 2 or 1;
    /// By a slice, writes a cell if the key is present. Over the dictionary
    /// goes the old value and `-1`, or only `0`.
    DICTREPLACEGETREF = 0xF42B, 16, "dictreplacegetref", [], 4 -> 2 or 1;
    /// By a signed number, writes a cell if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTIREPLACEGETREF = 0xF42D, 16, "dictireplacegetref", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a cell if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTUREPLACEGETREF = 0xF42F, 16, "dictureplacegetref", [], 4 -> 2 or 1;
    /// By a slice, writes a builder if the key is present. Over the dictionary
    /// goes the old value and `-1`, or only `0`.
    DICTREPLACEGETB = 0xF44D, 16, "dictreplacegetb", [], 4 -> 2 or 1;
    /// By a signed number, writes a builder if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTIREPLACEGETB = 0xF44E, 16, "dictireplacegetb", [], 4 -> 2 or 1;
    /// By an unsigned number, writes a builder if the key is present. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTUREPLACEGETB = 0xF44F, 16, "dictureplacegetb", [], 4 -> 2 or 1;

    /// By a slice, deletes the key: `-1` if done, `0` if it is absent.
    DICTDEL = 0xF459, 16, "dictdel", [], 3 -> 2;
    /// By a signed number, deletes the key: `-1` if done, `0` if it is absent.
    DICTIDEL = 0xF45A, 16, "dictidel", [], 3 -> 2;
    /// By an unsigned number, deletes the key: `-1` if done, `0` if it is
    /// absent.
    DICTUDEL = 0xF45B, 16, "dictudel", [], 3 -> 2;

    /// By a slice, deletes the key with its value, a slice. Over the dictionary
    /// goes the old value and `-1`, or only `0`.
    DICTDELGET = 0xF462, 16, "dictdelget", [], 3 -> 2 or 1;
    /// By a signed number, deletes the key with its value, a slice. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTIDELGET = 0xF464, 16, "dictidelget", [], 3 -> 2 or 1;
    /// By an unsigned number, deletes the key with its value, a slice. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTUDELGET = 0xF466, 16, "dictudelget", [], 3 -> 2 or 1;
    /// By a slice, deletes the key with its value, a cell. Over the dictionary
    /// goes the old value and `-1`, or only `0`.
    DICTDELGETREF = 0xF463, 16, "dictdelgetref", [], 3 -> 2 or 1;
    /// By a signed number, deletes the key with its value, a cell. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTIDELGETREF = 0xF465, 16, "dictidelgetref", [], 3 -> 2 or 1;
    /// By an unsigned number, deletes the key with its value, a cell. Over the
    /// dictionary goes the old value and `-1`, or only `0`.
    DICTUDELGETREF = 0xF467, 16, "dictudelgetref", [], 3 -> 2 or 1;

    /// Finds the least key. Gives its value, a slice, the key and `-1`, or only
    /// `0`.
    DICTMIN = 0xF482, 16, "dictmin", [], 2 -> 2 or 0;
    /// Finds the least signed key. Gives its value, a slice, the key and `-1`,
    /// or only `0`.
    DICTIMIN = 0xF484, 16, "dictimin", [], 2 -> 2 or 0;
    /// Finds the least unsigned key. Gives its value, a slice, the key and
    /// `-1`, or only `0`.
    DICTUMIN = 0xF486, 16, "dictumin", [], 2 -> 2 or 0;
    /// Finds the least key. Gives its value, a cell, the key and `-1`, or only
    /// `0`.
    DICTMINREF = 0xF483, 16, "dictminref", [], 2 -> 2 or 0;
    /// Finds the least signed key. Gives its value, a cell, the key and `-1`,
    /// or only `0`.
    DICTIMINREF = 0xF485, 16, "dictiminref", [], 2 -> 2 or 0;
    /// Finds the least unsigned key. Gives its value, a cell, the key and `-1`,
    /// or only `0`.
    DICTUMINREF = 0xF487, 16, "dictuminref", [], 2 -> 2 or 0;

    /// Finds the greatest key. Gives its value, a slice, the key and `-1`, or
    /// only `0`.
    DICTMAX = 0xF48A, 16, "dictmax", [], 2 -> 2 or 0;
    /// Finds the greatest signed key. Gives its value, a slice, the key and
    /// `-1`, or only `0`.
    DICTIMAX = 0xF48C, 16, "dictimax", [], 2 -> 2 or 0;
    /// Finds the greatest unsigned key. Gives its value, a slice, the key and
    /// `-1`, or only `0`.
    DICTUMAX = 0xF48E, 16, "dictumax", [], 2 -> 2 or 0;
    /// Finds the greatest key. Gives its value, a cell, the key and `-1`, or
    /// only `0`.
    DICTMAXREF = 0xF48B, 16, "dictmaxref", [], 2 -> 2 or 0;
    /// Finds the greatest signed key. Gives its value, a cell, the key and
    /// `-1`, or only `0`.
    DICTIMAXREF = 0xF48D, 16, "dictimaxref", [], 2 -> 2 or 0;
    /// Finds the greatest unsigned key. Gives its value, a cell, the key and
    /// `-1`, or only `0`.
    DICTUMAXREF = 0xF48F, 16, "dictumaxref", [], 2 -> 2 or 0;

    /// Deletes the least key. Over the dictionary go its value, a slice, the
    /// key and `-1`, or only `0`.
    DICTREMMIN = 0xF492, 16, "dictremmin", [], 2 -> 3 or 1;
    /// Deletes the least signed key. Over the dictionary go its value, a slice,
    /// the key and `-1`, or only `0`.
    DICTIREMMIN = 0xF494, 16, "dictiremmin", [], 2 -> 3 or 1;
    /// Deletes the least unsigned key. Over the dictionary go its value, a
    /// slice, the key and `-1`, or only `0`.
    DICTUREMMIN = 0xF496, 16, "dicturemmin", [], 2 -> 3 or 1;
    /// Deletes the least key. Over the dictionary go its value, a cell, the key
    /// and `-1`, or only `0`.
    DICTREMMINREF = 0xF493, 16, "dictremminref", [], 2 -> 3 or 1;
    /// Deletes the least signed key. Over the dictionary go its value, a cell,
    /// the key and `-1`, or only `0`.
    DICTIREMMINREF = 0xF495, 16, "dictiremminref", [], 2 -> 3 or 1;
    /// Deletes the least unsigned key. Over the dictionary go its value, a
    /// cell, the key and `-1`, or only `0`.
    DICTUREMMINREF = 0xF497, 16, "dicturemminref", [], 2 -> 3 or 1;

    /// Deletes the greatest key. Over the dictionary go its value, a slice, the
    /// key and `-1`, or only `0`.
    DICTREMMAX = 0xF49A, 16, "dictremmax", [], 2 -> 3 or 1;
    /// Deletes the greatest signed key. Over the dictionary go its value, a
    /// slice, the key and `-1`, or only `0`.
    DICTIREMMAX = 0xF49C, 16, "dictiremmax", [], 2 -> 3 or 1;
    /// Deletes the greatest unsigned key. Over the dictionary go its value, a
    /// slice, the key and `-1`, or only `0`.
    DICTUREMMAX = 0xF49E, 16, "dicturemmax", [], 2 -> 3 or 1;
    /// Deletes the greatest key. Over the dictionary go its value, a cell, the
    /// key and `-1`, or only `0`.
    DICTREMMAXREF = 0xF49B, 16, "dictremmaxref", [], 2 -> 3 or 1;
    /// Deletes the greatest signed key. Over the dictionary go its value, a
    /// cell, the key and `-1`, or only `0`.
    DICTIREMMAXREF = 0xF49D, 16, "dictiremmaxref", [], 2 -> 3 or 1;
    /// Deletes the greatest unsigned key. Over the dictionary go its value, a
    /// cell, the key and `-1`, or only `0`.
    DICTUREMMAXREF = 0xF49F, 16, "dicturemmaxref", [], 2 -> 3 or 1;

    /// Finds the nearest key above the given one. Gives its value, the key and
    /// `-1`, or only `0`.
    DICTGETNEXT = 0xF474, 16, "dictgetnext", [], 3 -> 2 or 0;
    /// Finds the nearest signed key above the given one. Gives its value, the
    /// key and `-1`, or only `0`.
    DICTIGETNEXT = 0xF478, 16, "dictigetnext", [], 3 -> 2 or 0;
    /// Finds the nearest unsigned key above the given one. Gives its value, the
    /// key and `-1`, or only `0`.
    DICTUGETNEXT = 0xF47C, 16, "dictugetnext", [], 3 -> 2 or 0;
    /// Finds the nearest key above the given one, or that one. Gives its value,
    /// the key and `-1`, or only `0`.
    DICTGETNEXTEQ = 0xF475, 16, "dictgetnexteq", [], 3 -> 2 or 0;
    /// Finds the nearest signed key above the given one, or that one. Gives its
    /// value, the key and `-1`, or only `0`.
    DICTIGETNEXTEQ = 0xF479, 16, "dictigetnexteq", [], 3 -> 2 or 0;
    /// Finds the nearest unsigned key above the given one, or that one. Gives
    /// its value, the key and `-1`, or only `0`.
    DICTUGETNEXTEQ = 0xF47D, 16, "dictugetnexteq", [], 3 -> 2 or 0;

    /// Finds the nearest key below the given one. Gives its value, the key and
    /// `-1`, or only `0`.
    DICTGETPREV = 0xF476, 16, "dictgetprev", [], 3 -> 2 or 0;
    /// Finds the nearest signed key below the given one. Gives its value, the
    /// key and `-1`, or only `0`.
    DICTIGETPREV = 0xF47A, 16, "dictigetprev", [], 3 -> 2 or 0;
    /// Finds the nearest unsigned key below the given one. Gives its value, the
    /// key and `-1`, or only `0`.
    DICTUGETPREV = 0xF47E, 16, "dictugetprev", [], 3 -> 2 or 0;
    /// Finds the nearest key below the given one, or that one. Gives its value,
    /// the key and `-1`, or only `0`.
    DICTGETPREVEQ = 0xF477, 16, "dictgetpreveq", [], 3 -> 2 or 0;
    /// Finds the nearest signed key below the given one, or that one. Gives its
    /// value, the key and `-1`, or only `0`.
    DICTIGETPREVEQ = 0xF47B, 16, "dictigetpreveq", [], 3 -> 2 or 0;
    /// Finds the nearest unsigned key below the given one, or that one. Gives
    /// its value, the key and `-1`, or only `0`.
    DICTUGETPREVEQ = 0xF47F, 16, "dictugetpreveq", [], 3 -> 2 or 0;

    /// Leaves the keys that open with a slice. Its length lies between it and
    /// the dictionary.
    SUBDICTGET = 0xF4B1, 16, "subdictget", [], 4 -> 1;
    /// Leaves the keys that open with a signed number. Its length lies between
    /// it and the dictionary.
    SUBDICTIGET = 0xF4B2, 16, "subdictiget", [], 4 -> 1;
    /// Leaves the keys that open with an unsigned number. Its length lies
    /// between it and the dictionary.
    SUBDICTUGET = 0xF4B3, 16, "subdictuget", [], 4 -> 1;

    /// Leaves the keys that open with a slice, and cuts it off. Its length lies
    /// between it and the dictionary.
    SUBDICTRPGET = 0xF4B5, 16, "subdictrpget", [], 4 -> 1;
    /// Leaves the keys that open with a signed number, and cuts it off. Its
    /// length lies between it and the dictionary.
    SUBDICTIRPGET = 0xF4B6, 16, "subdictirpget", [], 4 -> 1;
    /// Leaves the keys that open with an unsigned number, and cuts it off. Its
    /// length lies between it and the dictionary.
    SUBDICTURPGET = 0xF4B7, 16, "subdicturpget", [], 4 -> 1;

    /// By a signed number, finds code and jumps to it. If there is none, goes
    /// on.
    DICTIGETJMP = 0xF4A0, 16, "dictigetjmp", [],
        does Effect::Control(Control::FindMethod(Saving::Lost));
    /// By an unsigned number, finds code and jumps to it. If there is none,
    /// goes on.
    DICTUGETJMP = 0xF4A1, 16, "dictugetjmp", [];
    /// By a signed number, finds code and calls it. If there is none, goes on.
    DICTIGETEXEC = 0xF4A2, 16, "dictigetexec", [];
    /// By an unsigned number, finds code and calls it. If there is none, goes
    /// on.
    DICTUGETEXEC = 0xF4A3, 16, "dictugetexec", [];
    /// By a signed number, finds code and jumps to it. If there is none, leaves
    /// the key and goes on.
    DICTIGETJMPZ = 0xF4BC, 16, "dictigetjmpz", [],
        does Effect::Control(Control::FindMethod(Saving::Kept));
    /// By an unsigned number, finds code and jumps to it. If there is none,
    /// leaves the key and goes on.
    DICTUGETJMPZ = 0xF4BD, 16, "dictugetjmpz", [];
    /// By a signed number, finds code and calls it. If there is none, leaves
    /// the key and goes on.
    DICTIGETEXECZ = 0xF4BE, 16, "dictigetexecz", [];
    /// By an unsigned number, finds code and calls it. If there is none, leaves
    /// the key and goes on.
    DICTUGETEXECZ = 0xF4BF, 16, "dictugetexecz", [];

    /// Pushes a dictionary written into the code and the length of its keys.
    DICTPUSHCONST = 0x3D29, 14, "dictpushconst", [Cell, number(10)],
        does Effect::Control(Control::PushDictionary);

    /// Writes a dictionary or null to the builder on top of it.
    STDICT = 0xF400, 16, "stdict", [], 2 -> 1;
    /// Takes a dictionary or null from a slice and puts the rest over it.
    LDDICT = 0xF404, 16, "lddict", [], 1 -> 2;
    /// Reads a dictionary or null from a slice and drops the slice.
    PLDDICT = 0xF405, 16, "plddict", [], 1 -> 1;
    /// Like `LDDICT`, with `-1` on top. If there is none in the slice, gives
    /// the slice back and `0`.
    LDDICTQ = 0xF406, 16, "lddictq", [], 1 -> 2 or 1;
    /// Like `PLDDICT`, with `-1` on top. If there is none in the slice, gives
    /// only `0`.
    PLDDICTQ = 0xF407, 16, "plddictq", [], 1 -> 1 or 0;
    /// Like `LDDICT`, but the dictionary stays a slice: one bit, and a
    /// reference if it is not empty.
    LDDICTS = 0xF402, 16, "lddicts", [], 1 -> 2;
    /// Like `PLDDICT`, but the dictionary stays a slice.
    PLDDICTS = 0xF403, 16, "plddicts", [], 1 -> 1;
    /// Drops a dictionary from the start of a slice.
    SKIPDICT = 0xF401, 16, "skipdict", [], 1 -> 1;

    /// Writes a slice by a key of any length: `-1` if done, `0` if the key
    /// opens another one or is opened by it.
    PFXDICTSET = 0xF470, 16, "pfxdictset", [], 4 -> 2;
    /// The same, but only if the key is absent.
    PFXDICTADD = 0xF472, 16, "pfxdictadd", [], 4 -> 2;
    /// The same, but only if the key is present.
    PFXDICTREPLACE = 0xF471, 16, "pfxdictreplace", [], 4 -> 2;
    /// Deletes a key of any length: `-1` if done, `0` if it is absent.
    PFXDICTDEL = 0xF473, 16, "pfxdictdel", [], 3 -> 2;
    /// Finds the key that opens a slice. Gives the key, its value and the rest
    /// of the slice. Fails with exit code 9 if there is none.
    PFXDICTGET = 0xF4A9, 16, "pfxdictget", [], 3 -> 3;
    /// The same, with `-1` on top. If there is none, gives the slice back and
    /// `0`.
    PFXDICTGETQ = 0xF4A8, 16, "pfxdictgetq", [], 3 -> 3 or 1;
    /// Finds the key that opens a slice, leaves the key and the rest of the
    /// slice and jumps to the value. If there is none, leaves the slice and
    /// goes on.
    PFXDICTGETJMP = 0xF4AA, 16, "pfxdictgetjmp", [];
    /// The same, but calls the value, and fails with exit code 9 if there is
    /// none.
    PFXDICTGETEXEC = 0xF4AB, 16, "pfxdictgetexec", [];
    /// Like `PFXDICTGETJMP`, with the dictionary and the length of its longest
    /// key written into the code.
    PFXDICTSWITCH = 0x3D2B, 14, "pfxdictswitch", [Cell, number(10)];
}

//! Cells: building them, reading them as slices, comparing slices, counting
//! what they hold, and cells and slices written into the code itself.
//!
//! A cell holds up to 1023 bits and 4 references to other cells. It is written
//! through a builder and read through a slice. Writing past the end fails with
//! exit code 8, reading past the end with exit code 9.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `ST`                     | stores into a builder                               |
//! | `LD`                     | takes from a slice and leaves the rest of it        |
//! | `PLD`                    | reads from a slice without leaving the rest         |
//! | `I`, `U`                 | a signed, an unsigned integer                       |
//! | `X` after `I`, `U`, `SLICE` | takes the width from the stack                      |
//! | `LE4`, `LE8`             | 4 or 8 bytes, the lowest byte first                 |
//! | `R` after an `ST` name   | takes the arguments in the other order              |
//! | `REV`                    | the same, for a comparison                          |
//! | `S`, `SD`                | works on a whole slice, on its bits alone           |
//! | `CUT`, `SKIP`            | keeps the named part, drops it                      |
//! | `CHK`, `REM`             | checks that there is room, tells how much           |
//! | `Q` at the end           | quiet: answers instead of failing                   |
//! | `_VAR`                   | takes the number from the stack                     |
//! | `_ALT`, `_LONG`, `_SHORT` | the same work, encoded another way                  |
//!
//! A quiet instruction leaves its answer on top of the stack. Storing answers
//! `0` if done, `-1` if there is no room and `1` if the number does not fit
//! its width. Reading, checking and counting answer the other way round: `-1`
//! if done, `0` if not.
//!
//! # Building a cell
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | start and finish         | `NEWC` `ENDC` `ENDXC`                               |
//! | numbers                  | `STI` `STU` `STIX` `STUX` `STILE4` `STULE4`         |
//! |                          | `STILE8` `STULE8` `STI_ALT` `STU_ALT`               |
//! | coins, variable length   | `STGRAMS` `STVARINT16` `STVARINT32` `STVARUINT32`   |
//! | references               | `STREF` `STREF_ALT` `STBREF` `ENDCST` `STREFCONST`  |
//! |                          | `STREF2CONST`                                       |
//! | slices and builders      | `STSLICE` `STSLICE_ALT` `STSLICECONST` `STB`        |
//! | addresses                | `STSTDADDR` `STOPTSTDADDR`                          |
//! | equal bits               | `STZEROES` `STONES` `STSAME`                        |
//! | how much is stored       | `BBITS` `BREFS` `BBITREFS` `BDEPTH`                 |
//! | how much room is left    | `BREMBITS` `BREMREFS` `BREMBITREFS`                 |
//! | is there room            | `BCHKBITS` `BCHKBITS_VAR` `BCHKREFS` `BCHKBITREFS`  |
//! | read it back             | `BTOS`                                              |
//!
//! # Reading a cell
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | open and finish          | `CTOS` `XCTOS` `XLOAD` `ENDS`                       |
//! | numbers                  | `LDI` `LDU` `PLDI` `PLDU` `LDIX` `LDUX` `PLDIX`     |
//! |                          | `PLDUX` `LDI_ALT` `LDU_ALT` `PLDUZ`                 |
//! | lowest byte first        | `LDILE4` `LDULE4` `LDILE8` `LDULE8` `PLDILE4`       |
//! |                          | `PLDULE4` `PLDILE8` `PLDULE8`                       |
//! | coins, variable length   | `LDGRAMS` `LDVARINT16` `LDVARINT32` `LDVARUINT32`   |
//! | references               | `LDREF` `LDREFRTOS` `PLDREFIDX` `PLDREFVAR`         |
//! | slices                   | `LDSLICE` `LDSLICE_ALT` `PLDSLICE` `LDSLICEX`       |
//! |                          | `PLDSLICEX`                                         |
//! | addresses                | `LDMSGADDR` `LDSTDADDR` `LDOPTSTDADDR`              |
//! | equal bits               | `LDZEROES` `LDONES` `LDSAME`                        |
//! | parts by bits            | `SDCUTFIRST` `SDSKIPFIRST` `SDCUTLAST` `SDSKIPLAST` |
//! |                          | `SDSUBSTR`                                          |
//! | parts, bits and references | `SCUTFIRST` `SSKIPFIRST` `SCUTLAST` `SSKIPLAST`     |
//! |                          | `SUBSLICE` `SPLIT`                                  |
//! | take off a prefix        | `SDBEGINS` `SDBEGINSX`                              |
//! | is there enough          | `SCHKBITS` `SCHKREFS` `SCHKBITREFS`                 |
//! | how much is left         | `SBITS` `SREFS` `SBITREFS` `SDEPTH`                 |
//!
//! # Comparing and measuring
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | is it empty              | `SEMPTY` `SDEMPTY` `SREMPTY`                        |
//! | compare bits             | `SDEQ` `SDLEXCMP` `SDFIRST`                         |
//! | prefix and suffix        | `SDPFX` `SDPPFX` `SDSFX` `SDPSFX`                   |
//! | count equal bits         | `SDCNTLEAD0` `SDCNTLEAD1` `SDCNTTRAIL0`             |
//! |                          | `SDCNTTRAIL1`                                       |
//! | depth and level          | `CDEPTH` `CDEPTHI` `CDEPTHIX` `CLEVEL` `CLEVELMASK` |
//! | hash by level            | `CHASHI` `CHASHIX`                                  |
//! | count a whole tree       | `CDATASIZE` `SDATASIZE`                             |
//!
//! `SDPFX` asks whether one slice opens another, `SDPPFX` whether it opens it
//! and is shorter; `SFX` asks the same of the end.
//!
//! # Written into the code
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | a cell                   | `PUSHREF` `PUSHREFSLICE` `PUSHREFCONT`              |
//! | a slice                  | `PUSHSLICE` `PUSHSLICE_REFS` `PUSHSLICE_LONG`       |
//! | a piece of code          | `PUSHCONT` `PUSHCONT_SHORT`                         |

use crate::{
    effect::{Control, Effect, HERE},
    layout::{
        Layout::{Cell, CodeRef},
        code, data, number,
    },
    value::{ANY, BUILDER, CELL, DICT, INT, NULL, SLICE},
};

ops! {
    /// Pushes an empty builder.
    NEWC = 0xC8, 8, "newc", [], () -> (BUILDER), is never_failing;
    /// Makes a cell out of a builder.
    ENDC = 0xC9, 8, "endc", [], (BUILDER) -> (CELL);
    /// The same. If the number on top is not zero, the cell is exotic.
    ENDXC = 0xCF23, 16, "endxc", [], (BUILDER, INT) -> (CELL);

    /// Stores a signed number of `n` bits. The builder is on top.
    STI = 0xCA, 8, "sti", [number(8).plus(1)], (INT, BUILDER) -> (BUILDER);
    /// The same, but the number is on top.
    STIR = 0xCF0A, 16, "stir", [number(8).plus(1)], (BUILDER, INT) -> (BUILDER);
    /// Like `STI`, encoded longer.
    STI_ALT = 0xCF08, 16, "sti_alt", [number(8).plus(1)], (INT, BUILDER) -> (BUILDER);
    /// Stores an unsigned number of `n` bits. The builder is on top.
    STU = 0xCB, 8, "stu", [number(8).plus(1)], (INT, BUILDER) -> (BUILDER);
    /// The same, but the number is on top.
    STUR = 0xCF0B, 16, "stur", [number(8).plus(1)], (BUILDER, INT) -> (BUILDER);
    /// Like `STU`, encoded longer.
    STU_ALT = 0xCF09, 16, "stu_alt", [number(8).plus(1)], (INT, BUILDER) -> (BUILDER);
    /// Stores a signed number. The count of bits is on top, the builder under
    /// it.
    STIX = 0xCF00, 16, "stix", [], (INT, BUILDER, INT) -> (BUILDER);
    /// The same, but the number lies over the builder.
    STIXR = 0xCF02, 16, "stixr", [], (BUILDER, INT, INT) -> (BUILDER);
    /// Stores an unsigned number. The count of bits is on top, the builder
    /// under it.
    STUX = 0xCF01, 16, "stux", [], (INT, BUILDER, INT) -> (BUILDER);
    /// The same, but the number lies over the builder.
    STUXR = 0xCF03, 16, "stuxr", [], (BUILDER, INT, INT) -> (BUILDER);

    /// Quiet `STI`.
    STIQ = 0xCF0C, 16, "stiq", [number(8).plus(1)];
    /// Quiet `STIR`.
    STIRQ = 0xCF0E, 16, "stirq", [number(8).plus(1)];
    /// Quiet `STU`.
    STUQ = 0xCF0D, 16, "stuq", [number(8).plus(1)];
    /// Quiet `STUR`.
    STURQ = 0xCF0F, 16, "sturq", [number(8).plus(1)];
    /// Quiet `STIX`.
    STIXQ = 0xCF04, 16, "stixq", [];
    /// Quiet `STIXR`.
    STIXRQ = 0xCF06, 16, "stixrq", [];
    /// Quiet `STUX`.
    STUXQ = 0xCF05, 16, "stuxq", [];
    /// Quiet `STUXR`.
    STUXRQ = 0xCF07, 16, "stuxrq", [];

    /// Stores a signed number in 4 bytes, the lowest first. The builder is on
    /// top.
    STILE4 = 0xCF28, 16, "stile4", [], (INT, BUILDER) -> (BUILDER);
    /// Stores an unsigned number in 4 bytes, the lowest first. The builder is
    /// on top.
    STULE4 = 0xCF29, 16, "stule4", [], (INT, BUILDER) -> (BUILDER);
    /// Stores a signed number in 8 bytes, the lowest first. The builder is on
    /// top.
    STILE8 = 0xCF2A, 16, "stile8", [], (INT, BUILDER) -> (BUILDER);
    /// Stores an unsigned number in 8 bytes, the lowest first. The builder is
    /// on top.
    STULE8 = 0xCF2B, 16, "stule8", [], (INT, BUILDER) -> (BUILDER);

    /// Stores coins: an unsigned number of up to 15 bytes, its length in bytes
    /// before it. The number is on top.
    STGRAMS = 0xFA02, 16, "stgrams", [], (BUILDER, INT) -> (BUILDER);
    /// The same for a signed number.
    STVARINT16 = 0xFA03, 16, "stvarint16", [], (BUILDER, INT) -> (BUILDER);
    /// Like `STGRAMS`, for a number of up to 31 bytes.
    STVARUINT32 = 0xFA06, 16, "stvaruint32", [], (BUILDER, INT) -> (BUILDER);
    /// The same for a signed number.
    STVARINT32 = 0xFA07, 16, "stvarint32", [], (BUILDER, INT) -> (BUILDER);

    /// Stores a cell as a reference. The builder is on top.
    STREF = 0xCC, 8, "stref", [], (CELL, BUILDER) -> (BUILDER);
    /// The same, encoded longer.
    STREF_ALT = 0xCF10, 16, "stref_alt", [], (CELL, BUILDER) -> (BUILDER);
    /// The same, but the cell is on top.
    STREFR = 0xCF14, 16, "strefr", [], (BUILDER, CELL) -> (BUILDER);
    /// Makes a cell out of a builder and stores it as a reference to the
    /// builder on top.
    STBREF = 0xCF11, 16, "stbref", [], (BUILDER, BUILDER) -> (BUILDER);
    /// The same, but the builder to store into is under the other.
    STBREFR = 0xCF15, 16, "stbrefr", [], (BUILDER, BUILDER) -> (BUILDER);
    /// The same as `STBREFR`, encoded shorter.
    ENDCST = 0xCD, 8, "endcst", [], (BUILDER, BUILDER) -> (BUILDER);
    /// Stores a cell written into the code as a reference.
    STREFCONST = 0xCF20, 16, "strefconst", [Cell], (BUILDER) -> (BUILDER);
    /// Stores two cells written into the code as references.
    STREF2CONST = 0xCF21, 16, "stref2const", [Cell, Cell], (BUILDER) -> (BUILDER);

    /// Stores all that a slice holds. The builder is on top.
    STSLICE = 0xCE, 8, "stslice", [], (SLICE, BUILDER) -> (BUILDER);
    /// The same, encoded longer.
    STSLICE_ALT = 0xCF12, 16, "stslice_alt", [], (SLICE, BUILDER) -> (BUILDER);
    /// The same, but the slice is on top.
    STSLICER = 0xCF16, 16, "stslicer", [], (BUILDER, SLICE) -> (BUILDER);
    /// Stores all that a builder holds into the builder on top.
    STB = 0xCF13, 16, "stb", [], (BUILDER, BUILDER) -> (BUILDER);
    /// The same, but the builder to store into is under the other.
    STBR = 0xCF17, 16, "stbr", [], (BUILDER, BUILDER) -> (BUILDER);
    /// Stores a slice written into the code, of up to 57 bits and three
    /// references.
    STSLICECONST = 0x19F, 9, "stsliceconst", [data(3, 2).refs(number(2))], (BUILDER) -> (BUILDER);

    /// Quiet `STREF`.
    STREFQ = 0xCF18, 16, "strefq", [], (CELL, BUILDER) -> (CELL, BUILDER) or (BUILDER);
    /// Quiet `STREFR`.
    STREFRQ = 0xCF1C, 16, "strefrq", [], (BUILDER, CELL) -> (BUILDER, CELL) or (BUILDER);
    /// Quiet `STBREF`.
    STBREFQ = 0xCF19, 16, "stbrefq", [], (BUILDER, BUILDER) -> (BUILDER, BUILDER) or (BUILDER);
    /// Quiet `STBREFR`.
    STBREFRQ = 0xCF1D, 16, "stbrefrq", [], (BUILDER, BUILDER) -> (BUILDER, BUILDER) or (BUILDER);
    /// Quiet `STSLICE`.
    STSLICEQ = 0xCF1A, 16, "stsliceq", [], (SLICE, BUILDER) -> (SLICE, BUILDER) or (BUILDER);
    /// Quiet `STSLICER`.
    STSLICERQ = 0xCF1E, 16, "stslicerq", [], (BUILDER, SLICE) -> (BUILDER, SLICE) or (BUILDER);
    /// Quiet `STB`.
    STBQ = 0xCF1B, 16, "stbq", [], (BUILDER, BUILDER) -> (BUILDER, BUILDER) or (BUILDER);
    /// Quiet `STBR`.
    STBRQ = 0xCF1F, 16, "stbrq", [], (BUILDER, BUILDER) -> (BUILDER, BUILDER) or (BUILDER);

    /// Stores an address given as a slice, if it is a standard one: 267 bits.
    /// The builder is on top.
    STSTDADDR = 0xFA52, 16, "ststdaddr", [], (SLICE, BUILDER) -> (BUILDER), since 12;
    /// The same, but null can be given: it is stored as two zeros.
    STOPTSTDADDR = 0xFA54, 16, "stoptstdaddr", [], (SLICE.or(NULL), BUILDER) -> (BUILDER), since 12;
    /// Quiet `STSTDADDR`. Any failure is `-1`.
    STSTDADDRQ = 0xFA53, 16, "ststdaddrq", [],
        (SLICE, BUILDER) -> (SLICE, BUILDER) or (BUILDER), since 12;
    /// Quiet `STOPTSTDADDR`. Any failure is `-1`.
    STOPTSTDADDRQ = 0xFA55, 16, "stoptstdaddrq", [],
        (ANY, BUILDER) -> (ANY, BUILDER) or (BUILDER), since 12;

    /// Stores so many zeros. How many is on top, the builder under it.
    STZEROES = 0xCF40, 16, "stzeroes", [], (BUILDER, INT) -> (BUILDER);
    /// Stores so many ones. How many is on top, the builder under it.
    STONES = 0xCF41, 16, "stones", [], (BUILDER, INT) -> (BUILDER);
    /// Stores the bit on top so many times. How many is under it, then the
    /// builder.
    STSAME = 0xCF42, 16, "stsame", [], (BUILDER, INT, INT) -> (BUILDER);

    /// Tells how many bits a builder holds.
    BBITS = 0xCF31, 16, "bbits", [], (BUILDER) -> (INT), is never_failing;
    /// Tells how many references a builder holds.
    BREFS = 0xCF32, 16, "brefs", [], (BUILDER) -> (INT), is never_failing;
    /// Tells both, the references on top.
    BBITREFS = 0xCF33, 16, "bbitrefs", [], (BUILDER) -> (INT, INT), is never_failing;
    /// Tells the depth of the cell it would make.
    BDEPTH = 0xCF30, 16, "bdepth", [], (BUILDER) -> (INT);
    /// Tells how many bits more it can hold.
    BREMBITS = 0xCF35, 16, "brembits", [], (BUILDER) -> (INT), is never_failing;
    /// Tells how many references more it can hold.
    BREMREFS = 0xCF36, 16, "bremrefs", [], (BUILDER) -> (INT), is never_failing;
    /// Tells both, the references on top.
    BREMBITREFS = 0xCF37, 16, "brembitrefs", [], (BUILDER) -> (INT, INT), is never_failing;

    /// Fails with exit code 8 if a builder cannot hold `n` bits more.
    BCHKBITS = 0xCF38, 16, "bchkbits", [number(8).plus(1)], (BUILDER) -> ();
    /// The same. How many is on top.
    BCHKBITS_VAR = 0xCF39, 16, "bchkbits_var", [], (BUILDER, INT) -> ();
    /// Fails with exit code 8 if a builder cannot hold so many references more.
    /// How many is on top.
    BCHKREFS = 0xCF3A, 16, "bchkrefs", [], (BUILDER, INT) -> ();
    /// Checks both, the number of references on top.
    BCHKBITREFS = 0xCF3B, 16, "bchkbitrefs", [], (BUILDER, INT, INT) -> ();
    /// Quiet `BCHKBITS`.
    BCHKBITSQ = 0xCF3C, 16, "bchkbitsq", [number(8).plus(1)], (BUILDER) -> (INT);
    /// Quiet `BCHKBITS_VAR`.
    BCHKBITSQ_VAR = 0xCF3D, 16, "bchkbitsq_var", [], (BUILDER, INT) -> (INT);
    /// Quiet `BCHKREFS`.
    BCHKREFSQ = 0xCF3E, 16, "bchkrefsq", [], (BUILDER, INT) -> (INT);
    /// Quiet `BCHKBITREFS`.
    BCHKBITREFSQ = 0xCF3F, 16, "bchkbitrefsq", [], (BUILDER, INT, INT) -> (INT);

    /// Opens a builder as a slice.
    BTOS = 0xCF50, 16, "btos", [], (BUILDER) -> (SLICE), since 12;

    /// Opens a cell as a slice.
    CTOS = 0xD0, 8, "ctos", [], (CELL) -> (SLICE);
    /// The same for an exotic cell too. On top goes `-1` if it is exotic, `0`
    /// if not.
    XCTOS = 0xD739, 16, "xctos", [], (CELL) -> (SLICE, INT);
    /// Puts in place of a library cell the cell it stands for. An ordinary cell
    /// stays.
    XLOAD = 0xD73A, 16, "xload", [], (CELL) -> (CELL);
    /// The same, with `-1` on top. If it cannot be done, gives only `0`.
    XLOADQ = 0xD73B, 16, "xloadq", [], (CELL) -> (CELL) or ();
    /// Drops a slice. Fails with exit code 9 if anything is left in it.
    ENDS = 0xD1, 8, "ends", [], (SLICE) -> ();

    /// Takes a signed number of `n` bits from a slice and puts the rest over
    /// it.
    LDI = 0xD2, 8, "ldi", [number(8).plus(1)], (SLICE) -> (INT, SLICE);
    /// The same, encoded longer.
    LDI_ALT = 0xD708, 16, "ldi_alt", [number(8).plus(1)], (SLICE) -> (INT, SLICE);
    /// Reads a signed number of `n` bits from a slice and drops the slice.
    PLDI = 0xD70A, 16, "pldi", [number(8).plus(1)], (SLICE) -> (INT);
    /// Takes an unsigned number of `n` bits from a slice and puts the rest over
    /// it.
    LDU = 0xD3, 8, "ldu", [number(8).plus(1)], (SLICE) -> (INT, SLICE);
    /// The same, encoded longer.
    LDU_ALT = 0xD709, 16, "ldu_alt", [number(8).plus(1)], (SLICE) -> (INT, SLICE);
    /// Reads an unsigned number of `n` bits from a slice and drops the slice.
    PLDU = 0xD70B, 16, "pldu", [number(8).plus(1)], (SLICE) -> (INT);
    /// Like `LDI`. The count of bits is on top of the slice.
    LDIX = 0xD700, 16, "ldix", [], (SLICE, INT) -> (INT, SLICE);
    /// Like `PLDI`. The count of bits is on top of the slice.
    PLDIX = 0xD702, 16, "pldix", [], (SLICE, INT) -> (INT);
    /// Like `LDU`. The count of bits is on top of the slice.
    LDUX = 0xD701, 16, "ldux", [], (SLICE, INT) -> (INT, SLICE);
    /// Like `PLDU`. The count of bits is on top of the slice.
    PLDUX = 0xD703, 16, "pldux", [], (SLICE, INT) -> (INT);
    /// Reads an unsigned number of `n` times 32 bits and puts it over the
    /// slice, which stays whole. Bits that are not there count as zeros.
    PLDUZ = 0x1AE2, 13, "plduz", [number(3).plus(1)], (SLICE) -> (SLICE, INT);

    /// Quiet `LDI`.
    LDIQ = 0xD70C, 16, "ldiq", [number(8).plus(1)], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDI`.
    PLDIQ = 0xD70E, 16, "pldiq", [number(8).plus(1)], (SLICE) -> (INT) or ();
    /// Quiet `LDU`.
    LDUQ = 0xD70D, 16, "lduq", [number(8).plus(1)], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDU`.
    PLDUQ = 0xD70F, 16, "plduq", [number(8).plus(1)], (SLICE) -> (INT) or ();
    /// Quiet `LDIX`.
    LDIXQ = 0xD704, 16, "ldixq", [], (SLICE, INT) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDIX`.
    PLDIXQ = 0xD706, 16, "pldixq", [], (SLICE, INT) -> (INT) or ();
    /// Quiet `LDUX`.
    LDUXQ = 0xD705, 16, "lduxq", [], (SLICE, INT) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDUX`.
    PLDUXQ = 0xD707, 16, "plduxq", [], (SLICE, INT) -> (INT) or ();

    /// Takes a signed number of 4 bytes, the lowest first, and puts the rest
    /// over it.
    LDILE4 = 0xD750, 16, "ldile4", [], (SLICE) -> (INT, SLICE);
    /// Reads a signed number of 4 bytes, the lowest first, and drops the slice.
    PLDILE4 = 0xD754, 16, "pldile4", [], (SLICE) -> (INT);
    /// Takes an unsigned number of 4 bytes, the lowest first, and puts the rest
    /// over it.
    LDULE4 = 0xD751, 16, "ldule4", [], (SLICE) -> (INT, SLICE);
    /// Reads an unsigned number of 4 bytes, the lowest first, and drops the
    /// slice.
    PLDULE4 = 0xD755, 16, "pldule4", [], (SLICE) -> (INT);
    /// Takes a signed number of 8 bytes, the lowest first, and puts the rest
    /// over it.
    LDILE8 = 0xD752, 16, "ldile8", [], (SLICE) -> (INT, SLICE);
    /// Reads a signed number of 8 bytes, the lowest first, and drops the slice.
    PLDILE8 = 0xD756, 16, "pldile8", [], (SLICE) -> (INT);
    /// Takes an unsigned number of 8 bytes, the lowest first, and puts the rest
    /// over it.
    LDULE8 = 0xD753, 16, "ldule8", [], (SLICE) -> (INT, SLICE);
    /// Reads an unsigned number of 8 bytes, the lowest first, and drops the
    /// slice.
    PLDULE8 = 0xD757, 16, "pldule8", [], (SLICE) -> (INT);

    /// Quiet `LDILE4`.
    LDILE4Q = 0xD758, 16, "ldile4q", [], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDILE4`.
    PLDILE4Q = 0xD75C, 16, "pldile4q", [], (SLICE) -> (INT) or ();
    /// Quiet `LDULE4`.
    LDULE4Q = 0xD759, 16, "ldule4q", [], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDULE4`.
    PLDULE4Q = 0xD75D, 16, "pldule4q", [], (SLICE) -> (INT) or ();
    /// Quiet `LDILE8`.
    LDILE8Q = 0xD75A, 16, "ldile8q", [], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDILE8`.
    PLDILE8Q = 0xD75E, 16, "pldile8q", [], (SLICE) -> (INT) or ();
    /// Quiet `LDULE8`.
    LDULE8Q = 0xD75B, 16, "ldule8q", [], (SLICE) -> (INT, SLICE) or (SLICE);
    /// Quiet `PLDULE8`.
    PLDULE8Q = 0xD75F, 16, "pldule8q", [], (SLICE) -> (INT) or ();

    /// Takes coins from a slice, as `STGRAMS` stores them, and puts the rest
    /// over them.
    LDGRAMS = 0xFA00, 16, "ldgrams", [], (SLICE) -> (INT, SLICE);
    /// The same for `STVARINT16`.
    LDVARINT16 = 0xFA01, 16, "ldvarint16", [], (SLICE) -> (INT, SLICE);
    /// The same for `STVARUINT32`.
    LDVARUINT32 = 0xFA04, 16, "ldvaruint32", [], (SLICE) -> (INT, SLICE);
    /// The same for `STVARINT32`.
    LDVARINT32 = 0xFA05, 16, "ldvarint32", [], (SLICE) -> (INT, SLICE);

    /// Takes a reference from a slice and puts the rest over it.
    LDREF = 0xD4, 8, "ldref", [], (SLICE) -> (CELL, SLICE);
    /// Takes a reference from a slice, opens it as a slice and puts it over the
    /// rest.
    LDREFRTOS = 0xD5, 8, "ldrefrtos", [], (SLICE) -> (SLICE, SLICE);
    /// Reads a reference by its number, from 0 to 3, and drops the slice.
    PLDREFIDX = 0x35D3, 14, "pldrefidx", [number(2)], (SLICE) -> (CELL);
    /// The same. The number is on top.
    PLDREFVAR = 0xD748, 16, "pldrefvar", [], (SLICE, INT) -> (CELL);

    /// Takes `n` bits from a slice, as a slice, and puts the rest over it.
    LDSLICE = 0xD6, 8, "ldslice", [number(8).plus(1)], (SLICE) -> (SLICE, SLICE);
    /// The same, encoded longer.
    LDSLICE_ALT = 0xD71C, 16, "ldslice_alt", [number(8).plus(1)], (SLICE) -> (SLICE, SLICE);
    /// The same. The count of bits is on top.
    LDSLICEX = 0xD718, 16, "ldslicex", [], (SLICE, INT) -> (SLICE, SLICE);
    /// Reads `n` bits from a slice, as a slice, and drops the rest.
    PLDSLICE = 0xD71D, 16, "pldslice", [number(8).plus(1)], (SLICE) -> (SLICE);
    /// The same. The count of bits is on top.
    PLDSLICEX = 0xD719, 16, "pldslicex", [], (SLICE, INT) -> (SLICE);
    /// Quiet `LDSLICE`.
    LDSLICEQ = 0xD71E, 16, "ldsliceq", [number(8).plus(1)], (SLICE) -> (SLICE, SLICE) or (SLICE);
    /// Quiet `LDSLICEX`.
    LDSLICEXQ = 0xD71A, 16, "ldslicexq", [], (SLICE, INT) -> (SLICE, SLICE) or (SLICE);
    /// Quiet `PLDSLICE`.
    PLDSLICEQ = 0xD71F, 16, "pldsliceq", [number(8).plus(1)], (SLICE) -> (SLICE) or ();
    /// Quiet `PLDSLICEX`.
    PLDSLICEXQ = 0xD71B, 16, "pldslicexq", [], (SLICE, INT) -> (SLICE) or ();

    /// Takes an address from a slice, as a slice, and puts the rest over it.
    LDMSGADDR = 0xFA40, 16, "ldmsgaddr", [], (SLICE) -> (SLICE, SLICE);
    /// The same, but only for a standard address: 267 bits.
    LDSTDADDR = 0xFA48, 16, "ldstdaddr", [], (SLICE) -> (SLICE, SLICE), since 12;
    /// The same, but two zeros give null.
    LDOPTSTDADDR = 0xFA50, 16, "ldoptstdaddr", [], (SLICE) -> (SLICE.or(NULL), SLICE), since 12;
    /// Quiet `LDMSGADDR`.
    LDMSGADDRQ = 0xFA41, 16, "ldmsgaddrq", [], (SLICE) -> (SLICE, SLICE) or (SLICE);
    /// Quiet `LDSTDADDR`.
    LDSTDADDRQ = 0xFA49, 16, "ldstdaddrq", [], (SLICE) -> (SLICE, SLICE) or (SLICE), since 12;
    /// Quiet `LDOPTSTDADDR`.
    LDOPTSTDADDRQ = 0xFA51, 16, "ldoptstdaddrq", [],
        (SLICE) -> (SLICE.or(NULL), SLICE) or (SLICE), since 12;

    /// Takes the zeros that a slice opens with. Gives how many there were, and
    /// the rest over it.
    LDZEROES = 0xD760, 16, "ldzeroes", [], (SLICE) -> (INT, SLICE);
    /// Takes the ones that a slice opens with. Gives how many there were, and
    /// the rest over it.
    LDONES = 0xD761, 16, "ldones", [], (SLICE) -> (INT, SLICE);
    /// The same for the bit given on top.
    LDSAME = 0xD762, 16, "ldsame", [], (SLICE, INT) -> (INT, SLICE);

    /// Leaves the first bits. How many is on top. The references are dropped.
    SDCUTFIRST = 0xD720, 16, "sdcutfirst", [], (SLICE, INT) -> (SLICE);
    /// Drops the first bits. How many is on top.
    SDSKIPFIRST = 0xD721, 16, "sdskipfirst", [], (SLICE, INT) -> (SLICE);
    /// Leaves the last bits. How many is on top. The references are dropped.
    SDCUTLAST = 0xD722, 16, "sdcutlast", [], (SLICE, INT) -> (SLICE);
    /// Drops the last bits. How many is on top.
    SDSKIPLAST = 0xD723, 16, "sdskiplast", [], (SLICE, INT) -> (SLICE);
    /// Skips some bits and leaves some of the next. How many to leave is on
    /// top, how many to skip under it. The references are dropped.
    SDSUBSTR = 0xD724, 16, "sdsubstr", [], (SLICE, INT, INT) -> (SLICE);

    /// Leaves the first bits and references. The number of references is on
    /// top, the number of bits under it.
    SCUTFIRST = 0xD730, 16, "scutfirst", [], (SLICE, INT, INT) -> (SLICE);
    /// Drops the first bits and references. The numbers lie the same way.
    SSKIPFIRST = 0xD731, 16, "sskipfirst", [], (SLICE, INT, INT) -> (SLICE);
    /// Leaves the last bits and references. The numbers lie the same way.
    SCUTLAST = 0xD732, 16, "scutlast", [], (SLICE, INT, INT) -> (SLICE);
    /// Drops the last bits and references. The numbers lie the same way.
    SSKIPLAST = 0xD733, 16, "sskiplast", [], (SLICE, INT, INT) -> (SLICE);
    /// Skips some bits and references and leaves some of the next. From the
    /// deepest up: bits and references to skip, bits and references to leave.
    SUBSLICE = 0xD734, 16, "subslice", [], (SLICE, INT, INT, INT, INT) -> (SLICE);
    /// Cuts a slice in two: the first bits and references, and the rest over
    /// them. The numbers lie as in `SCUTFIRST`.
    SPLIT = 0xD736, 16, "split", [], (SLICE, INT, INT) -> (SLICE, SLICE);
    /// Quiet `SPLIT`.
    SPLITQ = 0xD737, 16, "splitq", [], (SLICE, INT, INT) -> (SLICE, SLICE) or (SLICE);

    /// Takes off the bits written in the code. Fails with exit code 9 if the
    /// slice does not open with them.
    SDBEGINS = 0x35CA, 14, "sdbegins", [data(7, 3)], (SLICE) -> (SLICE);
    /// The same. The bits are given as a slice on top.
    SDBEGINSX = 0xD726, 16, "sdbeginsx", [], (SLICE, SLICE) -> (SLICE);
    /// Quiet `SDBEGINS`.
    SDBEGINSQ = 0x35CB, 14, "sdbeginsq", [data(7, 3)], (SLICE) -> (SLICE, INT);
    /// Quiet `SDBEGINSX`.
    SDBEGINSXQ = 0xD727, 16, "sdbeginsxq", [], (SLICE, SLICE) -> (SLICE, INT);

    /// Fails with exit code 9 if a slice has fewer bits than the number on top.
    SCHKBITS = 0xD741, 16, "schkbits", [], (SLICE, INT) -> ();
    /// Fails with exit code 9 if a slice has fewer references than the number
    /// on top.
    SCHKREFS = 0xD742, 16, "schkrefs", [], (SLICE, INT) -> ();
    /// Checks both, the number of references on top.
    SCHKBITREFS = 0xD743, 16, "schkbitrefs", [], (SLICE, INT, INT) -> ();
    /// Quiet `SCHKBITS`.
    SCHKBITSQ = 0xD745, 16, "schkbitsq", [], (SLICE, INT) -> (INT);
    /// Quiet `SCHKREFS`.
    SCHKREFSQ = 0xD746, 16, "schkrefsq", [], (SLICE, INT) -> (INT);
    /// Quiet `SCHKBITREFS`.
    SCHKBITREFSQ = 0xD747, 16, "schkbitrefsq", [], (SLICE, INT, INT) -> (INT);

    /// Tells how many bits a slice has.
    SBITS = 0xD749, 16, "sbits", [], (SLICE) -> (INT), is never_failing;
    /// Tells how many references a slice has.
    SREFS = 0xD74A, 16, "srefs", [], (SLICE) -> (INT), is never_failing;
    /// Tells both, the references on top.
    SBITREFS = 0xD74B, 16, "sbitrefs", [], (SLICE) -> (INT, INT), is never_failing;
    /// Tells the depth of the deepest cell a slice refers to, plus one. Without
    /// references it is zero.
    SDEPTH = 0xD764, 16, "sdepth", [], (SLICE) -> (INT);

    /// Is there nothing in a slice, neither bits nor references? `-1` if so,
    /// `0` if not.
    SEMPTY = 0xC700, 16, "sempty", [], (SLICE) -> (INT), is never_failing;
    /// Are there no bits in a slice? `-1` if so, `0` if not.
    SDEMPTY = 0xC701, 16, "sdempty", [], (SLICE) -> (INT), is never_failing;
    /// Are there no references in a slice? `-1` if so, `0` if not.
    SREMPTY = 0xC702, 16, "srempty", [], (SLICE) -> (INT), is never_failing;
    /// Is the first bit of a slice a one? `-1` if so, `0` if not.
    SDFIRST = 0xC703, 16, "sdfirst", [], (SLICE) -> (INT), is never_failing;

    /// Do two slices have the same bits? `-1` if so, `0` if not.
    SDEQ = 0xC705, 16, "sdeq", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Compares the bits of the lower slice with those of the top one: `-1` if
    /// it goes before, `0` if they are the same, `1` if it goes after.
    SDLEXCMP = 0xC704, 16, "sdlexcmp", [], (SLICE, SLICE) -> (INT), is never_failing;

    /// Does the lower slice open the top one? `-1` if so, `0` if not.
    SDPFX = 0xC708, 16, "sdpfx", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the top slice open the lower one? `-1` if so, `0` if not.
    SDPFXREV = 0xC709, 16, "sdpfxrev", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the lower slice open the top one and is shorter? `-1` if so, `0` if
    /// not.
    SDPPFX = 0xC70A, 16, "sdppfx", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the top slice open the lower one and is shorter? `-1` if so, `0` if
    /// not.
    SDPPFXREV = 0xC70B, 16, "sdppfxrev", [], (SLICE, SLICE) -> (INT), is never_failing;

    /// Does the lower slice end the top one? `-1` if so, `0` if not.
    SDSFX = 0xC70C, 16, "sdsfx", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the top slice end the lower one? `-1` if so, `0` if not.
    SDSFXREV = 0xC70D, 16, "sdsfxrev", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the lower slice end the top one and is shorter? `-1` if so, `0` if
    /// not.
    SDPSFX = 0xC70E, 16, "sdpsfx", [], (SLICE, SLICE) -> (INT), is never_failing;
    /// Does the top slice end the lower one and is shorter? `-1` if so, `0` if
    /// not.
    SDPSFXREV = 0xC70F, 16, "sdpsfxrev", [], (SLICE, SLICE) -> (INT), is never_failing;

    /// Tells how many zeros a slice opens with.
    SDCNTLEAD0 = 0xC710, 16, "sdcntlead0", [], (SLICE) -> (INT), is never_failing;
    /// Tells how many ones a slice opens with.
    SDCNTLEAD1 = 0xC711, 16, "sdcntlead1", [], (SLICE) -> (INT), is never_failing;
    /// Tells how many zeros a slice ends with.
    SDCNTTRAIL0 = 0xC712, 16, "sdcnttrail0", [], (SLICE) -> (INT), is never_failing;
    /// Tells how many ones a slice ends with.
    SDCNTTRAIL1 = 0xC713, 16, "sdcnttrail1", [], (SLICE) -> (INT), is never_failing;

    /// Tells the depth of a cell. Null has none, so it is zero.
    CDEPTH = 0xD765, 16, "cdepth", [], (DICT) -> (INT);
    /// Tells the depth of a cell at a level from 0 to 3.
    CDEPTHI = 0x35DB, 14, "cdepthi", [number(2)], (CELL) -> (INT), since 6;
    /// The same. The level is on top.
    CDEPTHIX = 0xD771, 16, "cdepthix", [], (CELL, INT) -> (INT), since 6;
    /// Tells the level of a cell.
    CLEVEL = 0xD766, 16, "clevel", [], (CELL) -> (INT), since 6;
    /// Tells the level mask of a cell.
    CLEVELMASK = 0xD767, 16, "clevelmask", [], (CELL) -> (INT), since 6;
    /// The hash of a cell at a level from 0 to 3.
    CHASHI = 0x35DA, 14, "chashi", [number(2)], (CELL) -> (INT), since 6;
    /// The same. The level is on top.
    CHASHIX = 0xD770, 16, "chashix", [], (CELL, INT) -> (INT), since 6;

    /// Counts what a cell holds with all the cells below it: cells, bits and
    /// references, the last on top. The same cell counts once. If there are
    /// more cells than the number on top allows, fails with exit code 8.
    CDATASIZE = 0xF941, 16, "cdatasize", [], (DICT, INT) -> (INT, INT, INT);
    /// The same for a slice. Its own cell does not count.
    SDATASIZE = 0xF943, 16, "sdatasize", [], (SLICE, INT) -> (INT, INT, INT);
    /// Quiet `CDATASIZE`.
    CDATASIZEQ = 0xF940, 16, "cdatasizeq", [], (DICT, INT) -> (INT, INT, INT) or ();
    /// Quiet `SDATASIZE`.
    SDATASIZEQ = 0xF942, 16, "sdatasizeq", [], (SLICE, INT) -> (INT, INT, INT) or ();

    /// Pushes a cell written into the code.
    PUSHREF = 0x88, 8, "pushref", [Cell], () -> (CELL), is never_failing;
    /// Pushes a cell written into the code, opened as a slice.
    PUSHREFSLICE = 0x89, 8, "pushrefslice", [Cell], () -> (SLICE);
    /// Pushes code that lies in a cell of its own.
    PUSHREFCONT = 0x8A, 8, "pushrefcont", [CodeRef],
        does Effect::Control(Control::PushCode(HERE));

    /// Pushes a slice written into the code, of up to 123 bits.
    PUSHSLICE = 0x8B, 8, "pushslice", [data(4, 4)], () -> (SLICE), is never_failing;
    /// Pushes a slice with one to four references, of up to 248 bits.
    PUSHSLICE_REFS = 0x8C, 8, "pushslice_refs", [data(5, 1).refs(number(2).plus(1))], () -> (SLICE),
        is never_failing;
    /// Pushes a slice with up to four references, as long as the cell allows.
    PUSHSLICE_LONG = 0x8D, 8, "pushslice_long", [data(7, 6).refs(number(3).within(0, 4))],
        () -> (SLICE), is never_failing;

    /// Pushes code of up to 15 bytes.
    PUSHCONT_SHORT = 0x9, 4, "pushcont_short", [code(4)],
        does Effect::Control(Control::PushCode(HERE));
    /// Pushes code of up to 127 bytes, with up to three references.
    PUSHCONT = 0x47, 7, "pushcont", [code(7).refs(number(2))],
        does Effect::Control(Control::PushCode(HERE));
}

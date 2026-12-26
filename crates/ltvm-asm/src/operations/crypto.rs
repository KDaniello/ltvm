//! Hashes, signatures and arithmetic on elliptic curves.
//!
//! A check of a signature answers `-1` if it is valid and `0` if not.
//!
//! # How to read a name
//!
//! | Part                     | Meaning                                             |
//! |--------------------------|-----------------------------------------------------|
//! | `HASH`, `SHA256`         | gives a hash as a 256-bit number                    |
//! | `C`, `S`, `B` after it   | hashes a cell, a slice, a builder                   |
//! | `U`, `S` after `CHKSIGN` | the signed data is a 256-bit number, a slice        |
//! | `HASHEXT`                | hashes several values joined together               |
//! | `R`, `A` after `HASHEXT` | joins them backwards, appends to a builder          |
//! | `P256`                   | the curve secp256r1                                 |
//! | `RIST255`                | points of the group Ristretto255                    |
//! | `Q` after `RIST255_`     | quiet: answers `0` for a bad point                  |
//! | `BLS`, `G1`, `G2`        | the curve BLS12-381 and its two groups              |
//!
//! # Families
//!
//! | Work                     | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | hash                     | `HASHCU` `HASHSU` `HASHBU` `SHA256U` `HASHEXT`      |
//! |                          | `HASHEXTR` `HASHEXTA` `HASHEXTAR`                   |
//! | check a signature        | `CHKSIGNU` `CHKSIGNS` `P256_CHKSIGNU`               |
//! |                          | `P256_CHKSIGNS`                                     |
//! | curve secp256k1          | `ECRECOVER` `SECP256K1_XONLY_PUBKEY_TWEAK_ADD`      |
//!
//! `CHKSIGNU` and `CHKSIGNS` check Ed25519. `HASHCU` hashes a cell, `HASHSU`
//! and `HASHBU` the cell a slice or a builder would make, `SHA256U` only the
//! bits of a slice.
//!
//! | Ristretto255             | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | points                   | `RIST255_ADD` `RIST255_SUB` `RIST255_MUL`           |
//! |                          | `RIST255_MULBASE` `RIST255_FROMHASH`                |
//! | check and constant       | `RIST255_VALIDATE` `RIST255_PUSHL`                  |
//! | quiet                    | `RIST255_QADD` `RIST255_QSUB` `RIST255_QMUL`        |
//! |                          | `RIST255_QMULBASE` `RIST255_QVALIDATE`              |
//!
//! | BLS12-381                | Instructions                                        |
//! |--------------------------|-----------------------------------------------------|
//! | signatures               | `BLS_VERIFY` `BLS_AGGREGATE`                        |
//! |                          | `BLS_FASTAGGREGATEVERIFY` `BLS_AGGREGATEVERIFY`     |
//! | points of G1             | `BLS_G1_ADD` `BLS_G1_SUB` `BLS_G1_NEG` `BLS_G1_MUL` |
//! |                          | `BLS_G1_MULTIEXP` `BLS_G1_ZERO` `BLS_G1_ISZERO`     |
//! |                          | `BLS_G1_INGROUP` `BLS_MAP_TO_G1`                    |
//! | points of G2             | `BLS_G2_ADD` `BLS_G2_SUB` `BLS_G2_NEG` `BLS_G2_MUL` |
//! |                          | `BLS_G2_MULTIEXP` `BLS_G2_ZERO` `BLS_G2_ISZERO`     |
//! |                          | `BLS_G2_INGROUP` `BLS_MAP_TO_G2`                    |
//! | both groups              | `BLS_PAIRING` `BLS_PUSHR`                           |
//!
//! `BLS_FASTAGGREGATEVERIFY` checks many keys under one message,
//! `BLS_AGGREGATEVERIFY` many keys, each with its own.

use crate::{
    effect::gathered,
    layout::number,
    value::{BUILDER, CELL, INT, SLICE, TUPLE},
};

ops! {
    /// The hash of a cell.
    HASHCU = 0xF900, 16, "hashcu", [], (CELL) -> (INT), is never_failing;
    /// The hash of the cell that a slice would make.
    HASHSU = 0xF901, 16, "hashsu", [], (SLICE) -> (INT);
    /// The hash of the cell that a builder would make.
    HASHBU = 0xF916, 16, "hashbu", [], (BUILDER) -> (INT), since 12;
    /// SHA-256 of the bits of a slice. They must make whole bytes.
    SHA256U = 0xF902, 16, "sha256u", [], (SLICE) -> (INT);
    /// Hashes slices and builders joined from the deepest up. How many is on
    /// top. The operand names the hash; 255 takes the name from the stack.
    HASHEXT = 0xF904, 16, "hashext", [number(8)],
        does gathered(&[], SLICE.or(BUILDER), &[INT.or(TUPLE)]), since 4;
    /// The same, joined from the top down.
    HASHEXTR = 0xF905, 16, "hashextr", [number(8)],
        does gathered(&[], SLICE.or(BUILDER), &[INT.or(TUPLE)]), since 4;
    /// Like `HASHEXT`, but appends the hash to a builder that lies under the
    /// values.
    HASHEXTA = 0xF906, 16, "hashexta", [number(8)],
        does gathered(&[BUILDER], SLICE.or(BUILDER), &[BUILDER]), since 4;
    /// Like `HASHEXTA`, joined from the top down.
    HASHEXTAR = 0xF907, 16, "hashextar", [number(8)],
        does gathered(&[BUILDER], SLICE.or(BUILDER), &[BUILDER]), since 4;

    /// Checks an Ed25519 signature of a 256-bit number. The key is on top, the
    /// signature under it.
    CHKSIGNU = 0xF910, 16, "chksignu", [], (INT, SLICE, INT) -> (INT);
    /// The same for the bits of a slice. They must make whole bytes.
    CHKSIGNS = 0xF911, 16, "chksigns", [], (SLICE, SLICE, INT) -> (INT);
    /// Like `CHKSIGNU`, on the curve secp256r1. The key is a slice.
    P256_CHKSIGNU = 0xF914, 16, "p256_chksignu", [], (INT, SLICE, SLICE) -> (INT), since 4;
    /// Like `CHKSIGNS`, on the curve secp256r1. The key is a slice.
    P256_CHKSIGNS = 0xF915, 16, "p256_chksigns", [], (SLICE, SLICE, SLICE) -> (INT), since 4;
    /// Finds the key that made a signature: its first byte, two coordinates
    /// and `-1` on top. If there is none, gives only `0`.
    ECRECOVER = 0xF912, 16, "ecrecover", [], (INT, INT, INT, INT) -> (INT, INT, INT) or (), since 4;
    /// Shifts a public key by a number. Answers as `ECRECOVER` does.
    SECP256K1_XONLY_PUBKEY_TWEAK_ADD = 0xF913, 16, "secp256k1_xonly_pubkey_tweak_add", [],
        (INT, INT) -> (INT, INT, INT) or (), since 9;

    /// Makes a point out of a 512-bit hash, given as two numbers.
    RIST255_FROMHASH = 0xF920, 16, "rist255_fromhash", [], (INT, INT) -> (INT), since 4;
    /// Fails with exit code 5 if a number is not a point.
    RIST255_VALIDATE = 0xF921, 16, "rist255_validate", [], (INT) -> (), since 4;
    /// Adds two points.
    RIST255_ADD = 0xF922, 16, "rist255_add", [], (INT, INT) -> (INT), since 4;
    /// Subtracts the top point from the one under it.
    RIST255_SUB = 0xF923, 16, "rist255_sub", [], (INT, INT) -> (INT), since 4;
    /// Multiplies a point by the number on top.
    RIST255_MUL = 0xF924, 16, "rist255_mul", [], (INT, INT) -> (INT), since 4;
    /// Multiplies the base point by a number.
    RIST255_MULBASE = 0xF925, 16, "rist255_mulbase", [], (INT) -> (INT), since 4;
    /// Pushes the order of the group.
    RIST255_PUSHL = 0xF926, 16, "rist255_pushl", [], () -> (INT), since 4;
    /// Tells whether a number is a point: `-1` or `0`.
    RIST255_QVALIDATE = 0xB7_F921, 24, "rist255_qvalidate", [], (INT) -> (INT), since 4;
    /// Adds two points, with `-1` over the sum. A bad point gives only `0`.
    RIST255_QADD = 0xB7_F922, 24, "rist255_qadd", [], (INT, INT) -> (INT) or (), since 4;
    /// Subtracts, with `-1` over the difference. A bad point gives only `0`.
    RIST255_QSUB = 0xB7_F923, 24, "rist255_qsub", [], (INT, INT) -> (INT) or (), since 4;
    /// Multiplies, with `-1` over the product. A bad point gives only `0`.
    RIST255_QMUL = 0xB7_F924, 24, "rist255_qmul", [], (INT, INT) -> (INT) or (), since 4;
    /// Multiplies the base point, with `-1` over the product. A bad number
    /// gives only `0`.
    RIST255_QMULBASE = 0xB7_F925, 24, "rist255_qmulbase", [], (INT) -> (INT) or (), since 4;

    /// Checks a signature. It is on top, the message and the key under it.
    BLS_VERIFY = 0xF9_3000, 24, "bls_verify", [], (SLICE, SLICE, SLICE) -> (INT), since 4;
    /// Joins signatures into one. How many is on top.
    BLS_AGGREGATE = 0xF9_3001, 24, "bls_aggregate", [], since 4;
    /// Checks a joint signature of one message by many keys.
    BLS_FASTAGGREGATEVERIFY = 0xF9_3002, 24, "bls_fastaggregateverify", [], since 4;
    /// Checks a joint signature by many keys, each of its own message.
    BLS_AGGREGATEVERIFY = 0xF9_3003, 24, "bls_aggregateverify", [], since 4;

    /// Adds two points of G1.
    BLS_G1_ADD = 0xF9_3010, 24, "bls_g1_add", [], (SLICE, SLICE) -> (SLICE), since 4;
    /// Subtracts the top point of G1 from the one under it.
    BLS_G1_SUB = 0xF9_3011, 24, "bls_g1_sub", [], (SLICE, SLICE) -> (SLICE), since 4;
    /// Negates a point of G1.
    BLS_G1_NEG = 0xF9_3012, 24, "bls_g1_neg", [], (SLICE) -> (SLICE), since 4;
    /// Multiplies a point of G1 by the number on top.
    BLS_G1_MUL = 0xF9_3013, 24, "bls_g1_mul", [], (SLICE, INT) -> (SLICE), since 4;
    /// Multiplies points of G1, each by its own number, and adds them up. How
    /// many is on top.
    BLS_G1_MULTIEXP = 0xF9_3014, 24, "bls_g1_multiexp", [], since 4;
    /// Pushes the zero point of G1.
    BLS_G1_ZERO = 0xF9_3015, 24, "bls_g1_zero", [], () -> (SLICE), since 4;
    /// Makes a point of G1 out of 48 bytes, an element of the field.
    BLS_MAP_TO_G1 = 0xF9_3016, 24, "bls_map_to_g1", [], (SLICE) -> (SLICE), since 4;
    /// Tells whether a slice is a point of G1: `-1` or `0`.
    BLS_G1_INGROUP = 0xF9_3017, 24, "bls_g1_ingroup", [], (SLICE) -> (INT), since 4;
    /// Tells whether a point of G1 is zero: `-1` or `0`.
    BLS_G1_ISZERO = 0xF9_3018, 24, "bls_g1_iszero", [], (SLICE) -> (INT), since 4;

    /// Adds two points of G2.
    BLS_G2_ADD = 0xF9_3020, 24, "bls_g2_add", [], (SLICE, SLICE) -> (SLICE), since 4;
    /// Subtracts the top point of G2 from the one under it.
    BLS_G2_SUB = 0xF9_3021, 24, "bls_g2_sub", [], (SLICE, SLICE) -> (SLICE), since 4;
    /// Negates a point of G2.
    BLS_G2_NEG = 0xF9_3022, 24, "bls_g2_neg", [], (SLICE) -> (SLICE), since 4;
    /// Multiplies a point of G2 by the number on top.
    BLS_G2_MUL = 0xF9_3023, 24, "bls_g2_mul", [], (SLICE, INT) -> (SLICE), since 4;
    /// Multiplies points of G2, each by its own number, and adds them up. How
    /// many is on top.
    BLS_G2_MULTIEXP = 0xF9_3024, 24, "bls_g2_multiexp", [], since 4;
    /// Pushes the zero point of G2.
    BLS_G2_ZERO = 0xF9_3025, 24, "bls_g2_zero", [], () -> (SLICE), since 4;
    /// Makes a point of G2 out of 96 bytes, two elements of the field.
    BLS_MAP_TO_G2 = 0xF9_3026, 24, "bls_map_to_g2", [], (SLICE) -> (SLICE), since 4;
    /// Tells whether a slice is a point of G2: `-1` or `0`.
    BLS_G2_INGROUP = 0xF9_3027, 24, "bls_g2_ingroup", [], (SLICE) -> (INT), since 4;
    /// Tells whether a point of G2 is zero: `-1` or `0`.
    BLS_G2_ISZERO = 0xF9_3028, 24, "bls_g2_iszero", [], (SLICE) -> (INT), since 4;

    /// Pairs points of G1 with points of G2, multiplies the results and tells
    /// whether that makes one. Does not check that the points are in the groups.
    BLS_PAIRING = 0xF9_3030, 24, "bls_pairing", [], since 4;
    /// Pushes the order of G1 and G2.
    BLS_PUSHR = 0xF9_3031, 24, "bls_pushr", [], () -> (INT), since 4;
}

//! The way an instruction is written down: once, on one line.
//!
//! ```text
//! THROWIFNOT = 0x1E5C, 13, "throwifnot", [number(11)];
//! constant     code    its  name          operands after
//!                      bits               the code
//! ```
//!
//! What it does to the stack comes next: what it takes and gives, the last one
//! on top, or the steps in which it moves values. Without that it is
//! [`Effect::Undescribed`](crate::Effect::Undescribed).
//!
//! ```text
//! SUB  = 0xA1, 8, "sub", [], (INT, INT) -> (INT);
//! LDU  = 0xD3, 8, "ldu", [number(8).plus(1)], (SLICE) -> (INT, SLICE);
//! SWAP = 0x01, 8, "swap", [], [swap(s(0), s(1))];
//! ```
//!
//! A quiet instruction tells both outcomes, `(SLICE) -> (INT, SLICE) or (SLICE)`.
//! The number that tells which one it was is not among them. An instruction that
//! is more than taking and giving names what it does:
//! `does go(When::Always, Way::Return)`.
//!
//! Then it is told what the instruction works with besides the stack, if there is
//! such a thing: `touches CONTEXT => NOTHING` reads the context and writes
//! nothing. If it never fails with values of the right kinds, that is told too:
//! `is never_failing`. More of it is in [`Touch`](crate::Touch).
//!
//! If not every version of the machine knows it, the first one that does
//! stands at the end: `since 4`.

macro_rules! effect {
    () => {
        $crate::effect::Effect::Undescribed
    };
    (($($take:expr),*) ($($give:expr),*)) => {
        $crate::effect::Effect::Fixed {
            takes: &[$($take),*],
            gives: &[$($give),*],
        }
    };
    (($($take:expr),*) ($($yes:expr),*) ($($no:expr),*)) => {
        $crate::effect::Effect::Either {
            takes: &[$($take),*],
            yes: &[$($yes),*],
            no: &[$($no),*],
        }
    };
    (does $effect:expr) => {
        $effect
    };
    ([$($step:expr),*]) => {
        $crate::effect::Effect::Moves(&[$($step),*])
    };
}

/// Turns each line into a constant and into an entry of the group's list.
macro_rules! ops {
    ($(
        $(#[$doc:meta])*
        $constant:ident = $code:literal, $bits:literal, $name:literal, [$($layout:expr),*]
            $(, ($($take:expr),*) -> ($($give:expr),*) $(or ($($no:expr),*))?)?
            $(, [$($step:expr),*])?
            $(, does $effect:expr)?
            $(, touches $reads:expr => $writes:expr)?
            $(, is $mark:ident)?
            $(, since $version:literal)?;
    )*) => {
        $(
            $(#[$doc])*
            pub const $constant: $crate::op::Op = {
                const ROW: $crate::op::Row = $crate::op::Row::new(
                    $code,
                    $bits,
                    $name,
                    &[$($layout),*],
                    effect!($(($($take),*) ($($give),*) $(($($no),*))?)? $([$($step),*])? $(does $effect)?),
                    $crate::op::Version(0 $(+ $version)?),
                )
                $(.touching($reads, $writes))?
                $(.$mark())?;
                $crate::op::Op::new(&ROW)
            };
        )*

        pub(super) const OPS: &[$crate::op::Op] = &[$($constant),*];
    };
}

//! The way an instruction is written down: once, on one line.
//!
//! ```text
//! THROWIFNOT = 0x1E5C, 13, "throwifnot", [number(11)];
//! constant     code    its  name          operands after
//!                      bits               the code
//! ```
//!
//! What it does to the stack comes next: how many values it takes and gives,
//! or the steps in which it moves them. Without that it is
//! [`Effect::Undescribed`](crate::Effect::Undescribed).
//!
//! ```text
//! SUB  = 0xA1, 8, "sub", [], 2 -> 1;
//! SWAP = 0x01, 8, "swap", [], [swap(s(0), s(1))];
//! ```
//!
//! A quiet instruction tells both outcomes, `1 -> 2 or 1`, and one that is
//! more than taking and giving names what it does: `does go(When::Always, Way::Return)`.
//!
//! If not every version of the machine knows it, the first one that does
//! stands at the end: `since 4`.

macro_rules! effect {
    () => {
        $crate::effect::Effect::Undescribed
    };
    ($takes:literal, $gives:literal) => {
        $crate::effect::Effect::Fixed {
            takes: $takes,
            gives: $gives,
        }
    };
    ($takes:literal, $yes:literal, $no:literal) => {
        $crate::effect::Effect::Either {
            takes: $takes,
            yes: $yes,
            no: $no,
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
            $(, $takes:literal -> $gives:literal $(or $no:literal)?)?
            $(, [$($step:expr),*])?
            $(, does $effect:expr)?
            $(, since $version:literal)?;
    )*) => {
        $(
            $(#[$doc])*
            pub const $constant: $crate::op::Op = $crate::op::Op::new(
                $code,
                $bits,
                $name,
                &[$($layout),*],
                effect!($($takes, $gives $(, $no)?)? $([$($step),*])? $(does $effect)?),
                $crate::op::Version(0 $(+ $version)?),
            );
        )*

        pub(super) const OPS: &[$crate::op::Op] = &[$($constant),*];
    };
}

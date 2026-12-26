//! What a value on the stack can be.
//!
//! The machine keeps values of seven kinds and looks at the kind of each one it
//! takes: `add` fails with exit code 7 if it gets a cell. Which kind a value is
//! cannot always be told before the contract runs. So a [`Type`] is a set of
//! kinds, and the wider it is, the less is known:
//!
//! ```text
//! int             a number, for sure
//! cell or null    a dictionary: an empty one is null
//! any             nothing is known
//! ```

use core::fmt;

// The rows of the table are read by eye, so there the types go by short names.
pub(crate) const INT: Type = Type::INT;
pub(crate) const CELL: Type = Type::CELL;
pub(crate) const SLICE: Type = Type::SLICE;
pub(crate) const BUILDER: Type = Type::BUILDER;
pub(crate) const TUPLE: Type = Type::TUPLE;
pub(crate) const CONT: Type = Type::CONT;
pub(crate) const NULL: Type = Type::NULL;
pub(crate) const DICT: Type = Type::DICT;
pub(crate) const ANY: Type = Type::ANY;

/// One kind or several.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Type(u8);

impl Type {
    /// A number of 257 bits, or `NaN`.
    pub const INT: Self = Self(1);
    pub const CELL: Self = Self(1 << 1);
    pub const SLICE: Self = Self(1 << 2);
    pub const BUILDER: Self = Self(1 << 3);
    pub const TUPLE: Self = Self(1 << 4);
    /// Code that can be run.
    pub const CONT: Self = Self(1 << 5);
    pub const NULL: Self = Self(1 << 6);
    /// A dictionary, or a cell that may be missing.
    pub const DICT: Self = Self::CELL.or(Self::NULL);
    pub const ANY: Self = Self((1 << 7) - 1);
    /// No kind at all: there is never such a value.
    pub const NEVER: Self = Self(0);

    /// What is of the one type or of the other.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// What is of both types at once.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Whether the kind is known for sure.
    #[must_use]
    pub const fn is_one(self) -> bool {
        self.0.is_power_of_two()
    }
}

impl fmt::Display for Type {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Self::ANY {
            return write!(out, "any");
        }
        if *self == Self::NEVER {
            return write!(out, "never");
        }
        let kinds = [
            (Self::INT, "int"),
            (Self::CELL, "cell"),
            (Self::SLICE, "slice"),
            (Self::BUILDER, "builder"),
            (Self::TUPLE, "tuple"),
            (Self::CONT, "cont"),
            (Self::NULL, "null"),
        ];
        let names = kinds
            .into_iter()
            .filter(|(kind, _)| self.and(*kind) == *kind);
        for (place, (_, name)) in names.enumerate() {
            let before = if place > 0 { " or " } else { "" };
            write!(out, "{before}{name}")?;
        }
        Ok(())
    }
}

/// The bits mean nothing to a reader, so the names are shown.
impl fmt::Debug for Type {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

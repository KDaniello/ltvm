//! Why bytes could not be read as a bag of cells, or a cell could not be made.
//!
//! Most errors mean that the bytes are damaged or are not a bag, and another
//! copy may help. Three mean that the bag may be whole but is not supported,
//! and another copy will not help: [`Error::RootCount`],
//! [`Error::AbsentCells`] and [`Error::StoredHashes`].

use core::fmt;

/// What was found and what was expected. Cells are named by their number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotABag,
    UnknownHeader,
    /// If the header itself is cut, at least this many are required.
    EndOfBytes {
        present: usize,
        required: usize,
    },
    ExtraBytes {
        count: usize,
    },
    WrongSize {
        stated: usize,
        found: usize,
    },
    WrongIndex {
        cell: usize,
    },
    WrongChecksum {
        stated: u32,
        found: u32,
    },
    RootCount {
        count: usize,
    },
    /// Cells that are referred to but left out of the bag.
    AbsentCells {
        count: usize,
    },
    NoSuchRoot {
        root: usize,
    },
    TooManyRefs {
        cell: usize,
    },
    TooManyBits {
        cell: usize,
    },
    StoredHashes {
        cell: usize,
    },
    WrongPadding {
        cell: usize,
    },
    WrongExotic {
        cell: usize,
    },
    WrongLevel {
        cell: usize,
    },
    WrongRef {
        cell: usize,
        target: usize,
    },
    TooDeep {
        cell: usize,
    },
}

impl fmt::Display for Error {
    #[expect(
        clippy::too_many_lines,
        reason = "a list of messages, one for each error"
    )]
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABag => write!(out, "the bytes do not open with b5ee9c72"),
            Self::UnknownHeader => write!(out, "the header breaks the format of a bag"),
            Self::EndOfBytes { present, required } => {
                write!(out, "{required} bytes are required, {present} are present")
            }
            Self::ExtraBytes { count } => write!(out, "{count} bytes are left after the end"),
            Self::WrongSize { stated, found } => {
                write!(
                    out,
                    "the cells take {found} bytes, the header says {stated}"
                )
            }
            Self::WrongIndex { cell } => write!(out, "the index is wrong about cell {cell}"),
            Self::WrongChecksum { stated, found } => {
                write!(
                    out,
                    "the checksum is {found:08x}, the bytes say {stated:08x}"
                )
            }
            Self::RootCount { count } => write!(out, "one root is expected, there are {count}"),
            Self::AbsentCells { count } => {
                write!(out, "{count} cells are absent, which is not supported")
            }
            Self::NoSuchRoot { root } => write!(out, "the root is cell {root}, there is none"),
            Self::TooManyRefs { cell } => write!(out, "cell {cell} has more than 4 references"),
            Self::TooManyBits { cell } => write!(out, "cell {cell} has more than 1023 bits"),
            Self::StoredHashes { cell } => {
                write!(out, "cell {cell} carries hashes, which are not supported")
            }
            Self::WrongPadding { cell } => write!(out, "cell {cell} does not mark its last bit"),
            Self::WrongExotic { cell } => {
                write!(out, "cell {cell} is exotic, but of no known shape")
            }
            Self::WrongLevel { cell } => {
                write!(
                    out,
                    "the level of cell {cell} does not follow from the cells below"
                )
            }
            Self::WrongRef { cell, target } => {
                write!(
                    out,
                    "cell {cell} refers to {target}, which is not a later cell"
                )
            }
            Self::TooDeep { cell } => write!(out, "cell {cell} is deeper than 1024"),
        }
    }
}

impl core::error::Error for Error {}

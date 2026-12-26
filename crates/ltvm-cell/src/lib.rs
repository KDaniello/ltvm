//! Cells of TON and the bytes they travel in.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bits;
mod cells;
mod dictionary;
mod error;
mod hash;
mod kind;
mod read;
mod slice;
mod tree;
mod write;

pub use bits::Bits;
pub use cells::{Builder, CELL_BITS_MAX, CELL_REFS_MAX, Cells};
pub use dictionary::{Dictionary, Entry, Limit, Line, read_dictionary, write_dictionary};
pub use error::Error;
pub use hash::Hash;
pub use kind::Kind;
pub use read::read;
pub use slice::{Slice, Span};
pub use tree::{Cell, CellId, Tree};
pub use write::write;

//! IR to commands.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod command;
mod emit;
mod error;
mod graph;
mod live;
mod loops;
mod module;
mod place;
mod shape;
mod stack;

pub use emit::emit;
pub use error::Error;

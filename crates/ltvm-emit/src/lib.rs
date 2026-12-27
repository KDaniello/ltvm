//! IR to commands.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod command;
mod emit;
mod error;
mod graph;
mod late;
mod live;
mod loops;
mod module;
mod native;
mod place;
mod shape;
mod stack;
mod subject;
mod trace;

pub use emit::emit;
pub use error::Error;

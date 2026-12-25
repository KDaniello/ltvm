//! Commands to IR.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod cells;
mod contract;
mod conts;
mod draft;
mod keep;
mod lift;
mod path;
mod run;
mod stack;
mod steer;
mod tidy;
mod unused;

pub use lift::lift;

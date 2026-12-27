//! The same contract for less gas.
//!
//! A pass takes a checked module and gives a draft, which is checked again. The
//! passes know nothing of each other:
//!
//! | Pass                  | What it saves                                       |
//! |-----------------------|-----------------------------------------------------|
//! | [`drop_unused`]       | work whose result nobody reads                      |
//! | [`skip_cells`]        | a cell that is made only to be opened or hashed     |
//! | [`ask_context`]       | opening the message for what the context tells too  |
//! | [`call_by_reference`] | the search for a function by its number             |
//! | [`enter_directly`]    | the same search for each message that comes         |
//!
//! # What to rely on
//!
//! - The contract ends with the same exit code, storage and messages. It does
//!   not spend the same gas, and one that looks at its gas can see that.
//! - Whoever asks a method by its number still finds it.
//! - No instruction is used that the given version of the machine does not know,
//!   unless the contract had it.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod calls;
mod cells;
mod context;
mod entry;
mod names;
mod unused;

pub use calls::call_by_reference;
pub use cells::skip_cells;
pub use context::ask_context;
pub use entry::enter_directly;
pub use unused::drop_unused;

use ltvm::{Draft, Module};
use ltvm_asm::Version;

/// Runs every pass and checks the module after each.
#[must_use]
pub fn optimize(module: Module, version: Version) -> Module {
    let module = check(drop_unused(module));
    let module = check(skip_cells(module, version));
    let module = check(ask_context(module, version));
    let module = check(call_by_reference(module));
    let module = check(enter_directly(module));
    check(drop_unused(module))
}

fn check(draft: Draft) -> Module {
    match draft.verify() {
        Ok(module) => module,
        Err(rejected) => panic!("a pass keeps a module right: {rejected}"),
    }
}

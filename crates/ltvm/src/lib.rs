//! The representation of a TON contract that every LTVM program shares.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod block;
mod data;
mod inst;
mod module;
mod print;

pub use block::{Block, BlockId, ErrorCode, Exit, ExitCode, Made, Reason, Target, Value, Way};
pub use data::{Cell, CellId, Data};
pub use inst::{Immediate, Inst};
pub use ltvm_asm::{Int, MethodId, Op, Register};
pub use ltvm_cell::{Bits, Kind};
pub use module::{Coverage, Function, FunctionId, Module};
pub use print::print;

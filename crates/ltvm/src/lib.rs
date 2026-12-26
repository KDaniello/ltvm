//! The representation of a TON contract that every LTVM program shares.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod block;
mod data;
mod fault;
mod flow;
mod inst;
mod module;
mod print;
mod signature;
mod verify;

pub use block::{Block, BlockId, ErrorCode, Exit, ExitCode, Made, Reason, Target, Value, Way};
pub use data::{Cell, CellId, Data, bottom_up};
pub use fault::{Fault, InstId, Place, Rejected, Rule, Spot};
pub use flow::Flow;
pub use inst::{Immediate, Inst};
pub use ltvm_asm::{Int, MethodId, Op, Register};
pub use ltvm_cell::{Bits, Kind};
pub use module::{Coverage, Draft, Function, FunctionId, Module};
pub use print::print;
pub use signature::{Below, Signature};

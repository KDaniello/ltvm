//! The representation of a TON contract that every LTVM program shares.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod block;
mod data;
mod fault;
mod flow;
mod infer;
mod inst;
mod known;
mod make;
mod memory;
mod module;
mod print;
mod shape;
mod signature;
mod term;
mod terms;
mod verify;

pub use block::{Block, BlockId, ErrorCode, Exit, ExitCode, Made, Reason, Target, Value, Way};
pub use data::{Cell, CellId, Data, bottom_up};
pub use fault::{Fault, InstId, Place, Rejected, Rule, Spot};
pub use flow::Flow;
pub use infer::{Clash, Types};
pub use inst::{Immediate, Inst};
pub use known::Condition;
pub use ltvm_asm::{Int, MethodId, Op, Register, Type};
pub use ltvm_cell::{Bits, Kind};
pub use module::{Coverage, Draft, Function, FunctionId, Module};
pub use print::{print, print_typed};
pub use signature::{Below, Signature};
pub use term::{Input, Inputs, Term, TermId};
pub use terms::{Call, CallId, Caller, Terms};

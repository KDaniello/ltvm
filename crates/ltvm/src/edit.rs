//! Writing code into a function without counting anything by hand.
//!
//! Every value and every block of a function has a number of its own. Whoever adds
//! code needs numbers that nobody has yet: a language that starts with an empty
//! function, and a pass that changes one from a contract.
//!
//! ```text
//! let mut code = Editor::new(&mut function);
//! let [left, right] = code.new_values();
//! let start = code.add_block(&[left, right]);
//! let [sum] = code.push(start, ADD, &[left, right], &[]);
//! code.end(start, Exit::Return(vec![sum]));
//! ```
//!
//! # The stack
//!
//! There is none here. Values are named, and where ways with different values
//! meet, a parameter of the block takes them. Which place on the stack each has is
//! found out when the code is written.
//!
//! # What to rely on
//!
//! - A number given here is not used anywhere else in the function.
//! - Nothing that was there changes, unless [`Editor::end`] or
//!   [`Editor::set_handler`] is called for its block.
//! - The code is not checked, for it is wrong until the last line is written.
//!   [`Draft::verify`](crate::Draft::verify) tells all that is wrong with it, a
//!   block without an end too.

use alloc::vec::Vec;
use core::array;

use ltvm_asm::{Int, Op, Operand, cell};

use crate::{
    block::{Block, BlockId, Exit, Target, Value},
    data::Data,
    inst::{Immediate, Inst},
    module::Function,
};

/// Writes code into a function, new or not, and gives numbers to what is new.
#[derive(Debug)]
pub struct Editor<'a> {
    function: &'a mut Function,
    /// No value has this number or a greater one.
    next: u32,
}

impl<'a> Editor<'a> {
    #[must_use]
    pub fn new(function: &'a mut Function) -> Self {
        let values = function.blocks.iter().flat_map(Block::makes);
        let next = values.map(|value| value.0.saturating_add(1)).max();
        Self {
            function,
            next: next.unwrap_or(0),
        }
    }

    /// A number for a value that something will make: a parameter or an
    /// instruction.
    pub fn new_value(&mut self) -> Value {
        let value = Value(self.next);
        self.next = self.next.saturating_add(1);
        value
    }

    pub fn new_values<const N: usize>(&mut self) -> [Value; N] {
        array::from_fn(|_| self.new_value())
    }

    /// A block without code. The first one of a function is where it starts.
    pub fn add_block(&mut self, params: &[Value]) -> BlockId {
        let id = BlockId(self.function.blocks.len());
        self.function.blocks.push(Block {
            params: params.to_vec(),
            body: Vec::new(),
            exit: Exit::Unreachable,
            handler: None,
        });
        id
    }

    /// Adds an instruction to the block, and gives what it makes. How many that
    /// is, the caller tells: `let [int, rest] = …`.
    pub fn push<const N: usize>(
        &mut self,
        block: BlockId,
        op: Op,
        args: &[Value],
        immediates: &[Immediate],
    ) -> [Value; N] {
        let results = self.new_values();
        let inst = Inst {
            op,
            args: args.to_vec(),
            results: results.to_vec(),
            immediates: immediates.to_vec(),
        };
        self.push_inst(block, inst);
        results
    }

    /// The same for an instruction that is put together elsewhere. Its results
    /// take their numbers from [`Editor::new_value`].
    pub fn push_inst(&mut self, block: BlockId, inst: Inst) {
        self.block(block).body.push(inst);
    }

    /// Pushes a number by the shortest instruction that holds it.
    pub fn number(&mut self, block: BlockId, number: Int) -> Value {
        let [value] = self.push(block, Op::pushing(number), &[], &[number.into()]);
        value
    }

    /// Pushes data that is written into the code.
    pub fn slice(&mut self, block: BlockId, data: Data) -> Value {
        let bits = Operand::Slice(ltvm_asm::Data {
            bits: data.bits.clone(),
            refs: Vec::new(),
        });
        let is_short = data.refs.is_empty() && cell::PUSHSLICE.misfit(&[bits]).is_none();
        let op = if is_short {
            cell::PUSHSLICE
        } else {
            cell::PUSHSLICE_LONG
        };
        let [value] = self.push(block, op, &[], &[data.into()]);
        value
    }

    /// Ends the block so, in place of the end that it had.
    pub fn end(&mut self, block: BlockId, exit: Exit) {
        self.block(block).exit = exit;
    }

    /// Sends the errors of the block there.
    pub fn set_handler(&mut self, block: BlockId, handler: Target) {
        self.block(block).handler = Some(handler);
    }

    fn block(&mut self, id: BlockId) -> &mut Block {
        let block = self.function.blocks.get_mut(id.0);
        block.expect("the block is one of this function")
    }
}

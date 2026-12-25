//! A contract taken apart into commands, the way the bytecode tells them.
//!
//! ```text
//! entry: body 0        methods: 0 is body 1
//!
//! body 0               body 1
//!   setcp 0              push2 s0, s1
//!   dictpushconst        leq
//!   dictigetjmpz         throwifnot 100
//!   throwarg 11          sub
//! ```
//!
//! Nothing here is worked out: every command and operand is written in the
//! cells. What lies on the stack, how many arguments a function takes and
//! where a jump leads is not known at this step.
//!
//! Bodies lie in one list and refer to each other by number. A piece of code
//! that is used in several places is therefore taken apart once.

use alloc::vec::Vec;

use ltvm_cell::{Bits, CellId, Cells};

use crate::{int::Int, layout::Layout, op::Op};

/// The code of a whole contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    /// The cells that commands take as data. There can be others among them.
    pub cells: Cells,
    pub bodies: Vec<Body>,
    /// Where every run of the contract starts.
    pub entry: BodyId,
    pub methods: Methods,
}

/// The method table of a contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Methods {
    /// All the code is understood, and nothing in it jumps by a table.
    Absent,
    /// The table is found. Cells of it that could not be read are in
    /// `unread`: a method behind them can still be called.
    Found {
        /// How long its keys are.
        key_bits: usize,
        methods: Vec<Method>,
        unread: Vec<CellId>,
    },
    /// The code was not understood far enough to tell whether there is one, or
    /// it jumps by a table in a way that no compiler does.
    Unknown,
}

/// The place of a body in its [`Code`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BodyId(pub usize);

/// One line of the method table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Method {
    pub number: MethodId,
    pub body: BodyId,
}

/// The number a method is called by. Zero receives internal messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MethodId(pub i32);

/// Commands that run one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    pub commands: Vec<Command>,
    pub end: End,
}

/// Bits and references that lie in the code itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    pub bits: Bits,
    pub refs: Vec<CellId>,
}

/// Why a body has no more commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// No bits and no references are left.
    Finished,
    /// The bits are read but a reference is left. The machine goes on there
    /// by itself: code that does not fit into one cell is written so. If
    /// several are left, it takes the first and never sees the others.
    Next(BodyId),
    /// The next bits are no known instruction. Where the one after them
    /// starts cannot be told, so reading stops. If the cell is exotic, there
    /// are no commands at all: a library cell holds the hash of the code.
    Unknown,
}

/// One instruction together with what is written into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub op: Op,
    pub operands: Vec<Operand>,
}

/// A part of a command, known before the contract runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    Number(Int),
    /// A place on the stack, counted from the top: `Stack(0)` is `s0`. It is
    /// below zero if the command has just copied values above the old top.
    Stack(i16),
    Register(Register),
    /// A cell that the command takes by reference, as data.
    Cell(CellId),
    /// The method table, taken by reference as data. What it holds is told in
    /// [`Code::methods`].
    Methods,
    /// Data written into the command.
    Slice(Data),
    /// Code written into the command or lying in a cell it refers to.
    Code(BodyId),
}

/// A control register: `Register(4)` is `c4`. There is no `c6`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Register(pub u8);

impl Command {
    /// How many bits it takes in the code. Of code that it carries, only the
    /// length is counted.
    #[must_use]
    pub fn bits(&self) -> usize {
        let parts = self.op.layout().iter().zip(&self.operands);
        let parts = parts.map(|(layout, operand)| match (layout, operand) {
            (Layout::Data(run), Operand::Slice(data)) => {
                let extra = usize::from(run.extra);
                let count = data.bits.count() + 1;
                let whole = count.saturating_sub(extra).div_ceil(8) * 8 + extra;
                whole + run.head_bits()
            }
            (Layout::Text, Operand::Slice(data)) => 4 + data.bits.count(),
            (Layout::Long, Operand::Number(number)) => 5 + 19 + long_steps(*number) * 8,
            (Layout::Code(run), _) => run.head_bits(),
            (layout, _) => layout.field().map_or(0, |field| usize::from(field.bits)),
        });
        usize::from(self.op.bits()) + parts.sum::<usize>()
    }
}

impl Register {
    /// Whether it holds data. The others, `c0` to `c3`, hold code that the
    /// machine goes to: to return, to fail, to call a method.
    #[must_use]
    pub fn holds_data(self) -> bool {
        self.0 >= 4
    }
}

/// How many bytes a long number takes over the shortest one.
fn long_steps(number: Int) -> usize {
    let over = number.bits().saturating_sub(19);
    usize::try_from(over.div_ceil(8)).expect("a number is short")
}

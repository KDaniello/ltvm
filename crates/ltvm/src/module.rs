//! One contract, taken apart into functions.
//!
//! A contract in the network is a tree of cells. Its code usually opens with
//! a method table that maps a number to a function. A [`Draft`] keeps that
//! split: a list of functions, each with its blocks and, if the table
//! lists it, its number.
//!
//! The numbers come from the bytecode and are never invented. Names are not
//! here, because the bytecode has none. Where the code is not understood, a
//! block ends with [`Exit::Unknown`]: everything before that point stays,
//! and so do the other functions.
//!
//! # Drafts and modules
//!
//! Anyone can build a [`Draft`] and change it: whoever lifts a contract, a
//! language, a pass that makes the code better. So it can hold nonsense, such as
//! a jump to a block that is not there. [`Draft::verify`] looks for that, and
//! only it makes a [`Module`]. What takes a module need not look again:
//!
//! ```text
//! lift ─> Draft ─ verify ─> Module ─> emit
//!           ^                 │
//!           └── into_draft ───┘      to change it
//! ```
//!
//! [`Exit::Unknown`]: crate::Exit::Unknown

use alloc::{collections::BTreeSet, vec, vec::Vec};

use ltvm_asm::{MethodId, context};

use crate::{
    block::{Block, ErrorCode, Exit, ExitCode},
    data::{Cell, CellId},
    edit::Editor,
    fault::Rejected,
    inst::Immediate,
    verify::find_faults,
};

/// What the network tells when a method is not there.
const NO_METHOD: ExitCode = ExitCode(11);

/// A whole contract that nobody has checked: every function found in its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The first one is the entry: every run of the contract starts there.
    pub functions: Vec<Function>,
    /// The cells that instructions and other cells refer to.
    pub cells: Vec<Cell>,
    pub coverage: Coverage,
}

/// A contract with every rule checked. What the rules are is told in
/// [`Rule`](crate::Rule).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module(Draft);

/// Whether every method of the contract is in its draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// The method table is read whole, or the contract has none.
    Full,
    /// The method table was not understood whole, so there may be others.
    Partial,
}

/// The place of a function in its [`Draft`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FunctionId(pub usize);

/// One function of a contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// None for the entry, and for code that is only called or used as a value.
    pub method: Option<MethodId>,
    /// Never empty: the first block is where the function starts.
    pub blocks: Vec<Block>,
}

impl Draft {
    /// A contract that has only an entry. It looks for the method that is asked
    /// for, and throws 11 if there is none, as all compilers of TON do.
    #[must_use]
    pub fn with_dispatcher() -> Self {
        let mut entry = Function {
            method: None,
            blocks: Vec::new(),
        };
        let mut editor = Editor::new(&mut entry);
        let number = editor.new_value();
        let start = editor.add_block(&[number]);
        let missing = editor.add_block(&[]);
        let [] = editor.push(start, context::SETCP, &[], &[0.into()]);
        let exit = Exit::Method {
            number,
            values: Vec::new(),
            missing: missing.with(&[]),
        };
        editor.end(start, exit);
        let (code, arg) = (ErrorCode::Known(NO_METHOD), Some(number));
        editor.end(missing, Exit::Throw { code, arg });
        Self {
            functions: vec![entry],
            cells: Vec::new(),
            coverage: Coverage::Full,
        }
    }

    /// Gives the place that the function has now.
    pub fn add_function(&mut self, function: Function) -> FunctionId {
        let id = FunctionId(self.functions.len());
        self.functions.push(function);
        id
    }

    /// Gives the place that the cell has now.
    pub fn add_cell(&mut self, cell: Cell) -> CellId {
        let id = CellId(self.cells.len());
        self.cells.push(cell);
        id
    }

    /// The first number from 1 on that no function has. A function that others
    /// call by it needs one, though nobody outside has to know it.
    #[must_use]
    pub fn free_method(&self) -> MethodId {
        let methods = self.functions.iter().filter_map(|function| function.method);
        let taken: BTreeSet<MethodId> = methods.collect();
        let mut free = (1..).map(MethodId).filter(|number| !taken.contains(number));
        free.next().expect("there are fewer functions than numbers")
    }

    /// Finds everything that is wrong, not only the first of it.
    pub fn verify(self) -> Result<Module, Rejected> {
        let faults = find_faults(&self);
        if faults.is_empty() {
            Ok(Module(self))
        } else {
            let draft = self;
            Err(Rejected { draft, faults })
        }
    }
}

impl Module {
    #[must_use]
    pub fn draft(&self) -> &Draft {
        &self.0
    }

    /// Gives it back to be changed. It must be checked again after that.
    #[must_use]
    pub fn into_draft(self) -> Draft {
        self.0
    }
}

impl Function {
    /// Whether it does nothing before it goes to a method. An entry like that
    /// only hands on what it gets, and `c3` holds it from the start.
    #[must_use]
    pub fn is_dispatcher(&self) -> bool {
        let [
            Block {
                params, body, exit, ..
            },
            ..,
        ] = self.blocks.as_slice()
        else {
            return false;
        };
        let Exit::Method { number, values, .. } = exit else {
            return false;
        };
        let is_whole = params.iter().eq(values.iter().chain([number]));
        is_whole && body.iter().all(|inst| inst.op == context::SETCP)
    }

    /// Every place where it names a function, itself too: to call it, to take its code
    /// as a value, or to go on with it after code that is not known.
    pub fn names_mut(&mut self) -> Vec<&mut FunctionId> {
        let mut names = Vec::new();
        for block in &mut self.blocks {
            let (last, then) = match &mut block.exit {
                Exit::Either { inst, .. } => (Some(inst), None),
                Exit::Run { then, .. } => (None, then.as_mut()),
                Exit::Return(_)
                | Exit::ReturnOnly(_)
                | Exit::ReturnAlt(_)
                | Exit::Throw { .. }
                | Exit::Jump(_)
                | Exit::Branch { .. }
                | Exit::Repeat { .. }
                | Exit::Method { .. }
                | Exit::Unreachable
                | Exit::Unknown { .. } => (None, None),
            };
            let insts = block.body.iter_mut().chain(last);
            let immediates = insts.flat_map(|inst| &mut inst.immediates);
            let called = immediates.filter_map(|immediate| match immediate {
                Immediate::Function(id) => Some(id),
                Immediate::Number(_)
                | Immediate::Register(_)
                | Immediate::Slice(_)
                | Immediate::Cell(_) => None,
            });
            names.extend(called.chain(then));
        }
        names
    }
}

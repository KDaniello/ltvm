//! The text of a [`Draft`] read back.
//!
//! What a text looks like is told in [`print`](crate::print). Every function here
//! reads what one function there has written:
//!
//! ```text
//! b1(v2) catch b4():          block: its values, its handler
//!     v3, v4 = ldu v2, 32     inst: results, name, inputs
//!     if v3 then b2() else b3()   exit
//! ```
//!
//! # What to rely on
//!
//! - What a checked module is printed as gives the same module again.
//! - Spaces and empty lines mean nothing, so a text can be written by hand.
//!   Numbers of functions, blocks and cells do: they are places, and each has to
//!   be the next one.
//! - Reading does not check the draft: a value that nobody makes is read as it
//!   stands. [`Draft::verify`] tells that.
//! - The types that [`print_typed`](crate::print_typed) shows are not read. They
//!   follow from the code, and a text could tell others.

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{fmt, iter::Enumerate, str::Lines};

use ltvm_asm::{Int, MethodId, Op, Register, all};
use ltvm_cell::{Bits, Kind};

use crate::{
    block::{Block, BlockId, ErrorCode, Exit, ExitCode, Reason, Target, Value},
    data::{Cell, CellId, Data},
    inst::{Immediate, Inst},
    module::{Coverage, Draft, Function, FunctionId},
};

/// Each of these is a word by itself.
const SIGNS: [char; 7] = ['(', ')', ',', ':', '=', '{', '}'];

/// Where a text could not be read, and what was wanted there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrongText {
    /// Counted from one, like the column.
    pub line: usize,
    pub column: usize,
    pub wanted: String,
}

type Read<T> = Result<T, WrongText>;

/// Goes over the text line by line.
struct Reader<'a> {
    lines: Enumerate<Lines<'a>>,
    ops: BTreeMap<&'static str, Op>,
    /// The number of the line that was read last.
    last: usize,
}

/// Goes over a line word by word.
struct Line<'a> {
    number: usize,
    text: &'a str,
    /// The word that is next, empty at the end of the line.
    word: &'a str,
    /// What comes after it.
    rest: &'a str,
}

/// What a line in a block is.
enum Step {
    Inst(Inst),
    Exit(Exit),
}

impl core::error::Error for WrongText {}

impl fmt::Display for WrongText {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            line,
            column,
            wanted,
        } = self;
        write!(out, "line {line}, column {column}: here should be {wanted}")
    }
}

impl<'a> Reader<'a> {
    /// The next line that has anything in it.
    fn next_line(&mut self) -> Option<Line<'a>> {
        let (place, text) = self.lines.find(|(_, text)| !text.trim().is_empty())?;
        self.last = place + 1;
        Some(Line::new(self.last, text))
    }

    /// The next line of something that has not ended yet.
    fn want_line(&mut self, wanted: &str) -> Read<Line<'a>> {
        self.next_line().ok_or_else(|| WrongText {
            line: self.last + 1,
            column: 1,
            wanted: wanted.to_string(),
        })
    }

    fn function(&mut self, mut line: Line<'a>, place: usize) -> Read<Function> {
        line.want("fn")?;
        line.want(&format!("f{place}"))?;
        let method = if line.eat("=") {
            line.want("method")?;
            Some(line.method()?)
        } else {
            None
        };
        line.want("{")?;
        line.end()?;
        let mut blocks = Vec::new();
        loop {
            let mut line = self.want_line("a block or `}`")?;
            if line.eat("}") {
                line.end()?;
                return Ok(Function { method, blocks });
            }
            blocks.push(self.block(line, blocks.len())?);
        }
    }

    fn block(&mut self, mut line: Line<'a>, place: usize) -> Read<Block> {
        line.want(&format!("b{place}"))?;
        let params = line.values_in_brackets()?;
        let handler = if line.eat("catch") {
            Some(line.target()?)
        } else {
            None
        };
        line.want(":")?;
        line.end()?;
        let mut body = Vec::new();
        loop {
            let mut line = self.want_line("the end of the block")?;
            let step = line.step(&self.ops)?;
            line.end()?;
            match step {
                Step::Inst(inst) => body.push(inst),
                Step::Exit(exit) => {
                    return Ok(Block {
                        params,
                        body,
                        exit,
                        handler,
                    });
                }
            }
        }
    }
}

impl<'a> Line<'a> {
    fn new(number: usize, text: &'a str) -> Self {
        let (word, rest) = split_word(text);
        Self {
            number,
            text,
            word,
            rest,
        }
    }

    fn wrong(&self, wanted: impl Into<String>) -> WrongText {
        let left = self.rest.len() + self.word.len();
        let before = self.text.len().checked_sub(left);
        let before = before.and_then(|end| self.text.get(..end));
        WrongText {
            line: self.number,
            column: before.map_or(0, |text| text.chars().count()) + 1,
            wanted: wanted.into(),
        }
    }

    fn skip(&mut self) {
        (self.word, self.rest) = split_word(self.rest);
    }

    /// Goes past the word if it is this one.
    fn eat(&mut self, word: &str) -> bool {
        let is_here = self.word == word;
        if is_here {
            self.skip();
        }
        is_here
    }

    fn want(&mut self, word: &str) -> Read<()> {
        if self.eat(word) {
            Ok(())
        } else {
            Err(self.wrong(format!("`{word}`")))
        }
    }

    fn end(&self) -> Read<()> {
        if self.word.is_empty() {
            Ok(())
        } else {
            Err(self.wrong("the end of the line"))
        }
    }

    /// Goes past the word if it means something here.
    fn read<T>(&mut self, wanted: &str, meaning: impl Fn(&str) -> Option<T>) -> Read<T> {
        let read = meaning(self.word).ok_or_else(|| self.wrong(wanted))?;
        self.skip();
        Ok(read)
    }

    fn cell(&mut self, place: usize) -> Read<Cell> {
        self.want(&format!("cell{place}"))?;
        self.want("=")?;
        let kind = if self.eat("library") {
            Kind::Library
        } else if self.eat("pruned") {
            self.want("branch")?;
            Kind::PrunedBranch
        } else if self.eat("merkle") {
            if self.eat("update") {
                Kind::MerkleUpdate
            } else {
                self.want("proof")?;
                Kind::MerkleProof
            }
        } else {
            Kind::Ordinary
        };
        let data = self.data()?;
        self.end()?;
        Ok(Cell { kind, data })
    }

    fn method(&mut self) -> Read<MethodId> {
        let number = |word: &str| Int::parse(word)?.to_i64()?.try_into().ok();
        self.read("the number of a method", number).map(MethodId)
    }

    fn value(&mut self) -> Read<Value> {
        self.read("a value", value_of)
    }

    /// One value or several.
    fn values(&mut self) -> Read<Vec<Value>> {
        let mut values = vec![self.value()?];
        while self.eat(",") {
            values.push(self.value()?);
        }
        Ok(values)
    }

    fn values_in_brackets(&mut self) -> Read<Vec<Value>> {
        self.want("(")?;
        if self.eat(")") {
            return Ok(Vec::new());
        }
        let values = self.values()?;
        self.want(")")?;
        Ok(values)
    }

    /// The values after `with`, if there are any.
    fn values_with(&mut self) -> Read<Vec<Value>> {
        if self.eat("with") {
            self.values()
        } else {
            Ok(Vec::new())
        }
    }

    fn target(&mut self) -> Read<Target> {
        let block = |word: &str| numbered(word, "b")?.try_into().ok();
        let block = self.read("a block", block).map(BlockId)?;
        let args = self.values_in_brackets()?;
        Ok(Target { block, args })
    }

    fn function(&mut self) -> Read<FunctionId> {
        let function = |word: &str| numbered(word, "f")?.try_into().ok();
        self.read("a function", function).map(FunctionId)
    }

    /// Bits and the cells they come with.
    fn data(&mut self) -> Read<Data> {
        let bits = self.read("bits", Bits::parse)?;
        let mut refs = Vec::new();
        while let Some(cell) = cell_of(self.word) {
            self.skip();
            refs.push(cell);
        }
        Ok(Data { bits, refs })
    }

    fn step(&mut self, ops: &BTreeMap<&'static str, Op>) -> Read<Step> {
        if let Some(exit) = self.exit(ops)? {
            return Ok(Step::Exit(exit));
        }
        let results = if value_of(self.word).is_some() {
            let results = self.values()?;
            self.want("=")?;
            results
        } else {
            Vec::new()
        };
        let mut inst = Inst {
            op: self.op(ops)?,
            args: Vec::new(),
            results,
            immediates: Vec::new(),
        };
        if !self.word.is_empty() && self.word != "then" {
            self.inputs(&mut inst)?;
        }
        if self.word != "then" {
            return Ok(Step::Inst(inst));
        }
        let [yes, no] = self.fork()?;
        Ok(Step::Exit(Exit::Either { inst, yes, no }))
    }

    fn op(&mut self, ops: &BTreeMap<&'static str, Op>) -> Read<Op> {
        self.read("an instruction or an exit", |word| ops.get(word).copied())
    }

    /// Values and then constants.
    fn inputs(&mut self, inst: &mut Inst) -> Read<()> {
        loop {
            match value_of(self.word) {
                Some(value) if inst.immediates.is_empty() => {
                    self.skip();
                    inst.args.push(value);
                }
                _ => inst.immediates.push(self.immediate()?),
            }
            if !self.eat(",") {
                return Ok(());
            }
        }
    }

    fn immediate(&mut self) -> Read<Immediate> {
        if self.word.starts_with("x{") {
            return self.data().map(Immediate::Slice);
        }
        self.read("a constant", |word| {
            let small = |prefix| numbered(word, prefix)?.try_into().ok();
            if let Some(register) = small("c") {
                Some(Immediate::Register(Register(register)))
            } else if let Some(cell) = cell_of(word) {
                Some(Immediate::Cell(cell))
            } else if let Some(function) = numbered(word, "f") {
                let place = function.try_into().ok()?;
                Some(Immediate::Function(FunctionId(place)))
            } else {
                Int::parse(word).map(Immediate::Number)
            }
        })
    }

    /// None if the line does not end the block, or if an instruction does.
    fn exit(&mut self, ops: &BTreeMap<&'static str, Op>) -> Read<Option<Exit>> {
        let exit = if self.eat("return") {
            self.returns()?
        } else if self.eat("throw") {
            self.throw()?
        } else if self.eat("unreachable") {
            Exit::Unreachable
        } else if self.eat("jump") {
            Exit::Jump(self.target()?)
        } else if self.eat("if") {
            let condition = self.value()?;
            let [yes, no] = self.fork()?;
            Exit::Branch { condition, yes, no }
        } else if self.eat("repeat") {
            self.repeat()?
        } else if self.eat("method") {
            self.enter_method()?
        } else if self.eat("run") {
            self.run()?
        } else if let Some(reason) = self.reason(ops)? {
            let values = self.values_with()?;
            Exit::Unknown { reason, values }
        } else {
            return Ok(None);
        };
        Ok(Some(exit))
    }

    fn returns(&mut self) -> Read<Exit> {
        let exit = if self.eat("only") {
            Exit::ReturnOnly
        } else if self.eat("alt") {
            Exit::ReturnAlt
        } else {
            Exit::Return
        };
        if self.word.is_empty() {
            return Ok(exit(Vec::new()));
        }
        self.values().map(exit)
    }

    fn throw(&mut self) -> Read<Exit> {
        let code = self.read("the code of an error", |word| {
            let known = || Int::parse(word)?.to_i64()?.try_into().ok();
            let value = value_of(word).map(ErrorCode::Value);
            value.or_else(|| known().map(ExitCode).map(ErrorCode::Known))
        })?;
        let arg = if self.eat("with") {
            Some(self.value()?)
        } else {
            None
        };
        Ok(Exit::Throw { code, arg })
    }

    /// `then` and `else`.
    fn fork(&mut self) -> Read<[Target; 2]> {
        self.want("then")?;
        let yes = self.target()?;
        self.want("else")?;
        Ok([yes, self.target()?])
    }

    fn repeat(&mut self) -> Read<Exit> {
        let count = self.value()?;
        self.want("in")?;
        let again = self.target()?;
        self.want("then")?;
        let after = self.target()?;
        Ok(Exit::Repeat {
            count,
            again,
            after,
        })
    }

    fn enter_method(&mut self) -> Read<Exit> {
        let number = self.value()?;
        let values = self.values_with()?;
        self.want("else")?;
        let missing = self.target()?;
        Ok(Exit::Method {
            number,
            values,
            missing,
        })
    }

    fn run(&mut self) -> Read<Exit> {
        let code = self.value()?;
        let values = self.values_with()?;
        let then = if self.eat("then") {
            Some(self.function()?)
        } else {
            None
        };
        Ok(Exit::Run { code, values, then })
    }

    /// Why the code of the block is not known further.
    fn reason(&mut self, ops: &BTreeMap<&'static str, Op>) -> Read<Option<Reason>> {
        let reason = if self.eat("undescribed") {
            Reason::UndescribedInstruction(self.op(ops)?)
        } else if self.eat("empty") {
            self.want("stack")?;
            Reason::EmptyStack
        } else if self.eat("too") {
            self.want("large")?;
            Reason::TooLarge
        } else if self.eat("unknown") {
            if self.eat("instruction") {
                Reason::UnknownInstruction
            } else {
                self.want("jump")?;
                Reason::UnknownJump
            }
        } else {
            return Ok(None);
        };
        Ok(Some(reason))
    }
}

/// Reads what [`print`](crate::print) has written.
pub fn parse(text: &str) -> Result<Draft, WrongText> {
    let mut reader = Reader {
        lines: text.lines().enumerate(),
        ops: all().map(|op| (op.name(), op)).collect(),
        last: 0,
    };
    let mut draft = Draft {
        functions: Vec::new(),
        cells: Vec::new(),
        coverage: Coverage::Full,
    };
    while let Some(mut line) = reader.next_line() {
        if draft.coverage == Coverage::Partial {
            return Err(line.wrong("the end of the text"));
        }
        if line.word == "unknown" {
            line.want("unknown")?;
            line.want("methods")?;
            line.end()?;
            draft.coverage = Coverage::Partial;
        } else if line.word == "fn" || !draft.functions.is_empty() {
            let function = reader.function(line, draft.functions.len())?;
            draft.functions.push(function);
        } else {
            draft.cells.push(line.cell(draft.cells.len())?);
        }
    }
    Ok(draft)
}

/// The first word and what comes after it. Bits are one word with their
/// brackets.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let ends = |sign: char| sign.is_whitespace() || SIGNS.contains(&sign);
    let end = if text.starts_with("x{") {
        text.find('}').map(|place| place + 1)
    } else if text.starts_with(SIGNS) {
        Some(1)
    } else {
        text.find(ends)
    };
    let split = end.and_then(|end| text.split_at_checked(end));
    split.unwrap_or((text, ""))
}

/// The number after such a letter.
fn numbered(word: &str, prefix: &str) -> Option<u64> {
    let digits = word.strip_prefix(prefix)?;
    let is_number = digits.bytes().all(|digit| digit.is_ascii_digit());
    digits.parse().ok().filter(|_| is_number)
}

fn value_of(word: &str) -> Option<Value> {
    numbered(word, "v")?.try_into().ok().map(Value)
}

fn cell_of(word: &str) -> Option<CellId> {
    numbered(word, "cell")?.try_into().ok().map(CellId)
}

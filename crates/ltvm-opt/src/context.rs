//! What the context tells of a message without opening it.
//!
//! A handler opens the cell of its message to learn who has sent it and whether
//! it came back, and goes past all that lies between. From version 11 on the
//! machine has the same at hand:
//!
//! ```text
//! v4 = ctos v2                     (gone)
//! v5, v6 = ldu v4, 4               (gone)
//! v7, v8 = ldmsgaddr v6            v7 = inmsg_src
//! v9 = pushint_4 1                 v9 = pushint_4 1
//! v10 = and v5, v9                 v10 = inmsg_bounced
//! if v10 then b1 else b2           if v10 then b1 else b2
//! ```
//!
//! # What to rely on
//!
//! - Only a function changes that every chain of calls reaches from the handler
//!   of messages between contracts. One from outside has another header.
//! - A function changes whole or not at all: what costs is to open the cell, so
//!   if it is needed for anything, nothing is saved.
//! - The header is taken to be right. The network has read it before the contract
//!   does, so reading it here never fails.
//! - The message tells a bounce by 1, the context by -1. Where more is asked than
//!   whether it is zero, the sign is turned.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use core::mem;

use ltvm::{
    CallId, Caller, Draft, Editor, Exit, Function, FunctionId, Immediate, Input, Inst, Made,
    MethodId, Module, Op, Register, Term, TermId, Terms, Value,
};
use ltvm_asm::{Parts, Version, arithmetic, cell, context, control, dictionary, tuple};

const FROM_INSIDE: MethodId = MethodId(0);
/// `c7`, whose first value is the context.
const GLOBALS: Register = Register(7);
/// The bits before the first field: a zero, then whether the message may take the
/// short way, whether it comes back on a failure, and whether it did.
const FLAGS: usize = 4;
const BOUNCE: usize = 2;
const BOUNCED: usize = 3;
/// The fields after them: what reads one, how many bits if that is not told by
/// itself, and what tells the same.
const FIELDS: [(Op, Option<i64>, Option<Op>); 8] = [
    (cell::LDMSGADDR, None, Some(context::INMSG_SRC)),
    (cell::LDMSGADDR, None, None),
    (cell::LDGRAMS, None, Some(context::INMSG_ORIGVALUE)),
    (dictionary::LDDICT, None, None),
    (cell::LDGRAMS, None, None),
    (cell::LDGRAMS, None, Some(context::INMSG_FWDFEE)),
    (cell::LDU, Some(64), Some(context::INMSG_LT)),
    (cell::LDU, Some(32), Some(context::INMSG_UTIME)),
];
/// All that a header is read with.
const READERS: [Op; 10] = [
    cell::CTOS,
    cell::LDU,
    cell::LDI,
    cell::PLDU,
    cell::LDSLICE,
    cell::SDSKIPFIRST,
    cell::LDMSGADDR,
    cell::LDGRAMS,
    dictionary::LDDICT,
    dictionary::SKIPDICT,
];
/// The place of the other coins among them. Most go past it without a look.
const EXTRA: usize = 3;
/// No header is read in more steps.
const STEPS_MAX: usize = 16;
/// These ask of their last value only whether it is zero.
const THROWS: [Op; 10] = [
    control::THROWIF_SHORT,
    control::THROWIF,
    control::THROWARGIF,
    control::THROWANYIF,
    control::THROWARGANYIF,
    control::THROWIFNOT_SHORT,
    control::THROWIFNOT,
    control::THROWARGIFNOT,
    control::THROWANYIFNOT,
    control::THROWARGANYIFNOT,
];

/// What a value is to the message.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// All of the header from this place on: a bit of the first four, or a field
    /// after them.
    Rest(usize),
    /// So many of the first bits, up to this one.
    Bits { last: usize, count: usize },
    /// A field that this instruction gives.
    Field(Op),
    /// One that the context does not tell.
    Other,
}

/// What stands for a value that the header has told.
#[derive(Clone, Copy)]
enum Stand {
    /// This instruction gives the same.
    Same(Op),
    /// This one gives -1 for 1.
    Turned(Op),
    /// Nothing does: the value is only handed on, or not even that.
    Nothing,
}

/// One function, and what its values are to the message.
struct Header<'a> {
    terms: &'a Terms,
    calls: Vec<CallId>,
    function: &'a Function,
    parts: BTreeMap<Value, Part>,
}

impl<'a> Header<'a> {
    fn new(terms: &'a Terms, calls: Vec<CallId>, function: &'a Function) -> Self {
        let mut header = Self {
            terms,
            calls,
            function,
            parts: BTreeMap::new(),
        };
        // What a call gives can be the same, but a call does more than that.
        let blocks = function.blocks.iter();
        let values = blocks.flat_map(|block| {
            let read = block.body.iter().filter(|inst| READERS.contains(&inst.op));
            block
                .params
                .iter()
                .chain(read.flat_map(|inst| &inst.results))
        });
        let parts = values.filter_map(|value| {
            let part = part_of(terms, header.term_of(*value)?)?;
            Some((*value, part))
        });
        header.parts = parts.collect();
        header
    }

    /// The term of the value, if it is the same for every chain of calls.
    fn term_of(&self, value: Value) -> Option<TermId> {
        let mut terms = self.calls.iter().map(|call| self.terms.of(*call, value));
        let first = terms.next()?;
        terms.all(|term| term == first).then_some(first)
    }

    /// What stands for each value that the header tells here. None if it is not
    /// read here, or if something is needed that only the cell has.
    fn find_stands(&self) -> Option<BTreeMap<Value, Stand>> {
        let blocks = &self.function.blocks;
        let insts = blocks.iter().flat_map(|block| &block.body);
        let read = insts.filter(|inst| self.is_header(inst));
        let read = read.flat_map(|inst| &inst.results);
        let mut stands: BTreeMap<Value, Stand> =
            read.map(|value| (*value, Stand::Nothing)).collect();
        if stands.is_empty() {
            return None;
        }
        let counted = find_counted(self.function);
        for (value, reader) in self.uses() {
            let (value, op) = match self.parts.get(&value) {
                None => continue,
                Some(Part::Rest(_) | Part::Other) => return None,
                Some(Part::Field(op)) => {
                    stands.insert(value, Stand::Same(*op));
                    continue;
                }
                Some(Part::Bits { last, count: 1 }) => (value, tells_bit(*last)?),
                Some(Part::Bits { last, count }) => {
                    let reader = reader?;
                    let bit = self.bit_of(reader, *last, *count)?;
                    (*reader.results.first()?, tells_bit(bit)?)
                }
            };
            let is_counted = counted.contains(&value);
            let stand = if is_counted {
                Stand::Turned(op)
            } else {
                Stand::Same(op)
            };
            stands.insert(value, stand);
        }
        Some(stands)
    }

    /// Whether the instruction reads the header.
    fn is_header(&self, inst: &Inst) -> bool {
        let mut results = inst.results.iter();
        !inst.results.is_empty() && results.all(|value| self.parts.contains_key(value))
    }

    /// Every value that is needed for something else than to read the header, and
    /// the instruction that needs it.
    fn uses(&self) -> Vec<(Value, Option<&'a Inst>)> {
        let mut uses = Vec::new();
        for block in &self.function.blocks {
            for inst in block.body.iter().filter(|inst| !self.is_header(inst)) {
                uses.extend(inst.args.iter().map(|arg| (*arg, Some(inst))));
            }
            uses.extend(block.exit.reads().into_iter().map(|value| (value, None)));
            for way in block.ways() {
                let target = self.function.blocks.get(way.target.block.0);
                let first = usize::from(way.made == Made::First);
                let params = target.into_iter().flat_map(|block| &block.params);
                let pairs = way.target.args.iter().zip(params.skip(first));
                // The rest of the header goes on to where more of it is read.
                let is_rest = |param| matches!(self.parts.get(param), Some(Part::Rest(_)));
                let pairs = pairs.filter(|(_, param)| !is_rest(*param));
                uses.extend(pairs.map(|(arg, _)| (*arg, None)));
            }
        }
        uses
    }

    /// The only one of these bits that the instruction leaves.
    fn bit_of(&self, inst: &Inst, last: usize, count: usize) -> Option<usize> {
        let mut masks = inst.args.iter().filter_map(|arg| self.number_of(*arg));
        let mask = masks.next().filter(|_| inst.op == arithmetic::AND)?;
        let place = (0..count).find(|place| mask == 1 << place)?;
        last.checked_sub(place)
    }

    fn number_of(&self, value: Value) -> Option<i64> {
        number_in(self.terms.term(self.term_of(value)?))
    }
}

/// Asks the context for what the message tells, in every function that needs
/// nothing else of its cell.
#[must_use]
pub fn ask_context(module: Module, version: Version) -> Draft {
    let told = FIELDS.iter().filter_map(|(_, _, op)| *op);
    let mut told = told.chain([context::INMSG_BOUNCE, context::INMSG_BOUNCED]);
    if told.any(|op| op.since() > version) || changes_context(module.draft()) {
        return module.into_draft();
    }
    let terms = Terms::find(&module);
    let functions = module.draft().functions.iter().enumerate();
    let found: Vec<Option<BTreeMap<Value, Stand>>> = functions
        .map(|(place, function)| {
            let calls = calls_of(&terms, module.draft(), FunctionId(place))?;
            Header::new(&terms, calls, function).find_stands()
        })
        .collect();
    let mut draft = module.into_draft();
    for (function, stands) in draft.functions.iter_mut().zip(found) {
        if let Some(stands) = stands {
            replace(function, &stands);
        }
    }
    draft
}

/// Whether some code puts another context in place of the first one.
fn changes_context(draft: &Draft) -> bool {
    let blocks = draft.functions.iter().flat_map(|function| &function.blocks);
    let mut insts = blocks.flat_map(|block| &block.body);
    insts.any(|inst| {
        let writes = inst.op.touch().writes.and(Parts::CONTEXT) != Parts::NOTHING;
        let is_known = match inst.immediates.as_slice() {
            [Immediate::Function(_)] => true,
            [Immediate::Register(register)] => inst.op == control::POPCTR && *register != GLOBALS,
            _ => false,
        };
        writes && !is_known
    })
}

/// Every chain of calls to the function. None if there is no chain, or one that
/// starts with something else than a message from another contract.
fn calls_of(terms: &Terms, draft: &Draft, id: FunctionId) -> Option<Vec<CallId>> {
    let all = terms.calls().iter().enumerate();
    let own = all.filter(|(_, call)| call.function == id);
    let calls: Vec<CallId> = own.map(|(place, _)| CallId(place)).collect();
    let is_inside = |call: &CallId| {
        let mut call = terms.calls().get(call.0);
        while let Some(Caller::Call(from, _)) = call.map(|call| call.caller) {
            call = terms.calls().get(from.0);
        }
        call.is_some_and(|call| {
            let first = draft.functions.get(call.function.0);
            let method = first.and_then(|function| function.method);
            call.caller == Caller::Message && method == Some(FROM_INSIDE)
        })
    };
    (!calls.is_empty() && calls.iter().all(is_inside)).then_some(calls)
}

/// What the term is to the message.
fn part_of(terms: &Terms, mut id: TermId) -> Option<Part> {
    let mut steps = Vec::new();
    while *terms.term(id) != Term::Input(Input::Message) {
        let Term::Result {
            op,
            immediates,
            args,
            index,
        } = terms.term(id)
        else {
            return None;
        };
        let number = match immediates.as_slice() {
            [Immediate::Number(number)] => number.to_i64(),
            _ => args.get(1).and_then(|arg| number_in(terms.term(*arg))),
        };
        steps.push((*op, number, *index));
        id = *args.first().filter(|_| steps.len() < STEPS_MAX)?;
    }
    let (first, _, _) = steps.pop()?;
    let mut part = (first == cell::CTOS).then_some(Part::Rest(0))?;
    for (op, number, index) in steps.into_iter().rev() {
        let Part::Rest(place) = part else { return None };
        part = if place < FLAGS {
            read_bits(place, op, number, index)
        } else {
            read_field(place, op, number, index)
        }?;
    }
    Some(part)
}

fn number_in(term: &Term) -> Option<i64> {
    if let Term::Number(number) = term {
        number.to_i64()
    } else {
        None
    }
}

/// What an instruction gives that reads so many bits from this one on.
fn read_bits(place: usize, op: Op, number: Option<i64>, index: usize) -> Option<Part> {
    let count = usize::try_from(number?).ok()?;
    let next = place + count;
    if count == 0 || next > FLAGS {
        return None;
    }
    let last = next - 1;
    let is_rest = op == cell::SDSKIPFIRST || index == 1;
    if [cell::LDU, cell::LDI, cell::LDSLICE, cell::SDSKIPFIRST].contains(&op) && is_rest {
        Some(Part::Rest(next))
    } else if [cell::LDU, cell::PLDU].contains(&op) {
        Some(Part::Bits { last, count })
    } else {
        [cell::LDI, cell::LDSLICE]
            .contains(&op)
            .then_some(Part::Other)
    }
}

/// What an instruction gives that reads the field at this place.
fn read_field(place: usize, op: Op, number: Option<i64>, index: usize) -> Option<Part> {
    let field = place - FLAGS;
    let (reader, bits, told) = *FIELDS.get(field)?;
    let next = Part::Rest(place + 1);
    if op == reader && number == bits {
        let value = told.map_or(Part::Other, Part::Field);
        return Some(if index == 0 { value } else { next });
    }
    let is_skip = op == dictionary::SKIPDICT || op == cell::SDSKIPFIRST && number == Some(1);
    (field == EXTRA && is_skip).then_some(next)
}

fn tells_bit(bit: usize) -> Option<Op> {
    match bit {
        BOUNCE => Some(context::INMSG_BOUNCE),
        BOUNCED => Some(context::INMSG_BOUNCED),
        _ => None,
    }
}

/// The values of which more is asked than whether they are zero.
fn find_counted(function: &Function) -> BTreeSet<Value> {
    let mut counted = BTreeSet::new();
    for block in &function.blocks {
        for inst in &block.body {
            let is_zero_asked = THROWS.contains(&inst.op)
                || inst.op == arithmetic::EQINT && inst.immediates == [Immediate::from(0)];
            let asked = usize::from(is_zero_asked);
            counted.extend(inst.args.iter().rev().skip(asked));
        }
        if !matches!(block.exit, Exit::Branch { .. }) {
            counted.extend(block.exit.reads());
        }
        counted.extend(block.ways().flat_map(|way| &way.target.args));
    }
    counted
}

/// Puts what stands for them in place of the instructions that made the values.
fn replace(function: &mut Function, stands: &BTreeMap<Value, Stand>) {
    let mut code = Editor::new(function);
    let spare: Vec<Value> = stands.iter().map(|_| code.new_value()).collect();
    let mut spare = spare.into_iter();
    let make = |op, args: &[Value], result: Value| Inst {
        op,
        args: args.to_vec(),
        results: vec![result],
        immediates: Vec::new(),
    };
    for block in &mut function.blocks {
        let mut body = Vec::new();
        for inst in mem::take(&mut block.body) {
            let is_kept = !inst.results.iter().any(|value| stands.contains_key(value));
            for value in &inst.results {
                match stands.get(value) {
                    None => {}
                    Some(Stand::Same(op)) => body.push(make(*op, &[], *value)),
                    Some(Stand::Turned(op)) => {
                        let turned = spare.next().expect("there is one for each value");
                        body.push(make(*op, &[], turned));
                        body.push(make(arithmetic::NEGATE, &[turned], *value));
                    }
                    Some(Stand::Nothing) => body.push(make(tuple::PUSHNULL, &[], *value)),
                }
            }
            if is_kept {
                body.push(inst);
            }
        }
        block.body = body;
    }
}

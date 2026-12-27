//! Cells that are made only to be opened or hashed.
//!
//! To make a cell costs 500 and to open it 100 more. From version 12 on the
//! machine does the same with what the cell would be made of:
//!
//! ```text
//! v2 = endc v1             (gone)
//! v3 = ctos v2             v3 = btos v1
//! v4 = hashcu v2           v4 = hashbu v1
//! v6 = hashsu v5           v7 = newc
//!                          v8 = stslice v5, v7
//!                          v6 = hashbu v8
//! ```
//!
//! The cell must be needed for nothing else: if it is stored, sent or handed on,
//! it has to be made anyway. `hashsu` makes one that nobody else can see.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use core::mem;

use ltvm::{Block, Draft, Editor, Function, Inst, Module, Op, Value};
use ltvm_asm::{Version, cell, crypto};

/// What reads a cell, and what reads a builder in the same way.
const SAME: [(Op, Op); 2] = [(cell::CTOS, cell::BTOS), (crypto::HASHCU, crypto::HASHBU)];

/// Leaves out cells that are only opened or hashed in the block that makes them.
#[must_use]
pub fn skip_cells(module: Module, version: Version) -> Draft {
    let mut draft = module.into_draft();
    if SAME.iter().any(|(_, op)| op.since() > version) {
        return draft;
    }
    for function in &mut draft.functions {
        let needless = find_needless(&function.blocks);
        if !needless.is_empty() {
            for block in &mut function.blocks {
                replace(block, &needless);
            }
        }
        hash_builders(function);
    }
    draft
}

/// Each cell that can be left out, and the builder that it is made of.
fn find_needless(blocks: &[Block]) -> BTreeMap<Value, Value> {
    let mut insts = blocks.iter().flat_map(|block| &block.body);
    if !insts.any(|inst| inst.op == cell::ENDC) {
        return BTreeMap::new();
    }
    let mut kept: BTreeSet<Value> = BTreeSet::new();
    let mut made: BTreeMap<Value, Value> = BTreeMap::new();
    let mut read: BTreeSet<Value> = BTreeSet::new();
    for block in blocks {
        kept.extend(block.exit.reads());
        kept.extend(block.ways().flat_map(|way| way.target.args.clone()));
        let mut own: BTreeSet<Value> = BTreeSet::new();
        for inst in &block.body {
            for arg in &inst.args {
                let is_same = SAME.iter().any(|(op, _)| *op == inst.op);
                if is_same && own.contains(arg) {
                    read.insert(*arg);
                } else {
                    kept.insert(*arg);
                }
            }
            if let (true, [builder], [cell]) = (
                inst.op == cell::ENDC,
                inst.args.as_slice(),
                inst.results.as_slice(),
            ) {
                own.insert(*cell);
                made.insert(*cell, *builder);
            }
        }
    }
    // One that nobody reads is none of these: making it can fail.
    made.retain(|cell, _| read.contains(cell) && !kept.contains(cell));
    made
}

fn replace(block: &mut Block, needless: &BTreeMap<Value, Value>) {
    let is_gone = |results: &Vec<Value>| results.iter().any(|cell| needless.contains_key(cell));
    block.body.retain(|inst| !is_gone(&inst.results));
    for inst in &mut block.body {
        let builder = inst.args.first().and_then(|cell| needless.get(cell));
        let same = SAME.iter().find(|(op, _)| *op == inst.op);
        if let (Some(builder), Some((_, op))) = (builder, same) {
            inst.op = *op;
            inst.args = [*builder].into();
        }
    }
}

/// Hashes what a slice holds without a cell made of it. A new builder has room for
/// any slice, so this cannot fail where the other did not.
fn hash_builders(function: &mut Function) {
    let insts = function.blocks.iter().flat_map(|block| &block.body);
    let count = insts.filter(|inst| inst.op == crypto::HASHSU).count();
    if count == 0 {
        return;
    }
    let mut code = Editor::new(function);
    let spare: Vec<[Value; 2]> = (0..count).map(|_| code.new_values()).collect();
    let mut spare = spare.into_iter();
    let make = |op, args: Vec<Value>, results: Vec<Value>| Inst {
        op,
        args,
        results,
        immediates: Vec::new(),
    };
    for block in &mut function.blocks {
        let mut body = Vec::new();
        for inst in mem::take(&mut block.body) {
            if inst.op == crypto::HASHSU
                && let [slice] = *inst.args.as_slice()
                && let Some([empty, full]) = spare.next()
            {
                body.push(make(cell::NEWC, vec![], vec![empty]));
                body.push(make(cell::STSLICE, vec![slice, empty], vec![full]));
                body.push(make(crypto::HASHBU, vec![full], inst.results));
            } else {
                body.push(inst);
            }
        }
        block.body = body;
    }
}

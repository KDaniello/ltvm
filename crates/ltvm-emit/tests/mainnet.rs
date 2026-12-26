//! Contracts that run in the network, taken through every step and back.
//!
//! `mainnet.tsv` tells of each whether all of it can be written again. Where
//! that changes, the table must change with it: `no` to `yes` when `lift`
//! learns something, and never the other way.

use std::{fs, path::PathBuf, thread};

use ltvm_asm::{assemble, disassemble};
use ltvm_cell::{CellId, Tree, read, write};
use ltvm_emit::emit;
use ltvm_lift::lift;

struct Contract {
    name: String,
    /// Whether the whole of it comes back from the IR.
    is_rebuilt: bool,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn contracts() -> Vec<Contract> {
    let table = fs::read_to_string(fixtures().join("mainnet.tsv")).expect("the table is there");
    let lines = table.lines().skip(1).map(|line| {
        let mut columns = line.split('\t');
        let name = columns.next().expect("a name").to_owned();
        let is_rebuilt = columns.nth(1).expect("yes or no") == "yes";
        Contract { name, is_rebuilt }
    });
    lines.collect()
}

fn tree(name: &str) -> Tree {
    let path = fixtures().join("mainnet").join(format!("{name}.boc"));
    let bytes = fs::read(path).expect("every contract of the table has a file");
    read(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Does the same with every contract, on several threads at once.
fn for_each(check: fn(&Contract)) {
    let contracts = contracts();
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let share = contracts.len().div_ceil(threads).max(1);
    // Large contracts stand next to each other, so each thread takes every
    // n-th one.
    thread::scope(|scope| {
        for first in 0..contracts.len().div_ceil(share) {
            let own = contracts
                .iter()
                .skip(first)
                .step_by(contracts.len().div_ceil(share));
            scope.spawn(move || own.for_each(check));
        }
    });
}

/// Whether two trees hold the same, in whatever order their cells lie.
fn is_same(one: &Tree, other: &Tree) -> bool {
    let mut left: Vec<(CellId, CellId)> = vec![(one.root(), other.root())];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(pair) = left.pop() {
        if !seen.insert(pair) {
            continue;
        }
        let (one, other) = (one.cell(pair.0), other.cell(pair.1));
        let is_equal = one.kind() == other.kind()
            && one.bits() == other.bits()
            && one.data() == other.data()
            && one.refs().len() == other.refs().len();
        if !is_equal {
            return false;
        }
        left.extend(one.refs().iter().copied().zip(other.refs().iter().copied()));
    }
    true
}

#[test]
fn commands_of_a_contract_are_put_into_the_same_cells() {
    for_each(|Contract { name, .. }| {
        let code = disassemble(tree(name));
        // The keys of its table are of a length that is not described.
        if name == "TegroPool" {
            assert!(assemble(&code).is_err(), "{name}");
            return;
        }
        let again = assemble(&code).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(is_same(&again, &tree(name)), "{name}");
    });
}

#[test]
fn a_contract_comes_back_from_the_ir_as_the_table_tells() {
    for_each(|Contract { name, is_rebuilt }| {
        let draft = lift(&disassemble(tree(name)));
        let module = draft.verify();
        let module = module.unwrap_or_else(|rejected| panic!("{name}: {rejected}"));
        match emit(&module) {
            Ok(code) => {
                assert!(is_rebuilt, "{name} is rebuilt now: tell so in the table");
                let tree = assemble(&code).unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(read(&write(&tree)).is_ok(), "{name}");
            }
            Err(error) => assert!(!is_rebuilt, "{name}: {error}"),
        }
    });
}

//! Contracts that run in the network, after all passes.
//!
//! `mainnet.tsv` tells of each whether all of it can be written again, and the passes
//! must not change that.

use std::{fs, path::PathBuf, thread};

use ltvm_asm::{Version, assemble, disassemble};
use ltvm_cell::{Tree, read, write};
use ltvm_emit::emit;
use ltvm_lift::lift;
use ltvm_opt::optimize;

/// The version of the machine that the network runs.
const NOW: Version = Version(13);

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

#[test]
fn a_contract_that_can_be_written_can_be_written_after_all_passes() {
    for_each(|Contract { name, is_rebuilt }| {
        let draft = lift(&disassemble(tree(name)));
        let module = draft.verify().expect("what is lifted is right");
        match emit(&optimize(module, NOW)) {
            Ok(code) => {
                assert!(is_rebuilt, "{name}");
                let tree = assemble(&code).unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(read(&write(&tree)).is_ok(), "{name}");
            }
            Err(error) => assert!(!is_rebuilt, "{name}: {error}"),
        }
    });
}

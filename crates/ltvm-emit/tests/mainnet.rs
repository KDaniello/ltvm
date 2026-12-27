//! Contracts that run in the network, taken through every step and back.
//!
//! `mainnet.tsv` tells of each whether all of it can be written again. Where
//! that changes, the table must change with it: `no` to `yes` when `lift`
//! learns something, and never the other way.

use ltvm_asm::{assemble, disassemble};
use ltvm_cell::{CellId, Tree, read, write};
use ltvm_emit::emit;
use ltvm_fixtures::{Contract, for_each};
use ltvm_lift::lift;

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
    for_each(|Contract { name, tree, .. }| {
        let code = disassemble(tree.clone());
        // The keys of its table are of a length that is not described.
        if name == "TegroPool" {
            assert!(assemble(&code).is_err(), "{name}");
            return;
        }
        let again = assemble(&code).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(is_same(&again, tree), "{name}");
    });
}

#[test]
fn a_contract_comes_back_from_the_ir_as_the_table_tells() {
    for_each(|contract| {
        let Contract {
            name,
            is_rebuilt,
            tree,
        } = contract;
        let draft = lift(&disassemble(tree.clone()));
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

//! Real contracts, read and compared with what the C++ tools of TON say.

use std::{collections::BTreeSet, fs, path::PathBuf};

use ltvm_cell::{Cell, Tree, read};

/// One line of `contracts.tsv`. The counts come from the C++ tools.
struct Contract {
    name: String,
    cells: usize,
    bits: usize,
    refs: usize,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn contracts() -> Vec<Contract> {
    let table = fs::read_to_string(fixtures().join("contracts.tsv")).expect("the table is there");
    table.lines().skip(1).map(contract).collect()
}

fn contract(line: &str) -> Contract {
    let mut columns = line.split('\t');
    let name = columns.next().expect("a name").to_owned();
    let mut count = || {
        let column = columns.next().expect("a count");
        column.parse().expect("a count is a number")
    };
    Contract {
        name,
        cells: count(),
        bits: count(),
        refs: count(),
    }
}

fn read_contract(name: &str) -> Tree {
    let path = fixtures().join("contracts").join(format!("{name}.boc"));
    let bytes = fs::read(path).expect("every contract of the table has a file");
    read(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn every_contract_has_the_cells_that_ton_sees() {
    for contract in contracts() {
        let name = &contract.name;
        let tree = read_contract(name);
        let bits: usize = tree.cells().iter().map(Cell::bits).sum();
        let refs: usize = tree.cells().iter().map(|cell| cell.refs().len()).sum();
        assert_eq!(tree.cells().len(), contract.cells, "cells of {name}");
        assert_eq!(bits, contract.bits, "bits of {name}");
        assert_eq!(refs, contract.refs, "references of {name}");
    }
}

#[test]
fn the_table_names_every_file() {
    let files: BTreeSet<String> = fs::read_dir(fixtures().join("contracts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    let named: BTreeSet<String> = contracts().into_iter().map(|line| line.name).collect();
    assert_eq!(files, named);
    assert!(!files.is_empty());
}

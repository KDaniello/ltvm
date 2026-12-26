//! The hash of the root covers every cell, so one that is right proves all.

use std::{fs, path::PathBuf};

use ltvm_cell::{Bits, Builder, CellId, Cells, Kind, Tree, read};

const EMPTY: &str = "96A296D224F285C67BEE93C30F8A309157F0DAA35DC5B87E410B78630A09CFC7";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// The names of the contracts of a table and the hashes that TON tells of them.
fn told(table: &str, column: usize) -> Vec<(String, String)> {
    let table = fs::read_to_string(fixtures().join(table)).expect("the table is there");
    let lines = table.lines().skip(1).map(|line| {
        let mut columns = line.split('\t');
        let name = columns.next().expect("a name").to_owned();
        let hash = columns.nth(column - 1).expect("a hash");
        (name, hash.to_uppercase())
    });
    lines.collect()
}

fn root_hash(tree: &Tree) -> String {
    let hashes = tree.clone().into_cells().hashes();
    hashes
        .get(&tree.root())
        .expect("the root is whole")
        .to_string()
}

fn check(folder: &str, column: usize) -> usize {
    let contracts = told(&format!("{folder}.tsv"), column);
    for (name, hash) in &contracts {
        let path = fixtures().join(folder).join(format!("{name}.boc"));
        let tree = read(&fs::read(path).expect("the file is there")).expect("the bag is whole");
        assert_eq!(root_hash(&tree), *hash, "{name}");
    }
    contracts.len()
}

fn cells(add: impl Fn(&mut Builder) -> CellId) -> (Cells, CellId) {
    let mut builder = Builder::default();
    let root = add(&mut builder);
    (builder.into_cells(), root)
}

fn ordinary(builder: &mut Builder, bytes: &[u8], bits: usize, refs: &[CellId]) -> CellId {
    let bits = Bits::new(bytes.to_vec(), bits).expect("the bits are there");
    builder
        .add(Kind::Ordinary, &bits, refs)
        .expect("the cell is small")
}

#[test]
fn a_contract_has_the_hash_that_the_network_knows() {
    assert_eq!(check("contracts", 4), 11);
    assert_eq!(check("mainnet", 1), 258);
}

#[test]
fn an_empty_cell_has_its_hash() {
    let (cells, root) = cells(|builder| ordinary(builder, &[], 0, &[]));
    assert_eq!(cells.hashes()[&root].to_string(), EMPTY);
}

#[test]
fn a_cell_is_told_apart_by_bits_length_and_references() {
    let hash = |bytes: &[u8], bits, count: usize| {
        let (cells, root) = cells(|builder| {
            let below = ordinary(builder, &[], 0, &[]);
            ordinary(builder, bytes, bits, &vec![below; count])
        });
        cells.hashes()[&root]
    };
    let all = [
        hash(&[0x80], 1, 0),
        hash(&[0x80], 2, 0),
        hash(&[0x80], 8, 0),
        hash(&[0x00], 1, 0),
        hash(&[0x80], 1, 1),
        hash(&[0x80], 1, 2),
    ];
    for (place, one) in all.iter().enumerate() {
        assert!(!all[place + 1..].contains(one), "{place}");
    }
}

#[test]
fn what_stands_over_a_cut_part_has_no_hash() {
    let (cells, root) = cells(|builder| {
        let pruned = [&[1, 1][..], &[0; 34]].concat();
        let bits = Bits::new(pruned, 36 * 8).expect("the bits are there");
        let cut = builder.add(Kind::PrunedBranch, &bits, &[]);
        ordinary(builder, &[], 0, &[cut.expect("the shape is right")])
    });
    assert!(!cells.hashes().contains_key(&root));
}

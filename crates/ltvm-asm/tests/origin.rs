use std::{fs, path::PathBuf};

use ltvm_asm::{BodyId, Origin, disassemble, disassemble_with_origins};
use ltvm_cell::{CellId, Hash, Tree, read};

const ENTRY: &str = "ff00f4a413f4bcf2c80b";
const WITHDRAW: &str = "5301bbf2e064a1";

/// A tree of ordinary cells of whole bytes. The first one is the root.
fn tree(cells: &[(&str, &[u8])]) -> Tree {
    let mut body = Vec::new();
    for (hex, refs) in cells {
        let digits: Vec<u32> = hex.chars().filter_map(|sign| sign.to_digit(16)).collect();
        let count = |length| u8::try_from(length).expect("a short cell");
        body.extend([count(refs.len()), count(digits.len())]);
        let bytes = digits
            .chunks(2)
            .map(|pair| pair.iter().fold(0, |byte, digit| byte * 16 + digit));
        body.extend(bytes.map(|byte| u8::try_from(byte).expect("two digits make a byte")));
        body.extend(*refs);
    }
    let count = |length| u8::try_from(length).expect("few cells and few bytes");
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1];
    bag.extend([count(cells.len()), 1, 0, count(body.len()), 0]);
    bag.extend(body);
    read(&bag).expect("the bag is whole")
}

fn hash(tree: &Tree, cell: CellId) -> Hash {
    let hashes = tree.clone().into_cells().hashes();
    *hashes.get(&cell).expect("the cell is whole")
}

/// The first bits of the commands of every body, which lies in one cell each.
fn bits(cells: &[(&str, &[u8])]) -> Vec<Vec<usize>> {
    let (code, origins) = disassemble_with_origins(tree(cells));
    let bodies = code.bodies.iter().enumerate().map(|(place, body)| {
        let bit = |command| origins.of(BodyId(place), command).expect("a place").bit;
        (0..body.commands.len()).map(bit).collect()
    });
    bodies.collect()
}

#[test]
fn a_command_lies_where_the_one_before_it_ends() {
    assert_eq!(bits(&[(WITHDRAW, &[])]), [vec![0, 16, 24, 48]]);
}

#[test]
fn a_bit_of_a_method_is_counted_from_the_start_of_the_cell() {
    let tree = tree(&[(ENTRY, &[1]), (&format!("d3{WITHDRAW}"), &[])]);
    let root = tree.root();
    let child = tree.cell(root).refs().first().expect("the table");
    let (entry, method) = (hash(&tree, root), hash(&tree, *child));
    let (_, origins) = disassemble_with_origins(tree);
    let of = |body, command| origins.of(BodyId(body), command);
    assert_eq!(
        of(0, 1),
        Some(Origin {
            cell: entry,
            bit: 16
        })
    );
    assert_eq!(
        of(1, 0),
        Some(Origin {
            cell: method,
            bit: 8
        })
    );
    assert_eq!(
        of(1, 3),
        Some(Origin {
            cell: method,
            bit: 56
        })
    );
}

#[test]
fn code_inside_a_command_lies_in_the_same_cell() {
    // pushcont { dec, dec }, inc
    assert_eq!(bits(&[("92a5a5a4", &[])]), [vec![0, 24], vec![8, 16]]);
}

#[test]
fn code_in_the_next_cell_starts_anew() {
    assert_eq!(bits(&[("bb", &[1]), ("a1a4", &[])]), [vec![0], vec![0, 8]]);
}

#[test]
fn data_with_a_longer_tail_than_needed_moves_what_comes_after() {
    // The same empty slice, first as short as it can be.
    assert_eq!(bits(&[("8b08a1", &[])]), [vec![0, 16]]);
    assert_eq!(bits(&[("8b1800a1", &[])]), [vec![0, 24]]);
}

#[test]
fn there_is_no_place_for_a_command_that_is_not_there() {
    let (_, origins) = disassemble_with_origins(tree(&[(WITHDRAW, &[])]));
    assert_eq!(origins.of(BodyId(0), 4), None);
    assert_eq!(origins.of(BodyId(1), 0), None);
}

#[test]
fn the_code_is_the_same_with_origins_and_without() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let mut count = 0;
    for file in fs::read_dir(folder).expect("the contracts are there") {
        let path = file.expect("a file").path();
        let tree = read(&fs::read(&path).expect("a file")).expect("the bag is whole");
        let (code, origins) = disassemble_with_origins(tree.clone());
        for (place, body) in code.bodies.iter().enumerate() {
            let places = (0..body.commands.len()).map(|at| origins.of(BodyId(place), at));
            let places: Vec<Origin> = places.map(|place| place.expect("a place")).collect();
            assert!(places.is_sorted());
        }
        assert_eq!(disassemble(tree), code, "{}", path.display());
        count += 1;
    }
    assert_eq!(count, 11);
}

//! New cells, trees of them, and the bytes they become.

use std::collections::BTreeMap;

use ltvm_cell::{
    Bits, Builder, CellId, Error, Kind, Limit, Line, read, read_dictionary, write, write_dictionary,
};

fn bits(bytes: &[u8]) -> Bits {
    Bits::new(bytes.to_vec(), bytes.len() * 8).expect("the bytes are whole")
}

fn ordinary(builder: &mut Builder, bytes: &[u8], refs: &[CellId]) -> CellId {
    let cell = builder.add(Kind::Ordinary, &bits(bytes), refs);
    cell.expect("a small cell")
}

#[test]
fn a_tree_is_written_and_read_back() {
    let mut builder = Builder::default();
    let low = ordinary(&mut builder, &[1], &[]);
    let needless = ordinary(&mut builder, &[9], &[]);
    let left = ordinary(&mut builder, &[2], &[low]);
    let mut uneven = Bits::default();
    uneven.append(0b101, 3);
    let root = builder.add(Kind::Ordinary, &uneven, &[left, low]);
    let tree = builder.tree(root.expect("a small cell"));
    assert_ne!(needless, low);
    assert_eq!(tree.cells().len(), 3);
    assert_eq!(read(&write(&tree)), Ok(tree));
}

#[test]
fn equal_cells_are_one() {
    let mut builder = Builder::default();
    let one = ordinary(&mut builder, &[7], &[]);
    let other = ordinary(&mut builder, &[7], &[]);
    assert_eq!(one, other);
    assert_eq!(builder.cells().all().len(), 1);
}

#[test]
fn a_library_cell_is_written_as_exotic() {
    let mut builder = Builder::default();
    let library = builder.add(Kind::Library, &bits(&[2; 33]), &[]);
    let tree = builder.tree(library.expect("the shape is right"));
    let again = read(&write(&tree)).expect("the bag is whole");
    assert_eq!(again.cell(again.root()).kind(), Kind::Library);
    let wrong = builder.add(Kind::Library, &bits(&[2; 32]), &[]);
    assert_eq!(wrong, Err(Error::WrongExotic { cell: 1 }));
}

#[test]
fn a_cell_has_its_limits() {
    let mut builder = Builder::default();
    let low = ordinary(&mut builder, &[1], &[]);
    let long = builder.add(Kind::Ordinary, &bits(&[0; 128]), &[]);
    assert_eq!(long, Err(Error::TooManyBits { cell: 1 }));
    let wide = builder.add(Kind::Ordinary, &bits(&[]), &[low; 5]);
    assert_eq!(wide, Err(Error::TooManyRefs { cell: 1 }));
    let mut last = low;
    for _ in 0..1024 {
        last = ordinary(&mut builder, &[1], &[last]);
    }
    let deep = builder.add(Kind::Ordinary, &bits(&[1]), &[last]);
    assert_eq!(deep, Err(Error::TooDeep { cell: 1025 }));
}

#[test]
fn a_tree_is_copied_once() {
    let mut from = Builder::default();
    let mut last = ordinary(&mut from, &[1], &[]);
    // 2 to the power of 60 ways lead down, over 61 cells.
    for byte in 0..60 {
        last = ordinary(&mut from, &[byte], &[last, last]);
    }
    let mut to = Builder::default();
    let mut copied = BTreeMap::new();
    let root = to.copy(from.cells(), last, &mut copied);
    assert_eq!(to.tree(root.expect("the cells are right")), from.tree(last));
}

#[test]
fn a_dictionary_is_read_as_it_was_written() {
    let keys: [&[u64]; 6] = [
        &[0],
        &[0x7FFFF],
        &[0, 1],
        &[0, 20, 78_683, 103_289, 106_029],
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[5, 0x3FFFF, 0x40000, 0x7FFFF],
    ];
    for keys in keys {
        let mut builder = Builder::default();
        let lines: Vec<Line> = keys
            .iter()
            .map(|key| Line {
                key: *key,
                bits: bits(&key.to_be_bytes()),
                refs: vec![],
            })
            .collect();
        let root = write_dictionary(&mut builder, &lines, 19);
        let root = root.expect("the lines fit").expect("there are lines");
        let tree = builder.tree(root);
        let found = read_dictionary(&tree, tree.root(), 19, Limit(100));
        assert_eq!(found.unread, []);
        let entries = found.entries.iter();
        let entries = entries.map(|entry| (entry.key, entry.value.to_bits()));
        let expected = keys.iter().map(|key| (*key, bits(&key.to_be_bytes())));
        assert!(entries.eq(expected), "{keys:?}");
    }
}

#[test]
fn a_dictionary_without_lines_has_no_cell() {
    let mut builder = Builder::default();
    assert_eq!(write_dictionary(&mut builder, &[], 19), Ok(None));
}

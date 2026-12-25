use ltvm_cell::{Error, Kind, Tree, read};

/// One function that subtracts and fails with code 100, built by Tolk 1.5.
const WITHDRAW: &str = "b5ee9c72010102010017000114ff00f4a413f4bcf2c80b010010d35301bbf2e064a1";

fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u32> = hex.chars().filter_map(|sign| sign.to_digit(16)).collect();
    digits
        .chunks(2)
        .map(|pair| pair.iter().fold(0, |byte, digit| byte * 16 + digit))
        .map(|byte| u8::try_from(byte).expect("two digits make a byte"))
        .collect()
}

fn assert_errors(cases: &[(&str, Error)]) {
    for (hex, expected) in cases {
        assert_eq!(read(&bytes(hex)), Err(*expected), "{hex}");
    }
}

/// A bag of empty cells, each pointing to the next one.
fn chain(length: u16) -> Vec<u8> {
    let mut cells = Vec::new();
    for next in 1..length {
        cells.extend([1, 0]);
        cells.extend(next.to_be_bytes());
    }
    cells.extend([0, 0]);
    let size = u32::try_from(cells.len()).expect("the chain is short");
    let mut bag = bytes("b5ee9c72 02 04");
    bag.extend(length.to_be_bytes());
    bag.extend([0, 1, 0, 0]);
    bag.extend(size.to_be_bytes());
    bag.extend([0, 0]);
    bag.extend(cells);
    bag
}

fn assert_withdraw(tree: &Tree) {
    assert_eq!(tree.cells().len(), 2);
    let root = tree.cell(tree.root());
    assert_eq!(root.data(), bytes("ff00f4a413f4bcf2c80b"));
    assert_eq!((root.bits(), root.kind()), (80, Kind::Ordinary));
    let [table] = root.refs() else {
        panic!("the root points to one cell");
    };
    let table = tree.cell(*table);
    assert_eq!(table.data(), bytes("d35301bbf2e064a1"));
    assert_eq!((table.bits(), table.refs().len()), (64, 0));
}

#[test]
fn a_contract_becomes_two_cells() {
    assert_withdraw(&read(&bytes(WITHDRAW)).unwrap());
}

#[test]
fn an_index_and_a_checksum_do_not_change_the_cells() {
    let cells = "0114ff00f4a413f4bcf2c80b010010d35301bbf2e064a1";
    for (head, tail) in [
        ("b5ee9c7241010201001700", "d60ecedd"),
        ("b5ee9c7281010201001700 0d17", ""),
        ("b5ee9c72c1010201001700 0d17", "45c3c8ba"),
        ("b5ee9c72e1010201001700 1a2e", "a4bdf0c4"),
    ] {
        assert_withdraw(&read(&bytes(&format!("{head}{cells}{tail}"))).unwrap());
    }
}

#[test]
fn a_cache_bit_marks_a_cell_that_is_used_twice() {
    // The root refers to the other cell two times.
    let bag = |index| format!("b5ee9c72a101020100 06 00 {index} 02000101 0000");
    assert!(read(&bytes(&bag("080d"))).is_ok());
    for (index, cell) in [("080c", 1), ("090d", 0), ("0a0d", 0), ("080f", 1)] {
        assert_errors(&[(&bag(index), Error::WrongIndex { cell })]);
    }
}

#[test]
fn bits_may_end_inside_a_byte() {
    let tree = read(&bytes("b5ee9c72010101010003000001b4")).unwrap();
    let cell = tree.cell(tree.root());
    assert_eq!((cell.data(), cell.bits()), ([0b1011_0000].as_slice(), 5));
}

#[test]
fn a_damaged_header_is_an_error() {
    assert_errors(&[
        ("", Error::NotABag),
        ("b5ee9c73", Error::NotABag),
        (
            "b5ee9c72",
            Error::EndOfBytes {
                present: 4,
                required: 5,
            },
        ),
        ("b5ee9c72050101010002000000", Error::UnknownHeader),
        ("b5ee9c72210101010002000000", Error::UnknownHeader),
        ("b5ee9c72090101010002000000", Error::UnknownHeader),
        ("b5ee9c72010001010002000000", Error::UnknownHeader),
        (
            "b5ee9c72010101010102000000",
            Error::AbsentCells { count: 1 },
        ),
        ("b5ee9c720101010200020000", Error::RootCount { count: 2 }),
        ("b5ee9c720101010000020000", Error::RootCount { count: 0 }),
        ("b5ee9c72010101010002010000", Error::NoSuchRoot { root: 1 }),
    ]);
}

#[test]
fn a_header_that_disagrees_with_the_cells_is_an_error() {
    let (stated, found) = (3, 2);
    assert_errors(&[
        (
            "b5ee9c72010101010002000000 00",
            Error::ExtraBytes { count: 1 },
        ),
        (
            "b5ee9c7201010101000300000000",
            Error::WrongSize { stated, found },
        ),
        (
            "b5ee9c7281010101000200030000",
            Error::WrongIndex { cell: 0 },
        ),
    ]);
}

#[test]
fn a_damaged_cell_is_an_error() {
    let wrong_ref = |cell, target| Error::WrongRef { cell, target };
    assert_errors(&[
        ("b5ee9c72010101010002000500", Error::TooManyRefs { cell: 0 }),
        (
            "b5ee9c72010101010002001000",
            Error::StoredHashes { cell: 0 },
        ),
        (
            "b5ee9c7201010101000300000100",
            Error::WrongPadding { cell: 0 },
        ),
        (
            "b5ee9c7201010101000300000180",
            Error::WrongPadding { cell: 0 },
        ),
        ("b5ee9c7201010101000300010000", wrong_ref(0, 0)),
        ("b5ee9c7201010101000300010001", wrong_ref(0, 1)),
        ("b5ee9c7201010201000600010001010000", wrong_ref(1, 0)),
    ]);
}

#[test]
fn damage_is_told_by_the_checksum_before_the_cells() {
    let whole = "b5ee9c72410102010017000114ff00f4a413f4bcf2c80b010010d35301bbf2e064a1d60ecedd";
    let data_changed = whole.replace("64a1", "64a0");
    let reference_changed = whole.replace("0b010010", "0b070010");
    for damaged in [data_changed, reference_changed] {
        let error = read(&bytes(&damaged)).unwrap_err();
        assert!(matches!(error, Error::WrongChecksum { .. }), "{error}");
    }
}

#[test]
fn a_chain_may_be_1024_deep_and_no_deeper() {
    assert_eq!(read(&chain(1025)).unwrap().cells().len(), 1025);
    assert_eq!(read(&chain(1026)), Err(Error::TooDeep { cell: 0 }));
}

#[test]
fn a_cut_bag_tells_how_many_bytes_it_lacks() {
    let whole = bytes(WITHDRAW);
    let header_bytes = 11;
    for present in 0..whole.len() {
        let required = if present < header_bytes {
            present + 1
        } else {
            whole.len()
        };
        let expected = if present < 4 {
            Error::NotABag
        } else {
            Error::EndOfBytes { present, required }
        };
        assert_eq!(read(&whole[..present]), Err(expected));
    }
}

#[test]
fn no_change_of_one_byte_makes_it_panic() {
    let whole = bytes(WITHDRAW);
    for place in 0..whole.len() {
        for byte in 0..=u8::MAX {
            let mut changed = whole.clone();
            changed[place] = byte;
            if let Ok(tree) = read(&changed) {
                assert!(tree.cells().len() <= 2);
            }
        }
    }
}

#[test]
fn a_bag_that_claims_to_be_huge_is_refused_at_once() {
    let (present, required) = (30, 30 + 0xFFFF_FFFF);
    assert_errors(&[
        (
            "b5ee9c720408ffffffff000000010000000000000000ffffffff00000000",
            Error::EndOfBytes { present, required },
        ),
        (
            "b5ee9c720408ffffffff0000000100000000ffffffffffffffff00000000",
            Error::UnknownHeader,
        ),
    ]);
}

#[test]
fn the_end_of_bytes_is_told_in_words() {
    let error = read(&bytes(WITHDRAW)[..25]).unwrap_err();
    assert_eq!(error.to_string(), "34 bytes are required, 25 are present");
}

//! Data that commands carry, on its way into the module.

use ltvm::print;
use ltvm_asm::disassemble;
use ltvm_cell::read;
use ltvm_lift::lift;

const ORDINARY: u8 = 0;
const EXOTIC: u8 = 8;

/// The text of a contract of these cells: the kind, the bytes, the references.
/// The first one is the root.
fn text(cells: &[(u8, &str, &[u8])]) -> String {
    let count = |length| u8::try_from(length).expect("a short cell");
    let mut body = Vec::new();
    for (kind, hex, refs) in cells {
        body.extend([kind + count(refs.len()), count(hex.len())]);
        for at in (0..hex.len()).step_by(2) {
            let byte = hex.get(at..at + 2).expect("bytes are whole");
            body.push(u8::from_str_radix(byte, 16).expect("two digits make a byte"));
        }
        body.extend(*refs);
    }
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1, count(cells.len()), 1, 0];
    bag.extend([count(body.len()), 0]);
    bag.extend(body);
    print(&lift(&disassemble(read(&bag).expect("the bag is whole"))))
}

fn block(lines: &str) -> String {
    format!("fn f0 {{\nb0():\n{lines}}}\n")
}

#[test]
fn data_written_into_a_command_stays_in_its_instruction() {
    // pushslice x{AA}, sdbeginsq x{00000001}
    let lines = "    v0 = pushslice x{AA}
    v1, v2 = sdbeginsq v0, x{00000001}
    return v1, v2
";
    let code = [(ORDINARY, "8b1aa8d72c200000000c", &[][..])];
    assert_eq!(text(&code), block(lines));
}

#[test]
fn a_cell_is_copied_once_with_all_that_lies_below() {
    // pushref, pushref
    let cells = "cell0 = x{A1} cell1 cell1\ncell1 = x{FF}\n";
    let lines = "    v0 = pushref cell0
    v1 = pushref cell0
    return v0, v1
";
    let code = [
        (ORDINARY, "8888", &[1, 1][..]),
        (ORDINARY, "a1", &[2, 2]),
        (ORDINARY, "ff", &[]),
    ];
    assert_eq!(text(&code), format!("{cells}\n{}", block(lines)));
}

#[test]
fn a_slice_can_refer_to_cells() {
    // pushslice_refs without bits
    let lines = "    v0 = pushslice_refs x{} cell0\n    return v0\n";
    let code = [(ORDINARY, "8c01", &[1][..]), (ORDINARY, "ff", &[])];
    assert_eq!(text(&code), format!("cell0 = x{{FF}}\n\n{}", block(lines)));
}

#[test]
fn a_library_cell_keeps_its_kind() {
    let hash = "02".repeat(33);
    let lines = "    v0 = pushref cell0\n    return v0\n";
    let code = [(ORDINARY, "88", &[1][..]), (EXOTIC, hash.as_str(), &[])];
    let expected = format!("cell0 = library x{{{hash}}}\n\n{}", block(lines));
    assert_eq!(text(&code), expected);
}

#[test]
fn the_method_table_is_not_data() {
    // dictpushconst, dictigetjmpz; method 0 is empty
    let code = [(ORDINARY, "f4a413f4bc", &[1][..]), (ORDINARY, "d3", &[])];
    let entry = "\
fn f0 {
b0(v0):
    method v0 else b1()
b1():
    return v0
}
";
    let method = "\nfn f1 = method 0 {\nb0():\n    return\n}\n";
    assert_eq!(text(&code), format!("{entry}{method}"));
}

#[test]
fn a_dictionary_that_no_jump_follows_is_data() {
    let lines = "    v0, v1 = dictpushconst cell0, 19\n    return v0, v1\n";
    let code = [(ORDINARY, "f4a413", &[1][..]), (ORDINARY, "d3", &[])];
    assert_eq!(text(&code), format!("cell0 = x{{D3}}\n\n{}", block(lines)));
}

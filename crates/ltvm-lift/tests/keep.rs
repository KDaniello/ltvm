//! Code that keeps values and registers for itself.
//!
//! Each program is one cell. Its text in the language of the TON assembler
//! stands above it.

use ltvm::print;
use ltvm_asm::disassemble;
use ltvm_cell::read;
use ltvm_lift::lift;

/// The IR of a whole bag of cells.
fn whole(hex: &str) -> String {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| {
            let byte = hex.get(at..at + 2).expect("bytes are whole");
            u8::from_str_radix(byte, 16).expect("two digits make a byte")
        })
        .collect();
    print(&lift(&disassemble(read(&bytes).expect("the bag is whole"))))
}

fn text(hex: &str) -> String {
    let length = hex.len() / 2;
    whole(&format!(
        "b5ee9c7201010101{:04x}0000{:02x}{hex}",
        length + 2,
        2 * length
    ))
}

#[test]
fn code_that_sees_a_part_of_the_stack_leaves_the_rest() {
    // INC CONT:<{ ADD }> 2 1 CALLXARGS MUL
    let expected = "\
fn f0 {
b0(v0, v1, v2):
    v3 = inc v2
    v4 = add v1, v3
    v5 = mul v0, v4
    return v5
}
";
    assert_eq!(text("a491a0da21a8"), expected);
}

#[test]
fn the_rest_of_the_stack_keeps_its_order() {
    // CONT:<{ DUP CONT:<{ INC }> IF ADD }> 2 1 CALLXARGS SUB SUB
    let expected = "\
fn f0 {
b0(v0, v1, v2, v3):
    if v3 then b1() else b2(v3)
b1():
    v4 = inc v3
    jump b2(v4)
b2(v5):
    v6 = add v2, v5
    v7 = sub v1, v6
    v8 = sub v0, v7
    return v8
}
";
    assert_eq!(text("952091a4dea0da21a1a1"), expected);
}

#[test]
fn code_cannot_take_more_than_it_sees() {
    // CONT:<{ ADD }> 1 1 CALLXARGS
    let expected = "\
fn f0 {
b0(v0):
    empty stack with v0
}
";
    assert_eq!(text("91a0da11"), expected);
}

#[test]
fn a_handler_begins_with_the_values_given_to_it() {
    // DUP CONT:<{ 2DROP INC }> 1 INT -1 INT SETCONTVARARGS CONT:<{ 5 THROWIF }>
    // SWAP TRY
    let expected = "\
fn f0 {
b0(v0):
    jump b1()
b1() catch b2():
    throwif_short v0, 5
    jump b3()
b2(v1, v2):
    v3 = inc v0
    return only v3
b3():
    return
}
";
    assert_eq!(text("20925ba4717fed1192f24501f2ff"), expected);
}

#[test]
fn an_error_puts_the_data_back_that_the_handler_was_given() {
    // CONT:<{ 2DROP }> 16 SETCONTCTRMANY CONT:<{ NEWC ENDC c4 POP 5 THROW }>
    // SWAP TRY
    let expected = "\
fn f0 {
b0():
    v0 = pushctr c4
    jump b1()
b1() catch b2():
    v1 = newc
    v2 = endc v1
    popctr v2, c4
    throw 5
b2(v3, v4):
    popctr v0, c4
    return only
}
";
    assert_eq!(text("915bede31096c8c9ed54f20501f2ff"), expected);
}

#[test]
fn what_an_error_has_emptied_comes_back_after_code_that_did_not_see_it() {
    // CONT:<{ DUP CONT:<{ 2DROP }> 1 -1 SETCONTARGS CONT:<{ 5 THROWIF }> SWAP TRY
    // }> 1 -1 CALLXARGS
    let text = text("9b20915bec1f92f24501f2ffdb01");
    assert!(!text.contains("return only"), "{text}");
    assert!(text.contains("catch"), "{text}");
}

#[test]
fn a_method_that_may_empty_the_stack_is_called_with_a_part_of_it() {
    // 0: INC 1 PREPAREDICT 2 1 CALLXARGS ADD
    // 1: DUP CONT:<{ 2DROP INC }> 1 -1 SETCONTARGS CONT:<{ DUP 5 THROWIF }> SWAP TRY
    let contract = "b5ee9c72410106010032000114ff00f4a413f4bcf2c80b010202d202030101200401012005000ea4f18001da21a0001a20925ba4ec1f9320f24501f2ff1b69215c";
    let text = whole(contract);
    let caller = "\
fn f1 = method 0 {
b0(v0, v1):
    v2 = inc v1
    v3 = calldict v2, f2
    v4 = add v0, v3
    return v4
}
";
    assert!(text.contains(caller), "{text}");
}

#[test]
fn values_that_a_method_does_not_take_are_dropped() {
    // 0: 1 PREPAREDICT 3 1 CALLXARGS ADD
    // 1: INC
    let contract = "b5ee9c72410106010025000114ff00f4a413f4bcf2c80b010202d202030101200401012005000cf18001da31a00002a4a2e84fa2";
    let expected = "\
fn f1 = method 0 {
b0(v0, v1, v2):
    v3 = calldict v2, f2
    v4 = add v0, v3
    return v4
}
";
    let text = whole(contract);
    assert!(text.contains(expected), "{text}");
}

#[test]
fn two_codes_are_joined_into_one() {
    // CONT:<{ INC }> CONT:<{ DEC }> c0 PUSH BOOLAND BOOLAND EXECUTE
    let expected = "\
fn f0 {
b0(v0):
    v1 = inc v0
    v2 = dec v1
    return v2
}
";
    assert_eq!(text("91a491a5ed40edf0edf0d8"), expected);
}

#[test]
fn what_follows_code_that_is_only_a_value_starts_with_nothing_known() {
    // INC SWAP BLESS EXECUTE ADD
    let expected = "\
fn f0 {
b0(v0, v1):
    v2 = inc v1
    v3 = bless v0
    run v3 with v2 then f1
}

fn f1 {
b0(v0, v1):
    v2 = add v0, v1
    return v2
}
";
    assert_eq!(text("a401ed1ed8a0"), expected);
}

#[test]
fn a_jump_to_a_value_returns_to_the_caller() {
    // BLESS JMPX
    let expected = "\
fn f0 {
b0(v0):
    v1 = bless v0
    run v1
}
";
    assert_eq!(text("ed1ed9"), expected);
}

#[test]
fn a_command_takes_as_many_values_as_the_number_on_top_tells() {
    // 2 INT HASHEXT_SHA256
    let expected = "\
fn f0 {
b0(v0, v1):
    v2 = pushint_4 2
    v3 = hashext v0, v1, v2, 0
    return v3
}
";
    assert_eq!(text("72f90400"), expected);
}

#[test]
fn printing_the_stack_is_not_a_part_of_the_ir() {
    // STRDUMP s0 DUMP DUMPSTK INC
    let expected = "\
fn f0 {
b0(v0):
    v1 = inc v0
    return v1
}
";
    assert_eq!(text("fe14fe20fe00a4"), expected);
}

#[test]
fn a_register_can_be_written_into_a_handler_by_hand() {
    // c4 PUSH CONT:<{ 2DROP }> c4 SETCONTCTR CONT:<{ 5 THROW }> SWAP TRY
    let expected = "\
fn f0 {
b0():
    v0 = pushctr c4
    jump b1()
b1() catch b2():
    throw 5
b2(v1, v2):
    popctr v0, c4
    return only
}
";
    assert_eq!(text("ed44915bed6492f20501f2ff"), expected);
}

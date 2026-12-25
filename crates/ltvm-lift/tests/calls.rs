//! Methods that call each other.
//!
//! Each contract is a whole bag of cells, made by the TON assembler. The code
//! of its methods, from number 0 on, stands above it.

use ltvm::{Coverage, Module, print};
use ltvm_asm::disassemble;
use ltvm_cell::read;
use ltvm_lift::lift;

fn module(hex: &str) -> Module {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| {
            let byte = hex.get(at..at + 2).expect("bytes are whole");
            u8::from_str_radix(byte, 16).expect("two digits make a byte")
        })
        .collect();
    lift(&disassemble(read(&bytes).expect("the bag is whole")))
}

/// The text of the methods, without the entry.
fn methods(hex: &str) -> String {
    let mut module = module(hex);
    module.functions.remove(0);
    print(&module)
}

#[test]
fn a_called_method_takes_and_gives_its_own_number_of_values() {
    // 0: 1 CALLDICT INC
    // 1: SUB
    let expected = "\
fn f0 = method 0 {
b0(v0, v1):
    v2 = calldict v0, v1, f2
    v3 = inc v2
    return v3
}

fn f1 = method 1 {
b0(v0, v1):
    v2 = sub v0, v1
    return v2
}
";
    let contract = "b5ee9c72410106010022000114ff00f4a413f4bcf2c80b010202d2020301012004010120050006f001a40002a1ac3580d4";
    assert_eq!(methods(contract), expected);
}

#[test]
fn a_call_by_a_great_number_is_a_call_like_any_other() {
    // 0: 70000 INT c3 PUSH EXECUTE INC
    // 70000: 2 MULCONST DUP 50 GTINT 44 THROWIF
    let expected = "\
fn f0 = method 0 {
b0(v0):
    v1 = calldict v0, f2
    v2 = inc v1
    return v2
}

fn f1 = method 70000 {
b0(v0):
    v1 = mulint v0, 2
    v2 = gtint v1, 50
    throwif_short v2, 44
    return v1
}
";
    let contract = "b5ee9c7241010601002f000114ff00f4a413f4bcf2c80b0102016202030102d0040105a022e105001082011170ed43d8a4000ea70220c232f26c8a9e9a43";
    assert_eq!(methods(contract), expected);
}

#[test]
fn a_jump_to_a_method_returns_for_the_one_that_jumps() {
    // 0: DEC 1 JMPDICT INC
    // 1: MUL
    let expected = "\
fn f0 = method 0 {
b0(v0, v1):
    v2 = dec v1
    v3 = jmpdict v0, v2, f2
    return v3
}

fn f1 = method 1 {
b0(v0, v1):
    v2 = mul v0, v1
    return v2
}
";
    let contract = "b5ee9c72410106010024000114ff00f4a413f4bcf2c80b010202d202030101200401012005000aa5f14001a40002a8af20730d";
    assert_eq!(methods(contract), expected);
}

#[test]
fn nothing_follows_a_method_that_never_comes_back() {
    // 0: 1 CALLDICT DROP DROP
    // 1: 5 THROW
    let expected = "\
fn f0 = method 0 {
b0():
    calldict f2
    unreachable
}

fn f1 = method 1 {
b0():
    throw 5
}
";
    let contract = "b5ee9c72410106010024000114ff00f4a413f4bcf2c80b010202d2020301012004010120050008f00130300004f205b1ee8be6";
    assert_eq!(methods(contract), expected);
}

#[test]
fn a_method_that_calls_itself_is_a_method_like_any_other() {
    // 0: DUP IF:<{ DEC 0 CALLDICT }>
    let expected = "\
fn f0 = method 0 {
b0(v0):
    if v0 then b1() else b2(v0)
b1():
    v1 = dec v0
    v2 = calldict v1, f1
    jump b2(v2)
b2(v3):
    return v3
}
";
    let contract =
        "b5ee9c72410103010019000114ff00f4a413f4bcf2c80b010102d302000c2093a5f000de01e09f9d";
    assert_eq!(methods(contract), expected);
}

#[test]
fn nothing_is_known_after_a_method_that_changes_the_other_return() {
    // 0: 1 CALLDICT INC
    // 1: SAMEALT
    let expected = "\
fn f0 = method 0 {
b0():
    v0 = pushctr c3
    v1 = pushint_4 1
    run v0 with v1 then f3
}

fn f1 = method 1 {
b0():
    return
}

fn f2 {
b0(v0):
    v1 = inc v0
    return v1
}
";
    let contract = "b5ee9c72410106010023000114ff00f4a413f4bcf2c80b010202d2020301012004010120050006f001a40004edfa8a0d7027";
    assert_eq!(methods(contract), expected);
}

#[test]
fn nothing_is_known_after_a_method_that_gives_now_more_now_less() {
    // 0: 1 CALLDICT INC
    // 1: IFJMP:<{ 1 INT }>
    let expected = "\
fn f0 = method 0 {
b0():
    v0 = pushctr c3
    v1 = pushint_4 1
    run v0 with v1 then f3
}

fn f1 = method 1 {
b0(v0):
    if v0 then b1() else b2()
b1():
    v1 = pushint_4 1
    return v1
b2():
    return
}

fn f2 {
b0(v0):
    v1 = inc v0
    return v1
}
";
    let contract = "b5ee9c72410106010024000114ff00f4a413f4bcf2c80b010202d2020301012004010120050006f001a400069171e0d6a0678a";
    assert_eq!(methods(contract), expected);
}

#[test]
fn a_handler_does_not_trust_a_return_that_a_failed_method_has_changed() {
    // 0: c1 is set to <{ 1 INT }>, then TRY:<{ 1 CALLDICT }>CATCH<{ RETALT }>
    // 1: c1 is set to <{ 77 INT }>, then 5 THROW
    let expected = "\
fn f0 = method 0 {
b0():
    jump b1()
b1() catch b2():
    calldict f2
    unreachable
b2(v0, v1):
    unknown jump with v0, v1
}

fn f1 = method 1 {
b0():
    throw 5
}
";
    let contract = "b5ee9c72410106010031000114ff00f4a413f4bcf2c80b010202d20203010120040101200500189171ed5192f00192db31f2ff000e92804ded51f205211b35a9";
    assert_eq!(methods(contract), expected);
}

#[test]
fn a_method_that_is_given_up_does_not_hide_the_others() {
    // 0: AGAIN:<{ 1 INT }>
    // 1: INC
    let contract = "b5ee9c72410106010022000114ff00f4a413f4bcf2c80b010202d20203010120040101200500069171ea0002a49697cdbf";
    let text = methods(contract);
    assert!(text.contains("too large"));
    assert!(
        text.ends_with("b0(v0):\n    v1 = inc v0\n    return v1\n}\n"),
        "{text}"
    );
}

#[test]
fn a_table_that_is_read_in_an_unusual_way_is_not_passed_over() {
    // The entry ends with DICTUGETJMPZ, which no compiler writes there.
    let contract = "b5ee9c72410103010014000114ff00f4a413f4bdf2c80b010102d3020002a46bb70d03";
    assert_eq!(module(contract).coverage, Coverage::Partial);
}

#[test]
fn a_table_read_with_keys_of_another_length_is_not_the_same_table() {
    // The entry reads the table with keys of 19 bits, and then of 18.
    let text = print(&module(
        "b5ee9c72410103010015000214f4a413f4bcf4a412f4bc01010102d3020002a44667833b",
    ));
    assert_eq!(text.matches("method v0").count(), 1, "{text}");
    assert!(text.contains("undescribed dictigetjmpz with v0"), "{text}");
}

#[test]
fn a_table_is_not_read_with_a_length_put_there_by_hand() {
    // After the usual jump: DICTPUSHCONST, DROP, 18 INT, DICTIGETJMPZ
    let text = print(&module(
        "b5ee9c7241010301001800021af4a413f4bcf4a413308012f4bc01010102d3020002a438dc81c6",
    ));
    assert_eq!(text.matches("method v0").count(), 1, "{text}");
    assert!(text.contains("undescribed dictigetjmpz"), "{text}");
}

#[test]
fn methods_are_not_called_through_an_entry_that_always_fails() {
    // The entry opens with SETCP 1, and there is no such codepage.
    // 0: 1 CALLDICT
    // 1: INC
    let text = methods(
        "b5ee9c7241010601001e00010eff01f4a413f4bc010202d2020301012004010120050004f0010002a46fcb1746",
    );
    assert!(
        text.starts_with("fn f0 = method 0 {\nb0():\n    unknown jump\n}\n"),
        "{text}"
    );
}

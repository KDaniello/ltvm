//! Where the code goes: forks, loops, errors and returns.
//!
//! Each program is one cell. Its text in the language of the TON assembler
//! stands above it.

use ltvm::print;
use ltvm_asm::disassemble;
use ltvm_cell::read;
use ltvm_lift::lift;

fn text(hex: &str) -> String {
    let length = u8::try_from(hex.len() / 2).expect("a short program");
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, length + 2, 0];
    bag.extend([0, 2 * length]);
    for at in (0..hex.len()).step_by(2) {
        let byte = hex.get(at..at + 2).expect("bytes are whole");
        bag.push(u8::from_str_radix(byte, 16).expect("two digits make a byte"));
    }
    print(&lift(&disassemble(read(&bag).expect("the bag is whole"))))
}

#[test]
fn two_ways_meet_in_one_block() {
    // IF:<{ INC }>ELSE<{ DEC }> 5 INT ADD
    let expected = "\
fn f0 {
b0(v0, v1):
    if v1 then b1() else b2()
b1():
    v2 = inc v0
    jump b3(v2)
b2():
    v3 = dec v0
    jump b3(v3)
b3(v4):
    v5 = pushint_4 5
    v6 = add v4, v5
    return v6
}
";
    assert_eq!(text("91a491a5e275a0"), expected);
}

#[test]
fn a_jump_does_not_come_back() {
    // IFJMP:<{ INC }> DEC
    let expected = "\
fn f0 {
b0(v0, v1):
    if v1 then b1() else b2()
b1():
    v2 = inc v0
    jump b3(v2)
b2():
    v3 = dec v0
    jump b3(v3)
b3(v4):
    return v4
}
";
    assert_eq!(text("91a4e0a5"), expected);
}

#[test]
fn ways_that_leave_different_stacks_do_not_meet() {
    // IF:<{ 1 INT }>
    let expected = "\
fn f0 {
b0(v0):
    if v0 then b1() else b2()
b1():
    v1 = pushint_4 1
    return v1
b2():
    return
}
";
    assert_eq!(text("9171de"), expected);
}

#[test]
fn a_loop_leads_back_to_its_condition() {
    // WHILE:<{ DUP 0 GTINT }>DO<{ DEC }>
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = gtint v1, 0
    if v2 then b2() else b3()
b2():
    v3 = dec v1
    jump b1(v3)
b3():
    return v1
}
";
    assert_eq!(text("9320c20091a5e8"), expected);
}

#[test]
fn a_loop_can_be_checked_at_its_end() {
    // UNTIL:<{ DEC DUP 0 LESSINT }>
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = dec v1
    v3 = lessint v2, 0
    if v3 then b2() else b1(v2)
b2():
    return v2
}
";
    assert_eq!(text("94a520c100e6"), expected);
}

#[test]
fn an_endless_loop_is_left_by_the_other_return() {
    // <{ SAMEALTSAVE AGAIN:<{ DEC DUP 0 LESSINT IFRETALT }> }> PUSHCONT EXECUTE INC
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = dec v1
    v3 = lessint v2, 0
    if v3 then b2() else b1(v2)
b2():
    v4 = inc v2
    return v4
}
";
    assert_eq!(text("9aedfb96a520c100e308ead8a4"), expected);
}

#[test]
fn loops_inside_each_other_keep_their_counts() {
    // REPEAT:<{ SWAP REPEAT:<{ INC }> 2 INT }>
    let expected = "\
fn f0 {
b0(v0, v1, v2):
    repeat v2 in b2(v0, v1) then b1(v0, v1)
b1(v3, v4):
    return v3, v4
b2(v5, v6, v7):
    repeat v6 in b4(v7) then b3(v7)
b3(v8):
    v9 = pushint_4 2
    repeat v5 in b2(v8, v9) then b1(v8, v9)
b4(v10, v11):
    v12 = inc v11
    repeat v10 in b4(v12) then b3(v12)
}
";
    assert_eq!(text("950191a4e472e4"), expected);
}

#[test]
fn a_quiet_instruction_forks_the_block() {
    // 32 LDUQ IFNOTJMP:<{ DROP }> DROP
    let expected = "\
fn f0 {
b0(v0):
    lduq v0, 32 then b1() else b2()
b1(v1, v2):
    return v1
b2(v3):
    return
}
";
    assert_eq!(text("d70d1f9130e130"), expected);
}

#[test]
fn nulls_are_put_only_on_one_way() {
    // NULLSWAPIF
    let expected = "\
fn f0 {
b0(v0):
    if v0 then b1() else b2()
b1():
    v1 = pushnull
    return v1, v0
b2():
    return v0
}
";
    assert_eq!(text("6fa0"), expected);
}

#[test]
fn an_error_goes_to_the_handler_and_empties_the_stack() {
    // <{ DIV }> PUSHCONT <{ NIP }> PUSHCONT TRY INC
    let expected = "\
fn f0 {
b0(v0, v1):
    jump b1()
b1() catch b3():
    v2 = div v0, v1
    jump b2()
b2():
    v3 = inc v2
    return v3
b3(v4, v5):
    v6 = inc v5
    return only v6
}
";
    assert_eq!(text("92a9049131f2ffa4"), expected);
}

#[test]
fn an_error_can_carry_a_value() {
    // 7 THROWARG
    let expected = "\
fn f0 {
b0(v0):
    throw 7 with v0
}
";
    assert_eq!(text("f2c807"), expected);
}

#[test]
fn the_other_return_of_the_caller_is_told_apart() {
    // RETALT
    let expected = "\
fn f0 {
b0():
    return alt
}
";
    assert_eq!(text("db31"), expected);
}

#[test]
fn code_that_becomes_a_value_is_a_function() {
    // <{ INC }> PUSHCONT 1 TUPLE
    let expected = "\
fn f0 {
b0():
    v0 = pushcont f1
    v1 = tuple v0, 1
    return v1
}

fn f1 {
b0(v0):
    v1 = inc v0
    return v1
}
";
    assert_eq!(text("91a46f01"), expected);
}

#[test]
fn code_that_came_from_outside_is_run_as_a_value() {
    // EXECUTE
    let expected = "\
fn f0 {
b0(v0):
    run v0
}
";
    assert_eq!(text("d8"), expected);
}

#[test]
fn a_loop_whose_stack_grows_is_given_up() {
    // AGAIN:<{ 1 INT }>
    assert!(text("9171ea").contains("too large"));
}

#[test]
fn a_loop_that_eats_the_stack_is_given_up() {
    // AGAIN:<{ DROP }>
    assert!(text("9130ea").contains("too large"));
}

#[test]
fn a_command_that_finds_an_empty_stack_throws_what_the_machine_throws() {
    // <{ 5 THROW }> PUSHCONT <{ DROP DROP DROP }> PUSHCONT TRY
    let dropped = text("92f20593303030f2ff");
    assert!(dropped.contains("throw 2"), "{dropped}");
    // <{ 5 THROW }> PUSHCONT <{ 2DROP INC }> PUSHCONT TRY
    let empty = text("92f205925ba4f2ff");
    assert!(empty.contains("throw 2"), "{empty}");
    // <{ 5 THROW }> PUSHCONT <{ DROP ADD }> PUSHCONT TRY: here it takes one value
    // before it finds nothing, and may not like that one.
    let short = text("92f2059230a0f2ff");
    assert!(short.contains("empty stack"), "{short}");
}

#[test]
fn a_loop_begins_at_one_block_whatever_is_known_before_a_turn() {
    for bag in [
        // A search leaves a value and -1, or a null and 0. Then NIP and
        // WHILE:<{ DUP ISNULL }>DO<{ DROP 1 INT }>
        "b5ee9c72410101010015000026c8756d78f44378f40e6fa13192206e923071e89d175fd4",
        // NEWDICT WHILE:<{ DUP ISNULL }>DO<{ .. }>, and each turn ends with the search.
        "b5ee9c724101010100160000286d92206e9e3075c8756d78f44378f40e6fa130e84638f8f6",
    ] {
        let bytes = (0..bag.len()).step_by(2).map(|at| {
            let byte = bag.get(at..at + 2).expect("bytes are whole");
            u8::from_str_radix(byte, 16).expect("two digits make a byte")
        });
        let bytes: Vec<u8> = bytes.collect();
        let text = print(&lift(&disassemble(read(&bytes).expect("the bag is whole"))));
        assert_eq!(text.matches("isnull").count(), 1, "{text}");
    }
}

#[test]
fn repeat_can_take_the_rest_of_the_code() {
    // REPEATEND INC
    let expected = "\
fn f0 {
b0(v0, v1):
    repeat v1 in b2(v0) then b1(v0)
b1(v2):
    return v2
b2(v3, v4):
    v5 = inc v4
    repeat v3 in b2(v5) then b1(v5)
}
";
    assert_eq!(text("e5a4"), expected);
}

#[test]
fn until_can_take_the_rest_of_the_code() {
    // UNTILEND DEC DUP 0 LESSINT
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = dec v1
    v3 = lessint v2, 0
    if v3 then b2() else b1(v2)
b2():
    return v2
}
";
    assert_eq!(text("e7a520c100"), expected);
}

#[test]
fn while_can_take_the_rest_of_the_code() {
    // <{ DUP 0 GTINT }> PUSHCONT WHILEEND DEC
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = gtint v1, 0
    if v2 then b2() else b3()
b2():
    v3 = dec v1
    jump b1(v3)
b3():
    return v1
}
";
    assert_eq!(text("9320c200e9a5"), expected);
}

#[test]
fn an_endless_loop_can_take_the_rest_of_the_code() {
    // SAMEALT AGAINEND DEC DUP 0 LESSINT IFRETALT
    let expected = "\
fn f0 {
b0(v0):
    jump b1(v0)
b1(v1):
    v2 = dec v1
    v3 = lessint v2, 0
    if v3 then b2() else b1(v2)
b2():
    return v2
}
";
    assert_eq!(text("edfaeba520c100e308"), expected);
}

#[test]
fn a_loop_with_a_break_is_left_by_the_other_return() {
    // <{ DUP IFRETALT INC }> PUSHCONT REPEATBRK DEC
    let expected = "\
fn f0 {
b0(v0, v1):
    repeat v1 in b2(v0) then b1(v0)
b1(v2):
    v3 = dec v2
    return v3
b2(v4, v5):
    if v5 then b1(v5) else b3()
b3():
    v6 = inc v5
    repeat v4 in b2(v6) then b1(v6)
}
";
    assert_eq!(text("9420e308a4e314a5"), expected);
}

#[test]
fn the_two_returns_can_be_exchanged() {
    // INVERT RET
    let expected = "\
fn f0 {
b0():
    return alt
}
";
    assert_eq!(text("edf8db30"), expected);
}

#[test]
fn code_can_be_put_before_the_return() {
    // <{ INC }> PUSHCONT ATEXIT DEC
    let expected = "\
fn f0 {
b0(v0):
    v1 = dec v0
    v2 = inc v1
    return v2
}
";
    assert_eq!(text("91a4edf3a5"), expected);
}

#[test]
fn a_number_can_choose_the_return() {
    // RETBOOL
    let expected = "\
fn f0 {
b0(v0):
    if v0 then b1() else b2()
b1():
    return
b2():
    return alt
}
";
    assert_eq!(text("db32"), expected);
}

#[test]
fn a_turn_of_a_loop_that_is_kept_for_later_is_not_followed() {
    // <{ SAMEALT }> PUSHCONT REPEAT RETALT
    let expected = "\
fn f0 {
b0(v0):
    repeat v0 in b1() then b2()
b1(v1):
    unknown jump
b2():
    return alt
}
";
    assert_eq!(text("92edfae4db31"), expected);
}

#[test]
fn code_with_a_return_written_into_it_is_not_described() {
    // <{ INC }> PUSHCONT THENRET
    let expected = "\
fn f0 {
b0():
    v0 = pushcont f1
    undescribed thenret with v0
}

fn f1 {
b0(v0):
    v1 = inc v0
    return v1
}
";
    assert_eq!(text("91a4edf6"), expected);
}

#[test]
fn a_handler_that_starts_a_loop_and_fails_again_is_given_up() {
    // Each error starts one more loop inside the others.
    assert!(text("9571e315f207ed52f207").contains("too large"));
}

#[test]
fn nothing_before_unknown_bits_is_lost() {
    // INC INC and bits that are no instruction
    let expected = "\
fn f0 {
b0(v0):
    v1 = inc v0
    v2 = inc v1
    unknown instruction with v2
}

unknown methods
";
    assert_eq!(text("a4a4f600"), expected);
}

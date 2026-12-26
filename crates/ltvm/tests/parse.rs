//! A text is read into what it was printed from, and a wrong one tells where it is wrong.

use ltvm::{Coverage, Draft, Types, WrongText, parse, print, print_typed};

/// Every form that a line can have.
const ALL: &str = "\
cell0 = x{01} cell1
cell1 = library x{02AE_}
cell2 = pruned branch x{}
cell3 = merkle proof x{8_} cell0 cell1
cell4 = merkle update x{ABCDEF0123456789}

fn f0 {
b0(v0):
    setcp 0
    method v0 with v1, v2 else b1()
b1():
    throw 11 with v0
}

fn f1 = method -2 {
b0(v0, v1) catch b2(v0):
    v2 = leq v1, v0
    v3, v4 = ldu v1, 32
    throwifnot v2, 100
    v5 = pushint_long -115792089237316195423570985008687907853269984665640564039457584007913129639936
    v6 = pushslice_long x{AB} cell0 cell1
    popctr v3, c4
    v7 = pushref cell1
    v8 = calldict v1, f3
    rshift#mod v1, x{AB} cell0 cell1, c4, cell1, f2, -5
    if v2 then b1(v3, v4) else b2()
b1(v9, v10):
    repeat v9 in b1(v2) then b2()
b2():
    dictuget v3, v4, v5 then b1() else b2(v1)
b3():
    newc then b1() else b2()
b4():
    return
b5():
    return v4, v5
b6():
    return only v4
b7():
    return only
b8():
    return alt
b9():
    return alt v1, v2
b10():
    throw 130
b11():
    throw v4 with v5
b12():
    unreachable
b13():
    jump b1(v1, v2)
b14():
    method v1 else b2()
b15():
    run v3
b16():
    run v3 with v1, v2 then f3
b17():
    run v3 then f3
b18():
    unknown instruction
b19():
    undescribed ifelse with v1
b20():
    unknown jump with v4, v5
b21():
    empty stack
b22():
    too large
}

fn f2 = method 65543 {
}

unknown methods
";

fn wrong(text: &str) -> (usize, usize, String) {
    let WrongText {
        line,
        column,
        wanted,
    } = parse(text).expect_err("the text is wrong");
    (line, column, wanted)
}

/// A line in the only block of a contract.
fn line_wrong(line: &str) -> (usize, String) {
    let text = format!("fn f0 {{\nb0():\n{line}\n    return\n}}\n");
    let (at, column, wanted) = wrong(&text);
    assert_eq!(at, 3, "{line}: {wanted}");
    (column, wanted)
}

#[test]
fn every_form_of_a_line_is_read_and_printed_again() {
    let draft = parse(ALL).expect("every line is right");
    assert_eq!(draft.coverage, Coverage::Partial);
    let text = print(&draft).replace("x{}", "x{8_}");
    assert_eq!(text, ALL.replace("x{}", "x{8_}"));
}

#[test]
fn an_empty_text_is_an_empty_module() {
    let empty = Draft {
        functions: vec![],
        cells: vec![],
        coverage: Coverage::Full,
    };
    assert_eq!(parse(""), Ok(empty.clone()));
    assert_eq!(parse("\n  \n"), Ok(empty.clone()));
    let coverage = Coverage::Partial;
    assert_eq!(parse("unknown methods"), Ok(Draft { coverage, ..empty }));
}

#[test]
fn spaces_and_empty_lines_mean_nothing() {
    let hand = "
        cell0=library x{AB}
        fn   f0=method 1{

          b0( v0 ,v1 )catch b1( ) :
        v2=add v0,v1
              if v2 then b1()else b1 ()
        b1():
        return
    }";
    let printed = "\
cell0 = library x{AB}

fn f0 = method 1 {
b0(v0, v1) catch b1():
    v2 = add v0, v1
    if v2 then b1() else b1()
b1():
    return
}
";
    let draft = parse(hand).expect("the text is right");
    assert_eq!(print(&draft), printed);
    let windows = printed.replace('\n', "\r\n");
    assert_eq!(parse(&windows), Ok(draft));
}

#[test]
fn a_text_that_makes_no_sense_is_read_and_left_to_the_check() {
    let text = "fn f0 {\nb0():\n    v1 = add v7\n    jump b9(v8)\n}\n";
    let draft = parse(text).expect("every line has a form");
    assert_eq!(print(&draft), text);
    assert!(draft.verify().is_err());
}

#[test]
fn places_have_to_follow_one_another() {
    let line = |text: &str| wrong(text);
    let expected = |line, column, wanted: &str| (line, column, wanted.to_string());
    assert_eq!(line("fn f1 {\n}"), expected(1, 4, "`f0`"));
    assert_eq!(line("cell1 = x{}"), expected(1, 1, "`cell0`"));
    assert_eq!(line("fn f0 {\nb1():"), expected(2, 1, "`b0`"));
    let twice = "fn f0 {\nb0():\n return\nb0():\n return\n}";
    assert_eq!(line(twice), expected(4, 1, "`b1`"));
    let late = "fn f0 {\n}\ncell0 = x{}";
    assert_eq!(line(late), expected(3, 1, "`fn`"));
    let after = "unknown methods\nfn f0 {\n}";
    assert_eq!(line(after), expected(2, 1, "the end of the text"));
}

#[test]
fn a_text_that_stops_early_tells_the_line_after_it() {
    let end = |text: &str| wrong(text);
    let block = "a block or `}`".to_string();
    assert_eq!(end("fn f0 {"), (2, 1, block.clone()));
    assert_eq!(end("fn f0 {\nb0():\n return\n\n"), (4, 1, block));
    let wanted = "the end of the block".to_string();
    assert_eq!(end("fn f0 {\nb0():\n    v0 = newc\n"), (4, 1, wanted));
}

#[test]
fn a_wrong_word_is_told_with_its_place() {
    let instruction = "an instruction or an exit";
    for (line, column, wanted) in [
        ("    addd v1", 5, instruction),
        ("    v1 = ", 10, instruction),
        ("    }", 5, instruction),
        ("    v1, = add", 9, "a value"),
        ("    v1 add v2", 8, "`=`"),
        ("    v+1 = add v2", 5, instruction),
        ("    v4294967296 = newc", 5, instruction),
        ("    add v1 v2", 12, "the end of the line"),
        ("    add v1,", 12, "a constant"),
        ("    add 5, v1", 12, "a constant"),
        ("    add c256", 9, "a constant"),
        ("    add x{0G}", 9, "bits"),
        ("    add x{AB", 9, "bits"),
        ("    add x{AB} cell0 5", 21, "the end of the line"),
        ("    if 5 then b0() else b0()", 8, "a value"),
        ("    if v1 else b0()", 11, "`then`"),
        ("    if v1 then b0()", 20, "`else`"),
        ("    if v1 then f0() else b0()", 16, "a block"),
        ("    jump b0", 12, "`(`"),
        ("    jump b0(v1", 15, "`)`"),
        ("    repeat v1 then b0()", 15, "`in`"),
        ("    throw 65536", 11, "the code of an error"),
        ("    throw 5 with", 17, "a value"),
        ("    throw 5 v1", 13, "the end of the line"),
        ("    method v1", 14, "`else`"),
        ("    run v1 then b0()", 17, "a function"),
        ("    return v1,", 15, "a value"),
        ("    return b0", 12, "a value"),
        ("    too long", 9, "`large`"),
        ("    empty", 10, "`stack`"),
        ("    unknown code", 13, "`jump`"),
        ("    undescribed code", 17, instruction),
        ("    unreachable v1", 17, "the end of the line"),
    ] {
        assert_eq!(line_wrong(line), (column, wanted.to_string()), "{line}");
    }
}

#[test]
fn a_wrong_head_is_told_with_its_place() {
    for (text, line, column, wanted) in [
        ("fn f0", 1, 6, "`{`"),
        ("fn f0 = 5 {", 1, 9, "`method`"),
        (
            "fn f0 = method 2147483648 {",
            1,
            16,
            "the number of a method",
        ),
        ("fn f0 = method v0 {", 1, 16, "the number of a method"),
        ("fn f0 { b0():", 1, 9, "the end of the line"),
        ("fn f0 {\n} x", 2, 3, "the end of the line"),
        ("fn f0 {\nb0()", 2, 5, "`:`"),
        ("fn f0 {\nb0:", 2, 3, "`(`"),
        ("fn f0 {\nb0() catch v1:", 2, 12, "a block"),
        ("fn f0 {\nb0(): return", 2, 7, "the end of the line"),
        ("cell0 x{}", 1, 7, "`=`"),
        ("cell0 = tree x{}", 1, 9, "bits"),
        ("cell0 = pruned x{}", 1, 16, "`branch`"),
        ("cell0 = merkle x{}", 1, 16, "`proof`"),
        ("cell0 = x{} v1", 1, 13, "the end of the line"),
        ("unknown", 1, 8, "`methods`"),
        ("hello", 1, 1, "`cell0`"),
    ] {
        assert_eq!(wrong(text), (line, column, wanted.to_string()), "{text}");
    }
}

#[test]
fn a_column_counts_signs_and_not_bytes() {
    assert_eq!(
        line_wrong("\u{a0}\u{a0}ж"),
        (3, "an instruction or an exit".into())
    );
}

#[test]
fn a_mistake_is_told_in_one_line() {
    let wrong = parse("fn f0 {\n  b0(v1 v2").expect_err("a sign is missing");
    let text = "line 2, column 9: here should be `)`";
    let _: &dyn std::error::Error = &wrong;
    assert_eq!(wrong.to_string(), text);
}

#[test]
fn types_are_not_read() {
    let text = "fn f0 {\nb0(v0):\n    v1 = inc v0\n    return v1\n}\n";
    let module = parse(text).expect("the text is right").verify();
    let module = module.expect("the module is right");
    let typed = print_typed(&module, &Types::find(&module));
    assert_eq!(wrong(&typed), (2, 6, "`)`".into()));
}

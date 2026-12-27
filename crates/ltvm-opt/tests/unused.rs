//! What goes because nobody needs it, and what has to stay.

use ltvm::{Module, parse, print};
use ltvm_opt::drop_unused;

/// The module of this text.
fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// The same text with the breaks where `print` puts them.
fn tidy(text: &str) -> String {
    print(module(text).draft())
}

fn check(before: &str, after: &str) {
    let draft = drop_unused(module(before));
    let checked = draft.verify().expect("a pass keeps a module right");
    assert_eq!(print(checked.draft()), tidy(after));
}

#[test]
fn a_value_that_nobody_reads_goes_with_all_that_it_was_made_of() {
    check(
        "fn f0 {
        b0(v0):
            v1 = newc
            v2 = isnull v1
            v3 = isnull v2
            return v0
        }",
        "fn f0 {
        b0(v0):
            return v0
        }",
    );
}

#[test]
fn work_that_can_fail_or_is_seen_from_outside_stays() {
    let text = "fn f0 {
        b0(v0, v1):
            v2 = div v0, v1
            setglob v0, 1
            v3 = ctos v1
            return
        }";
    check(text, text);
}

#[test]
fn a_block_that_no_way_leads_to_goes() {
    check(
        "fn f0 {
        b0(v0):
            if v0 then b2() else b3()
        b1():
            jump b3()
        b2():
            throw 7
        b3():
            return
        }",
        "fn f0 {
        b0(v0):
            if v0 then b1() else b2()
        b1():
            throw 7
        b2():
            return
        }",
    );
}

#[test]
fn a_parameter_that_is_only_handed_on_goes() {
    check(
        "fn f0 {
        b0(v0, v1):
            jump b1(v0, v1)
        b1(v2, v3):
            v4 = dec v2
            if v4 then b1(v4, v3) else b2(v4, v3)
        b2(v5, v6):
            return v5
        }",
        "fn f0 {
        b0(v0, v1):
            jump b1(v0)
        b1(v2):
            v4 = dec v2
            if v4 then b1(v4) else b2(v4)
        b2(v5):
            return v5
        }",
    );
}

#[test]
fn what_an_exit_makes_stays_even_if_nobody_reads_it() {
    let text = "fn f0 {
        b0(v0, v1) catch b3():
            repeat v0 in b1() then b2()
        b1(v2):
            ldiq v1, 8 then b4() else b5()
        b2():
            return
        b3(v3, v4):
            return only
        b4(v5, v6):
            return
        b5(v7):
            v8 = pushint_4 1
            v9 = pushint_4 2
            jump b4(v8, v9)
        }";
    // By another way it is not made, so it has to be brought.
    check(text, text);
}

/// These functions without values, one after another.
fn functions(own: &[(&str, &str)]) -> String {
    let functions = own.iter().enumerate();
    let functions = functions
        .map(|(place, (method, body))| format!("fn f{place} {method}{{\nb0():\n{body}\n}}\n"));
    functions.collect()
}

#[test]
fn a_function_that_nobody_can_run_goes_and_the_others_move_up() {
    let run = "v0 = getglob 1\nrun v0 then";
    let before = [
        ("", format!("v1 = pushcont_short f3\ncallref f4\n{run} f5")),
        ("", "callref f2\nreturn".into()),
        ("", "return".into()),
        ("", "throw 3".into()),
        ("", "setcp 0\nreturn".into()),
        ("", "throw 5".into()),
        ("= method 6 ", "throw 6".into()),
    ];
    let after = [
        ("", format!("callref f1\n{run} f2")),
        ("", "setcp 0\nreturn".into()),
        ("", "throw 5".into()),
        ("= method 6 ", "throw 6".into()),
    ];
    let text = |own: &[(&str, String)]| {
        let own: Vec<(&str, &str)> = own.iter().map(|(one, two)| (*one, two.as_str())).collect();
        functions(&own)
    };
    check(&text(&before), &text(&after));
}

#[test]
fn an_instruction_gives_only_what_is_read() {
    check(
        "fn f0 {
        b0(v0):
            v1, v2 = ldu v0, 32
            v3, v4 = lddict v0
            v5, v6 = lddict v0
            v7, v8 = ldi v0, 8
            return v1, v3, v6, v7, v8
        }",
        "fn f0 {
        b0(v0):
            v1 = pldu v0, 32
            v3 = plddict v0
            v6 = skipdict v0
            v7, v8 = ldi v0, 8
            return v1, v3, v6, v7, v8
        }",
    );
}

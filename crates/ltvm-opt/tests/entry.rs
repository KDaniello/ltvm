//! The way of a message from the entry to its handler.

use ltvm::{Module, parse, print};
use ltvm_opt::enter_directly;

const ENTRY: &str = "
fn f0 {
b0(v0):
    setcp 0
    method v0 else b1()
b1():
    throw 11 with v0
}
";

/// A handler of messages between contracts.
const INSIDE: &str = "fn f1 = method 0 {
b0(v0, v1):
    v2 = add v0, v1
    if v2 then b1() else b2(v2)
b1():
    throw 7
b2(v3):
    return v3
}
";
const GETTER: &str = "fn f2 = method 5 {
b0():
    v0 = pushint_4 1
    return v0
}
";

/// The module of this text.
fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// The same text with the breaks where `print` puts them.
fn tidy(text: &str) -> String {
    print(module(text).draft())
}

fn after(text: &str) -> String {
    let draft = enter_directly(module(text));
    let checked = draft.verify().expect("a pass keeps a module right");
    print(checked.draft())
}

/// The entry alone.
fn entry_of(functions: &str) -> String {
    let text = after(&format!("{ENTRY}{functions}"));
    let end = text.find("\n}\n").expect("the entry has an end") + 3;
    let (entry, _) = text.split_at(end);
    entry.to_owned()
}

#[test]
fn a_message_goes_to_its_handler_without_the_table() {
    let outside = "fn f3 = method -1 {\nb0(v0):\naccept\nreturn\n}\n";
    let expected = "fn f0 {
        b0(v0, v1, v2):
            setcp 0
            if v2 then b4() else b1(v0, v1)
        b1(v3, v4):
            v5 = add v3, v4
            if v5 then b2() else b3(v5)
        b2():
            throw 7
        b3(v6):
            return v6
        b4():
            v8 = eqint v2, -1
            if v8 then b5(v1) else b6()
        b5(v7):
            accept
            return v0
        b6():
            jump b7(v2)
        b7(v9):
            method v9 with v0, v1 else b8()
        b8():
            throw 11 with v9
        }\n";
    // Nobody asks for the handlers by number now.
    let handlers = [
        INSIDE.replace(" = method 0", ""),
        outside.replace(" = method -1", ""),
    ];
    let [inside, new_outside] = handlers;
    let expected = tidy(&format!("{expected}{inside}{GETTER}{new_outside}"));
    let text = format!("{ENTRY}{INSIDE}{GETTER}{outside}");
    assert_eq!(after(&text), expected);
}

#[test]
fn a_table_without_methods_is_not_asked() {
    let entry = entry_of(INSIDE);
    assert!(!entry.contains("method"), "{entry}");
    assert!(entry.contains("throw 11 with v7"), "{entry}");
}

#[test]
fn a_handler_that_others_call_keeps_its_number() {
    let calls = "fn f2 {\nb0(v0):\nv1 = calldict v0, v0, f1\nreturn v1\n}\n";
    let text = after(&format!("{ENTRY}{INSIDE}{calls}"));
    assert!(text.contains("fn f1 = method 0 {"), "{text}");
    assert!(text.contains("method v7 with v0, v1 else"), "{text}");
}

#[test]
fn a_handler_that_catches_errors_is_called() {
    // Its return brings back what the caller had, and only code of its own can.
    let catches = "fn f1 = method 0 {
        b0(v0) catch b2():
            v1 = ctos v0
            jump b1()
        b1():
            return
        b2(v2, v3):
            return
        }\n";
    let entry = entry_of(&format!("{catches}{GETTER}"));
    assert!(entry.contains("callref v0, f1\n    return\n"), "{entry}");
}

#[test]
fn a_handler_that_never_comes_back_ends_there() {
    let catches = "fn f1 = method 0 {
        b0(v0) catch b1():
            v1 = ctos v0
            throw 5
        b1(v2, v3):
            throw 6
        }\n";
    let entry = entry_of(&format!("{catches}{GETTER}"));
    assert!(entry.contains(") catch b2():"), "{entry}");
}

#[test]
fn an_entry_with_code_of_its_own_stays() {
    let own = ENTRY.replace("setcp 0", "accept");
    for text in [
        format!("{own}{INSIDE}"),
        format!("{ENTRY}{GETTER}").replace("f2", "f1"),
    ] {
        assert_eq!(after(&text), tidy(&text));
    }
}

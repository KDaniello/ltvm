//! Which cells need not be made, and which have to be.

use ltvm::{Module, parse, print};
use ltvm_asm::Version;
use ltvm_opt::skip_cells;

/// The first version that opens and hashes a builder.
const KNOWS: Version = Version(12);

/// The module of this text.
fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// The same text with the breaks where `print` puts them.
fn tidy(text: &str) -> String {
    print(module(text).draft())
}

/// The body of the only block, after the pass.
fn after(body: &str, version: Version) -> String {
    let text = format!("fn f0 {{\nb0(v0):\n{body}\n}}");
    let draft = skip_cells(module(&text), version);
    let checked = draft.verify().expect("a pass keeps a module right");
    print(checked.draft())
}

fn check(before: &str, expected: &str) {
    let expected = tidy(&format!("fn f0 {{\nb0(v0):\n{expected}\n}}"));
    assert_eq!(after(before, KNOWS), expected);
}

#[test]
fn a_cell_that_is_only_opened_and_hashed_is_not_made() {
    check(
        "v1 = endc v0
        v2 = ctos v1
        v3 = hashcu v1
        return v2, v3",
        "v2 = btos v0
        v3 = hashbu v0
        return v2, v3",
    );
}

#[test]
fn what_a_slice_holds_is_hashed_in_a_builder() {
    check(
        "v1 = hashsu v0
        v2 = hashsu v0
        return v1, v2",
        "v3 = newc
        v4 = stslice v0, v3
        v1 = hashbu v4
        v5 = newc
        v6 = stslice v0, v5
        v2 = hashbu v6
        return v1, v2",
    );
}

#[test]
fn a_cell_that_something_else_needs_is_made() {
    for text in [
        "v1 = endc v0\nv2 = ctos v1\nreturn v1, v2",
        "v1 = endc v0\nv2 = ctos v1\nv3 = cdepth v1\nreturn v2, v3",
        "v1 = endc v0\nv2 = ctos v1\njump b1(v1)\nb1(v3):\nreturn v3",
        "v1 = endc v0\njump b1()\nb1():\nv2 = ctos v1\nreturn v2",
        // To make it can fail, and that must be seen.
        "v1 = endc v0\nreturn",
    ] {
        check(text, text);
    }
}

#[test]
fn an_older_machine_gets_the_cells() {
    let text = "v1 = endc v0\nv2 = ctos v1\nv3 = hashsu v2\nreturn v3";
    let expected = tidy(&format!("fn f0 {{\nb0(v0):\n{text}\n}}"));
    assert_eq!(after(text, Version(11)), expected);
}

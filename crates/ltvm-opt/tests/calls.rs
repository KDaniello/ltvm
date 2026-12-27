//! Which calls can name the code itself.

use ltvm::{Module, parse, print};
use ltvm_opt::call_by_reference;

/// The module of this text.
fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// The same text with the breaks where `print` puts them.
fn tidy(text: &str) -> String {
    print(module(text).draft())
}

fn check(before: &str, expected: &str) {
    let draft = call_by_reference(module(before));
    let checked = draft.verify().expect("a pass keeps a module right");
    assert_eq!(print(checked.draft()), tidy(expected));
}

/// Functions without values: the first is the entry, and the others are methods with
/// the numbers 1, 2 and so on.
fn functions(bodies: &[&str]) -> String {
    let functions = bodies.iter().enumerate().map(|(place, body)| {
        let method = if place == 0 {
            String::new()
        } else {
            format!("= method {place} ")
        };
        format!("fn f{place} {method}{{\nb0():\n{body}\n}}\n")
    });
    functions.collect()
}

#[test]
fn a_call_names_the_code_and_the_method_keeps_its_number() {
    check(
        &functions(&["calldict f1\nreturn", "calldict f2\nreturn", "return"]),
        &functions(&["callref f1\nreturn", "callref f2\nreturn", "return"]),
    );
}

#[test]
fn code_that_comes_back_to_itself_is_called_by_its_number() {
    // f1 calls itself, f2 and f3 call each other.
    let own = "setcp 0\ncalldict f1\nreturn";
    check(
        &functions(&[
            "calldict f1\ncalldict f2\nreturn",
            own,
            "calldict f3\nreturn",
            "calldict f2\nreturn",
        ]),
        &functions(&[
            "callref f1\ncallref f2\nreturn",
            own,
            "calldict f3\nreturn",
            "calldict f2\nreturn",
        ]),
    );
}

#[test]
fn code_that_is_a_value_lies_in_the_code_around_it_too() {
    // f3 holds the code of f1, and the other f3 goes on with it.
    let taken = "v0 = pushcont_short f1\nsetglob v0, 1\nreturn";
    let run = "v0 = getglob 1\nrun v0 then f1";
    let text = functions(&[
        "return",
        "calldict f2\nreturn",
        "calldict f3\nreturn",
        taken,
    ]);
    check(&text, &text);
    // What goes on elsewhere never comes back, so nobody can call it.
    let before = functions(&["return", "calldict f3\nreturn", run, "return"]);
    let after = functions(&["return", "callref f3\nreturn", run, "return"]);
    check(&before, &after);
}

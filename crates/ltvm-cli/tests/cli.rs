//! The program as a person starts it: what it prints, and how it ends.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// What came of one start.
struct Ended {
    code: i32,
    out: String,
    err: String,
}

fn ltvm(arguments: &[&str]) -> Ended {
    let output = Command::new(env!("CARGO_BIN_EXE_ltvm"))
        .args(arguments)
        .output()
        .expect("the program is built");
    Ended {
        code: output.status.code().expect("it ends by itself"),
        out: String::from_utf8(output.stdout).expect("it prints text"),
        err: String::from_utf8(output.stderr).expect("it prints text"),
    }
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let path = path
        .join(name)
        .to_str()
        .expect("the path is text")
        .to_owned();
    assert!(Path::new(&path).is_file(), "{path}");
    path
}

/// A file of its own for each test.
fn scratch(name: &str) -> String {
    let path: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    path.to_str().expect("the path is text").to_owned()
}

/// It has failed and told why, about this file.
fn is_refused(ended: &Ended, about: &str, why: &str) {
    assert_eq!(ended.code, 1, "{}{}", ended.out, ended.err);
    assert!(ended.out.is_empty(), "{}", ended.out);
    assert!(ended.err.starts_with(about), "{}", ended.err);
    assert!(ended.err.contains(why), "{}", ended.err);
}

#[test]
fn a_contract_is_shown_as_text_that_builds_the_same_contract() {
    let contract = fixture("contracts/counter-tolk.boc");
    let shown = ltvm(&["show", &contract]);
    assert_eq!(shown.code, 0, "{}", shown.err);
    assert!(shown.out.starts_with("fn f0 {"), "{}", shown.out);

    let (text, built) = (scratch("counter.txt"), scratch("counter.boc"));
    fs::write(&text, &shown.out).expect("the folder is there");
    let checked = ltvm(&["check", &text]);
    assert_eq!(checked.code, 0, "{}", checked.err);
    assert!(checked.out.contains("right, functions:"), "{}", checked.out);
    let made = ltvm(&["build", &text, &built]);
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(made.out.contains("bits "), "{}", made.out);
    assert_eq!(ltvm(&["show", &built]).code, 0);
}

#[test]
fn the_types_are_told_if_they_are_asked_for() {
    let contract = fixture("contracts/counter-tolk.boc");
    let plain = ltvm(&["show", &contract]).out;
    let typed = ltvm(&["show", &contract, "--types"]).out;
    assert!(typed.contains(": int"), "{typed}");
    assert!(!plain.contains(": int"), "{plain}");
    assert_eq!(ltvm(&["show", "--types", &contract]).out, typed);
}

#[test]
fn a_contract_is_made_for_the_version_that_is_given() {
    let contract = fixture("contracts/usdt-wallet.boc");
    let to = scratch("wallet.boc");
    let done = ltvm(&["optimize", &contract, &to]);
    assert_eq!(done.code, 0, "{}", done.err);
    assert!(done.out.contains(" -> "), "{}", done.out);
    let asks = |path: &str| ltvm(&["show", path]).out.contains("inmsg_src");
    assert!(asks(&to));
    // An older machine does not know that instruction.
    let old = ltvm(&["optimize", &contract, &to, "--version", "9"]);
    assert_eq!(old.code, 0, "{}", old.err);
    assert!(!asks(&to));
}

#[test]
fn what_cannot_be_read_is_told_with_the_file_and_the_reason() {
    let absent = scratch("absent.boc");
    let broken = scratch("broken.boc");
    let bytes = fs::read(fixture("contracts/usdt-wallet.boc")).expect("it is there");
    let (half, _) = bytes.split_at(bytes.len() / 2);
    fs::write(&broken, half).expect("the folder is there");
    let to = scratch("nothing.boc");
    for arguments in [
        &["show", &absent][..],
        &["show", &absent, "--types"],
        &["optimize", &absent, &to],
    ] {
        is_refused(&ltvm(arguments), &absent, "");
    }
    for arguments in [&["show", &broken][..], &["optimize", &broken, &to]] {
        is_refused(&ltvm(arguments), &broken, "bytes");
    }
    assert!(!Path::new(&to).exists(), "nothing is written if it fails");
}

#[test]
fn what_is_wrong_with_a_text_is_told_with_its_place() {
    let (text, to) = (scratch("wrong.txt"), scratch("wrong.boc"));
    for (own, why) in [
        (
            "fn f0 {\nb0(v0):\n    v1 = dance v0\n    return v1\n}",
            "line 3",
        ),
        (
            "fn f0 {\nb0(v0):\n    v1 = add v0\n    return v7\n}",
            "f0 b0",
        ),
    ] {
        fs::write(&text, own).expect("the folder is there");
        is_refused(&ltvm(&["check", &text]), &text, why);
        is_refused(&ltvm(&["build", &text, &to]), &text, why);
    }
    fs::write(&text, [0xFF, 0xFE, 0x00]).expect("the folder is there");
    is_refused(&ltvm(&["check", &text]), &text, "");
}

#[test]
fn a_contract_that_is_not_understood_is_refused_and_not_guessed() {
    let contract = fixture("mainnet/Cron.boc");
    let to = scratch("cron.boc");
    let refused = ltvm(&["optimize", &contract, &to]);
    is_refused(&refused, &contract, "is not understood");
    // It can still be looked at.
    assert_eq!(ltvm(&["show", &contract]).code, 0);
}

#[test]
fn a_request_that_makes_no_sense_is_answered_with_the_usage() {
    for arguments in [
        &[][..],
        &["dance"],
        &["show"],
        &["build", "one"],
        &["optimize", "a", "b", "--version", "new"],
    ] {
        let ended = ltvm(arguments);
        assert_eq!(ended.code, 2, "{arguments:?}");
        assert!(ended.err.contains("usage:"), "{}", ended.err);
    }
    let help = ltvm(&["--help"]);
    assert_eq!((help.code, help.out.contains("usage:")), (0, true));
}

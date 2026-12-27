//! Where the context may speak for the message, and where it may not.

use ltvm::{Module, parse, print};
use ltvm_asm::Version;
use ltvm_opt::ask_context;

/// The first version whose context tells of the message.
const KNOWS: Version = Version(11);
const ENTRY: &str = "
fn f0 {
b0(v0):
    method v0 else b1()
b1():
    throw 11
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

fn after(text: &str, version: Version) -> String {
    let draft = ask_context(module(text), version);
    let checked = draft.verify().expect("a pass keeps a module right");
    print(checked.draft())
}

/// These functions after an entry that only looks for a method.
fn check(before: &str, expected: &str) {
    let expected = tidy(&format!("{ENTRY}{expected}"));
    assert_eq!(after(&format!("{ENTRY}{before}"), KNOWS), expected);
}

/// A handler of messages between contracts with this code.
fn handler(body: &str) -> String {
    format!("fn f1 = method 0 {{\nb0(v0, v1, v2, v3):\n{body}\n}}\n")
}

fn stays(functions: &str) {
    check(functions, functions);
}

#[test]
fn the_context_tells_who_has_sent_the_message_and_whether_it_came_back() {
    check(
        &handler(
            "v4 = ctos v2
            v5, v6 = ldu v4, 4
            v7, v8 = ldmsgaddr v6
            v9 = pushint_4 1
            v10 = and v5, v9
            if v10 then b1() else b2()
            b1():
            return
            b2():
            v11 = pushslice x{00}
            v12 = sdeq v7, v11
            throwifnot v12, 100
            return",
        ),
        &handler(
            "v4 = pushnull
            v5 = pushnull
            v6 = pushnull
            v7 = inmsg_src
            v8 = pushnull
            v9 = pushint_4 1
            v10 = inmsg_bounced
            if v10 then b1() else b2()
            b1():
            return
            b2():
            v11 = pushslice x{00}
            v12 = sdeq v7, v11
            throwifnot v12, 100
            return",
        ),
    );
}

#[test]
fn every_field_that_the_context_has_is_asked_of_it() {
    // Each step reads the next field: how, and what tells the same.
    let steps = [
        ("ldmsgaddr", "inmsg_src"),
        ("ldmsgaddr", ""),
        ("ldgrams", "inmsg_origvalue"),
        ("lddict", ""),
        ("ldgrams", ""),
        ("ldgrams", "inmsg_fwdfee"),
        ("ldu 64", "inmsg_lt"),
        ("ldu 32", "inmsg_utime"),
    ];
    let mut before = vec!["v4 = ctos v2\nv5 = pushint_4 4\nv7 = sdskipfirst v4, v5".to_owned()];
    let mut after = vec!["v4 = pushnull\nv5 = pushint_4 4\nv7 = pushnull".to_owned()];
    for ((reads, tells), value) in steps.into_iter().zip((8..).step_by(2)) {
        let (rest, next) = (value - 1, value + 1);
        let (op, bits) = reads.split_once(' ').unwrap_or((reads, ""));
        let bits = if bits.is_empty() {
            String::new()
        } else {
            format!(", {bits}")
        };
        before.push(format!("v{value}, v{next} = {op} v{rest}{bits}"));
        let told = if tells.is_empty() { "pushnull" } else { tells };
        after.push(format!("v{value} = {told}\nv{next} = pushnull"));
        if !tells.is_empty() {
            let used = format!("setglob v{value}, 1");
            before.push(used.clone());
            after.push(used);
        }
    }
    let whole = |lines: Vec<String>| handler(&format!("{}\nreturn", lines.join("\n")));
    check(&whole(before), &whole(after));
}

#[test]
fn the_other_coins_may_be_gone_past_without_a_look() {
    let read = |skip: &str| {
        handler(&format!(
            "v4 = ctos v2
            v5, v6 = ldu v4, 4
            v7, v8 = ldmsgaddr v6
            v9, v10 = ldmsgaddr v8
            v11, v12 = ldgrams v10
            v30 = pushint_4 1
            {skip}
            v14, v15 = ldgrams v13
            v16, v17 = ldgrams v15
            setglob v16, 1
            return"
        ))
    };
    for skip in ["v13 = skipdict v12", "v13 = sdskipfirst v12, v30"] {
        let text = after(&format!("{ENTRY}{}", read(skip)), KNOWS);
        assert!(text.contains("v16 = inmsg_fwdfee"), "{text}");
        assert!(!text.contains("ctos"), "{text}");
    }
}

#[test]
fn a_flag_that_is_read_as_a_number_has_its_sign_turned() {
    check(
        &handler(
            "v4 = ctos v2
            v5, v6 = ldu v4, 2
            v7, v8 = ldu v6, 1
            v9, v10 = ldu v8, 1
            setglob v7, 1
            throwif v9, 5
            return",
        ),
        &handler(
            "v4 = pushnull
            v5 = pushnull
            v6 = pushnull
            v11 = inmsg_bounce
            v7 = negate v11
            v8 = pushnull
            v9 = inmsg_bounced
            v10 = pushnull
            setglob v7, 1
            throwif v9, 5
            return",
        ),
    );
}

#[test]
fn a_header_can_be_read_in_several_blocks() {
    let read = |first: &str, address: &str| {
        handler(&format!(
            "{first}
            if v0 then b1(v6) else b2()
            b1(v7):
            {address}
            setglob v8, 1
            return
            b2():
            return"
        ))
    };
    check(
        &read("v4 = ctos v2\nv5, v6 = ldu v4, 4", "v8, v9 = ldmsgaddr v7"),
        &read(
            "v4 = pushnull\nv5 = pushnull\nv6 = pushnull",
            "v8 = inmsg_src\nv9 = pushnull",
        ),
    );
}

#[test]
fn a_function_that_needs_more_of_the_cell_stays() {
    let read = "v4 = ctos v2\nv5, v6 = ldu v4, 4\nv7, v8 = ldmsgaddr v6";
    for more in [
        // The rest of the header, another field, all flags at once, and one that
        // the context does not tell.
        "v9 = plddict v8",
        "v9, v10 = ldmsgaddr v8\nsetglob v9, 1",
        // Here a field is cut in two.
        "v9, v10 = ldmsgaddr v8
        v11, v12 = ldgrams v10
        v13 = skipdict v12
        v14, v15 = ldgrams v13
        v16, v17 = ldgrams v15
        v18, v19 = ldu v17, 32
        setglob v18, 1",
        "setglob v5, 1",
        "v9 = pushint_4 4\nv10 = and v5, v9\nthrowif v10, 1",
        "v9 = pushint_4 1\nv10 = or v5, v9\nthrowif v10, 1",
    ] {
        stays(&handler(&format!("{read}\n{more}\nsetglob v7, 2\nreturn")));
    }
}

#[test]
fn a_function_is_changed_only_if_every_call_brings_the_message() {
    let reads = |code: &str| format!("fn f2 = method 7 {{\nb0(v0):\n{code}\nreturn v3\n}}\n");
    let before =
        reads("v1 = ctos v0\nv2 = pushint_4 4\nv4 = sdskipfirst v1, v2\nv3, v5 = ldmsgaddr v4");
    let changed =
        reads("v1 = pushnull\nv2 = pushint_4 4\nv4 = pushnull\nv3 = inmsg_src\nv5 = pushnull");
    let own = handler("v4 = calldict v2, f2\nsetglob v4, 1\nreturn");
    check(&format!("{own}{before}"), &format!("{own}{changed}"));

    // Here one of them brings something else.
    let other =
        handler("v4 = calldict v2, f2\nv5 = calldict v3, f2\nsetglob v4, 1\nsetglob v5, 2\nreturn");
    let other = other
        .replace("calldict v3", "calldict v6")
        .replace("v5 =", "v6 = newc\nv7 = endc v6\nv5 =");
    let other = other.replace("calldict v6", "calldict v7");
    stays(&format!("{other}{before}"));

    // And here the message comes from outside too, with another header.
    let outside = "fn f3 = method -1 {\nb0(v0, v1, v2, v3):\nv4 = calldict v2, f2\nreturn\n}\n";
    stays(&format!("{own}{before}{outside}"));
}

#[test]
fn a_call_that_gives_the_sender_is_still_made() {
    let read = |start: usize, message: &str| {
        let [slice, flags, rest, sender, left] = [0, 1, 2, 3, 4].map(|own| start + own);
        format!(
            "v{slice} = ctos {message}
            v{flags}, v{rest} = ldu v{slice}, 4
            v{sender}, v{left} = ldmsgaddr v{rest}"
        )
    };
    let calls = "v20 = calldict v2, f2\nsetglob v7, 1\nsetglob v20, 2\nreturn";
    let own = handler(&format!("{}\n{calls}", read(4, "v2")));
    let other = format!(
        "fn f2 = method 7 {{\nb0(v0):\naccept\n{}\nreturn v4\n}}\n",
        read(1, "v0")
    );
    let text = after(&format!("{ENTRY}{own}{other}"), KNOWS);
    assert!(text.contains("v7 = inmsg_src"), "{text}");
    assert!(text.contains("v20 = calldict v2, f2"), "{text}");
}

#[test]
fn a_message_from_outside_has_another_header() {
    stays(
        "fn f1 = method -1 {
        b0(v0, v1, v2, v3):
            v4 = ctos v2
            v5, v6 = ldu v4, 4
            v7, v8 = ldmsgaddr v6
            setglob v7, 1
            return
        }",
    );
}

#[test]
fn an_older_machine_opens_the_message() {
    let text = format!("{ENTRY}{}", handler("v4 = ctos v2\nreturn"));
    assert_eq!(after(&text, Version(10)), tidy(&text));
}

#[test]
fn a_contract_that_changes_the_context_stays() {
    let read = "v4 = ctos v2\nv5, v6 = ldu v4, 4\nv7, v8 = ldmsgaddr v6\nsetglob v7, 1";
    for change in [
        "v9 = pushctr c7\npopctr v9, c7",
        "v9 = pushint_4 0\nsetglobvar v7, v9",
    ] {
        stays(&handler(
            &format!("{change}\n{read}\nreturn").replace("setglobvar v7", "setglobvar v3"),
        ));
    }
    let storage = "v9 = newc\nv10 = endc v9\npopctr v10, c4";
    let text = format!("{ENTRY}{}", handler(&format!("{storage}\n{read}\nreturn")));
    assert!(after(&text, KNOWS).contains("inmsg_src"));
}

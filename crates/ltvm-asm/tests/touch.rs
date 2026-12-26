//! What the table tells that an instruction touches, against the machine. For
//! `fixtures/instructions.tsv` every instruction was run on the same values in
//! worlds that differ in one part. If the answer was another one, it has read
//! that part, and if the part was not as before, it has written it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use ltvm_asm::{Control, Effect, Op, Parts, Touch, all, cell, context, control, message, stack};

const PARTS: [(&str, Parts); 6] = [
    ("storage", Parts::STORAGE),
    ("actions", Parts::ACTIONS),
    ("globals", Parts::GLOBALS),
    ("context", Parts::CONTEXT),
    ("random", Parts::RANDOM),
    ("gas", Parts::GAS),
];

/// What no run of one instruction has shown, but its code in the machine does.
/// The two worlds have no extra coins and the same prices of storage.
const NOT_SEEN: [(&str, Parts); 11] = [
    ("accept", Parts::GAS),
    ("setgaslimit", Parts::GAS),
    ("commit", Parts::STORAGE.or(Parts::ACTIONS)),
    ("getextrabalance", Parts::CONTEXT),
    ("getstoragefee", Parts::CONTEXT),
    ("getoriginalfwdfee", Parts::CONTEXT),
    ("getparam", Parts::NOTHING),
    // It takes the old seed to make the new one.
    ("addrand", Parts::RANDOM),
    // Number 6 of the context is the seed, and number 0 of the globals is the
    // context.
    ("getparamlong", Parts::RANDOM),
    ("getglobvar", Parts::NOTHING),
    ("setglobvar", Parts::CONTEXT.or(Parts::RANDOM)),
];

fn parts(text: &str) -> Parts {
    let part = |name: &str| match PARTS.iter().find(|(known, _)| *known == name) {
        Some((_, part)) => *part,
        None if name == "nothing" => Parts::NOTHING,
        None => panic!("{name} is not a part"),
    };
    text.split(',').map(part).fold(Parts::NOTHING, Parts::or)
}

/// What each instruction was seen to do.
fn seen() -> BTreeMap<String, Touch> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/instructions.tsv");
    let table = fs::read_to_string(path).expect("the answers are there");
    let line = |line: &str| {
        let [name, _, _, reads, writes, fails] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("six columns: {line}");
        };
        let touch = Touch {
            reads: parts(reads),
            writes: parts(writes),
            can_fail: fails != "never",
        };
        (name.to_owned(), touch)
    };
    table.lines().skip(1).map(line).collect()
}

/// The parts that are told and were not seen.
fn more(told: Touch, seen: Touch) -> Parts {
    let missing = |told: Parts, seen: Parts| {
        let left = PARTS.iter().map(|(_, part)| *part);
        let left = left.filter(|part| told.and(*part) != seen.and(*part));
        left.fold(Parts::NOTHING, Parts::or)
    };
    missing(told.reads, seen.reads).or(missing(told.writes, seen.writes))
}

#[test]
fn an_instruction_touches_what_the_machine_has_shown_and_little_else() {
    let known: BTreeMap<_, _> = NOT_SEEN.into_iter().collect();
    for (name, seen) in seen() {
        let op = all()
            .find(|op| op.name() == name)
            .expect("the instruction is there");
        let told = op.touch();
        assert_eq!(told.reads.or(seen.reads), told.reads, "{name} reads");
        assert_eq!(told.writes.or(seen.writes), told.writes, "{name} writes");
        // An action goes over those that are there, and no run can show it.
        let allowed = known.get(name.as_str()).copied().unwrap_or(Parts::NOTHING);
        let allowed = allowed.or(told.writes.and(Parts::ACTIONS));
        assert_eq!(more(told, seen).or(allowed), allowed, "{name} tells more");
    }
}

#[test]
fn what_never_fails_was_never_seen_to() {
    let mut count = 0;
    for (name, seen) in seen() {
        let op = all()
            .find(|op| op.name() == name)
            .expect("the instruction is there");
        assert!(op.touch().can_fail || !seen.can_fail, "{name}");
        count += usize::from(!op.touch().can_fail);
    }
    assert_eq!(count, 152);
}

#[test]
fn few_instructions_touch_anything() {
    let is_plain = |op: &Op| match op.effect() {
        Effect::Control(_) | Effect::Undescribed => false,
        Effect::Fixed { .. }
        | Effect::Counted { .. }
        | Effect::Gathered { .. }
        | Effect::Either { .. }
        | Effect::Nulls { .. }
        | Effect::Moves(_) => true,
    };
    let touches = |op: &Op| op.touch().reads.or(op.touch().writes) != Parts::NOTHING;
    let names: BTreeSet<_> = all()
        .filter(is_plain)
        .filter(touches)
        .map(Op::name)
        .collect();
    assert_eq!(names.len(), 62);
}

#[test]
fn code_that_runs_elsewhere_can_do_anything() {
    let all_parts = |op: Op| {
        let Touch { reads, writes, .. } = op.touch();
        [reads, writes] == [Parts::ALL; 2]
    };
    for op in all() {
        let runs = match op.effect() {
            Effect::Control(control) => !matches!(
                control,
                Control::PushCode(_)
                    | Control::PushDictionary
                    | Control::PushRegister
                    | Control::PopRegister
                    | Control::Throw { .. }
                    | Control::Change(_)
            ),
            Effect::Undescribed => true,
            Effect::Fixed { .. }
            | Effect::Counted { .. }
            | Effect::Gathered { .. }
            | Effect::Either { .. }
            | Effect::Nulls { .. }
            | Effect::Moves(_) => false,
        };
        assert_eq!(all_parts(op), runs, "{}", op.name());
    }
    assert!(all_parts(control::EXECUTE) && all_parts(control::CALLDICT));
}

#[test]
fn parts_are_read_as_their_names() {
    let text = |op: Op| {
        let Touch {
            reads,
            writes,
            can_fail,
        } = op.touch();
        format!("{reads} / {writes} / {can_fail}")
    };
    assert_eq!(text(cell::LDU), "nothing / nothing / true");
    assert_eq!(text(cell::SBITS), "nothing / nothing / false");
    assert_eq!(text(stack::SWAP), "nothing / nothing / false");
    assert_eq!(text(context::NOW), "context / nothing / true");
    assert_eq!(text(message::SENDMSG), "actions,context / actions / true");
    assert_eq!(
        text(control::PUSHCTR),
        "storage,actions,globals,context,random / nothing / false"
    );
    assert_eq!(
        text(control::POPCTR),
        "nothing / storage,actions,globals,context,random / true"
    );
}

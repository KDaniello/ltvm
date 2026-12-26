//! The table against the machine. `fixtures/instructions.tsv` is what the
//! official TVM answered when every instruction was run on values of all seven
//! kinds: which it takes at each place, and which it was seen to give.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use ltvm_asm::{Effect, Op, Type, all};

const KINDS: [(&str, Type); 7] = [
    ("int", Type::INT),
    ("cell", Type::CELL),
    ("slice", Type::SLICE),
    ("builder", Type::BUILDER),
    ("tuple", Type::TUPLE),
    ("cont", Type::CONT),
    ("null", Type::NULL),
];

/// Takes more than one run can show: the two values must be of the same kind,
/// and an empty dictionary fails, but not because of its kind.
const WIDER: [&str; 2] = ["condselchk", "pfxdictget"];

/// What the machine takes, and what it gives for every number of results.
struct Answer {
    takes: Vec<Type>,
    gives: Vec<Vec<Type>>,
}

fn list(text: &str) -> Vec<Type> {
    let kind = |name: &str| match KINDS.iter().find(|(known, _)| *known == name) {
        Some((_, kind)) => *kind,
        None if name == "any" => Type::ANY,
        None => panic!("{name} is not a kind"),
    };
    let one = |text: &str| text.split(" or ").map(kind).fold(Type::NEVER, Type::or);
    match text {
        "-" => vec![],
        _ => text.split(',').map(one).collect(),
    }
}

fn answers() -> BTreeMap<String, Answer> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/instructions.tsv");
    let table = fs::read_to_string(path).expect("the answers are there");
    let answer = |line: &str| {
        let [name, takes, gives, ..] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("three columns and more: {line}");
        };
        let gives = match gives {
            "fails" => vec![],
            _ => gives.split("; ").map(list).collect(),
        };
        let takes = list(takes);
        (name.to_owned(), Answer { takes, gives })
    };
    table.lines().skip(1).map(answer).collect()
}

/// What the table says of an instruction that takes and gives so many values as
/// the run did. Of two outcomes the one that tells itself by a number on top.
fn told(op: Op, answer: &Answer) -> Option<(Vec<Type>, Vec<Vec<Type>>)> {
    let flagged = |types: &[Type]| [types, &[Type::INT]].concat();
    Some(match op.effect() {
        Effect::Fixed { takes, gives } => (takes.to_vec(), vec![gives.to_vec()]),
        Effect::Either { takes, yes, no } => (takes.to_vec(), vec![flagged(yes), flagged(no)]),
        Effect::Counted { takes, gives } => {
            let given = answer.gives.iter().map(|one| vec![gives.each; one.len()]);
            (vec![takes.each; answer.takes.len()], given.collect())
        }
        Effect::Gathered { under, each, gives } => {
            let count = answer.takes.len() - under.len() - 1;
            let takes = [under, &vec![each; count], &[Type::INT]].concat();
            (takes, vec![gives.to_vec()])
        }
        Effect::Nulls { .. } | Effect::Control(_) | Effect::Moves(_) | Effect::Undescribed => {
            return None;
        }
    })
}

fn covers(told: &[Type], seen: &[Type]) -> bool {
    told.len() == seen.len()
        && told
            .iter()
            .zip(seen)
            .all(|(told, seen)| told.or(*seen) == *told)
}

#[test]
fn an_instruction_takes_the_kinds_that_the_machine_takes() {
    let answers = answers();
    for op in all() {
        let Some(answer) = answers.get(op.name()) else {
            continue;
        };
        let (takes, _) = told(op, answer).expect("only instructions that take and give are asked");
        if WIDER.contains(&op.name()) {
            assert!(covers(&takes, &answer.takes), "{}", op.name());
        } else {
            assert_eq!(takes, answer.takes, "{}", op.name());
        }
    }
}

#[test]
fn an_instruction_gives_nothing_but_what_the_table_tells() {
    let answers = answers();
    for op in all() {
        let Some(answer) = answers.get(op.name()) else {
            continue;
        };
        let (_, gives) = told(op, answer).expect("only instructions that take and give are asked");
        let is_told = |seen: &Vec<Type>| gives.iter().any(|told| covers(told, seen));
        assert!(answer.gives.iter().all(is_told), "{}", op.name());
    }
}

#[test]
fn a_value_is_unknown_only_where_it_was_put_away_before() {
    let gives_any = |op: &Op| match op.effect() {
        Effect::Fixed { gives, .. } | Effect::Gathered { gives, .. } => gives.contains(&Type::ANY),
        Effect::Either { yes, no, .. } => [yes, no].concat().contains(&Type::ANY),
        Effect::Counted { gives, .. } => gives.each == Type::ANY,
        Effect::Nulls { .. } | Effect::Control(_) | Effect::Moves(_) | Effect::Undescribed => false,
    };
    let names: Vec<_> = all().filter(gives_any).map(Op::name).collect();
    let from_tuple = [
        "untuple",
        "unpackfirst",
        "index",
        "indexvar",
        "indexq",
        "indexvarq",
        "index2",
        "index3",
        "last",
        "tpop",
    ];
    let from_register = [
        "inmsgparam",
        "getparam",
        "getparamlong",
        "getparamlong2",
        "getglob",
        "getglobvar",
    ];
    // They give back what they took.
    let the_same = ["stoptstdaddrq", "condsel", "condselchk"];
    let expected = [&from_tuple[..], &from_register, &the_same].concat();
    assert_eq!(BTreeSet::from_iter(names), BTreeSet::from_iter(expected));
}

#[test]
fn every_instruction_that_takes_and_gives_was_run() {
    let answers = answers();
    let empty = Answer {
        takes: vec![Type::ANY; 9],
        gives: vec![],
    };
    let typed: Vec<_> = all().filter(|op| told(*op, &empty).is_some()).collect();
    for op in &typed {
        assert!(answers.contains_key(op.name()), "{}", op.name());
    }
    assert_eq!(answers.len(), typed.len());
}

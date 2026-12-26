//! What holds for every module, however it came to be.
//!
//! Contracts are spoiled at random and always in the same way. Most of what
//! comes out means nothing, and the check must tell. What it lets through must
//! be written or refused, but never make `emit` panic.

use std::{fs, path::PathBuf, thread};

use ltvm::{
    Block, BlockId, Draft, Exit, FunctionId, Immediate, Inst, MethodId, Module, Target, Type,
    Types, Value, WrongText, parse, print,
};
use ltvm_asm::{Error, Op, all, assemble, disassemble};
use ltvm_cell::read;
use ltvm_emit::emit;
use ltvm_lift::lift;

const TRIES_PER_CONTRACT: usize = 400;

/// Numbers that look random. The same start gives the same numbers.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(11);
        usize::try_from(self.0 >> 33).expect("31 bits are few") % sides.max(1)
    }

    fn pick<'a, T>(&mut self, items: &'a mut [T]) -> Option<&'a mut T> {
        let place = self.next(items.len());
        items.get_mut(place)
    }
}

fn contracts() -> Vec<(String, Draft)> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let files = fs::read_dir(fixtures).expect("the contracts are there");
    let mut paths: Vec<PathBuf> = files.map(|file| file.expect("a file").path()).collect();
    paths.sort();
    let bags = paths
        .iter()
        .filter(|path| path.extension().is_some_and(|end| end == "boc"));
    bags.map(|path| {
        let tree = read(&fs::read(path).expect("a file")).expect("the contract is whole");
        (path.display().to_string(), lift(&disassemble(tree)))
    })
    .collect()
}

fn some_value(dice: &mut Dice, blocks: usize) -> Value {
    let value = dice.next(blocks * 6 + 4);
    Value(u32::try_from(value).expect("a function has few values"))
}

fn spoil(draft: &mut Draft, dice: &mut Dice, ops: &[Op]) {
    let functions = draft.functions.len();
    let methods = dice.next(functions + 3);
    let Some(function) = dice.pick(&mut draft.functions) else {
        return;
    };
    let count = function.blocks.len();
    if dice.next(20) == 0 {
        let number = i32::try_from(methods).expect("a contract has few functions");
        function.method = Some(MethodId(number));
        return;
    }
    if let Some(block) = dice.pick(&mut function.blocks) {
        spoil_block(block, dice, ops, count);
    }
}

fn spoil_block(block: &mut Block, dice: &mut Dice, ops: &[Op], count: usize) {
    let value = some_value(dice, count);
    let what = dice.next(12);
    let places = block.body.len();
    let place = dice.next(places + 1);
    match (what, dice.pick(&mut block.body)) {
        (0, Some(inst)) => inst.op = *ops.get(dice.next(ops.len())).expect("there are many"),
        (1, Some(Inst { args, .. })) => args.push(value),
        (2, Some(Inst { args, .. })) => drop(args.pop()),
        (3, Some(Inst { args, .. })) => dice.pick(args).into_iter().for_each(|arg| *arg = value),
        (4, Some(Inst { results, .. })) => drop(results.pop()),
        (5, Some(Inst { immediates, .. })) => {
            immediates.push(Immediate::Number(i64::from(value.0).into()));
        }
        (6, Some(_)) => drop(block.body.remove(place.min(places - 1))),
        (7, _) => block.exit = Exit::Return(vec![value; dice.next(3)]),
        (8, _) => block.params.push(value),
        (9, _) => {
            let mut reads = block.exit.reads_mut();
            dice.pick(&mut reads)
                .into_iter()
                .for_each(|read| **read = value);
        }
        (10, _) => {
            block.handler = (dice.next(3) > 0).then(|| Target {
                block: BlockId(dice.next(count)),
                args: vec![value; dice.next(2)],
            });
        }
        (_, _) => {
            let mut ways: Vec<_> = block.ways_mut().collect();
            if let Some(way) = dice.pick(&mut ways) {
                way.target.block = BlockId(dice.next(count + 1));
            }
        }
    }
}

/// The type of every value of every function.
fn kinds(module: &Module) -> Vec<Vec<(Value, Type)>> {
    let types = Types::find(module);
    let functions = module.draft().functions.iter().enumerate();
    let kinds = functions.map(|(place, function)| {
        let values = function.blocks.iter().flat_map(Block::makes);
        let pairs = values.map(|value| (value, types.of(FunctionId(place), value)));
        let mut pairs: Vec<_> = pairs.collect();
        pairs.sort_by_key(|(value, _)| *value);
        pairs
    });
    kinds.collect()
}

/// The same contract with all blocks but the first in the opposite order.
fn turned(module: &Module) -> Module {
    let mut draft = module.draft().clone();
    for function in &mut draft.functions {
        let count = function.blocks.len();
        for block in &mut function.blocks {
            for way in block.ways_mut() {
                let BlockId(target) = way.target.block;
                way.target.block = BlockId((count - target) % count);
            }
        }
        if let Some((_, others)) = function.blocks.split_first_mut() {
            others.reverse();
        }
    }
    draft.verify().expect("the order means nothing")
}

#[test]
fn the_order_of_blocks_does_not_change_the_types() {
    thread::scope(|scope| {
        for (name, draft) in contracts() {
            scope.spawn(move || {
                let module = draft.verify().expect("what is lifted is right");
                assert_eq!(kinds(&module), kinds(&turned(&module)), "{name}");
            });
        }
    });
}

/// Spoils every contract many times and looks at what the check lets through.
fn look_at_spoiled(look: impl Fn(&str, &Module) + Sync) {
    let ops: Vec<Op> = all().collect();
    let passed = thread::scope(|scope| {
        let contracts = contracts().into_iter().zip(1..);
        let threads: Vec<_> = contracts
            .map(|((name, draft), start)| {
                let (ops, look) = (&ops, &look);
                scope.spawn(move || {
                    let mut dice = Dice(start);
                    let mut passed = 0;
                    for _ in 0..TRIES_PER_CONTRACT / draft.functions.len() {
                        let mut spoiled = draft.clone();
                        for _ in 0..=dice.next(2) {
                            spoil(&mut spoiled, &mut dice, ops);
                        }
                        if spoiled == draft {
                            continue;
                        }
                        if let Ok(module) = spoiled.verify() {
                            passed += 1;
                            look(&name, &module);
                        }
                    }
                    (name, passed)
                })
            })
            .collect();
        let ends = threads.into_iter().map(thread::ScopedJoinHandle::join);
        ends.map(|end| end.expect("nothing has panicked"))
            .collect::<Vec<(String, usize)>>()
    });
    // If the check let nothing through, the law would say nothing.
    let all: usize = passed.iter().map(|(_, passed)| passed).sum();
    assert!(all > 100, "{passed:?}");
}

#[test]
fn what_is_checked_never_makes_emit_panic() {
    look_at_spoiled(|name, module| {
        assert_eq!(kinds(module), kinds(&turned(module)), "{name}");
        if let Ok(code) = emit(module) {
            // The cells may be too small for it, but no constant may turn out to
            // be wrong only now.
            let error = assemble(&code).err();
            let is_late = matches!(error, Some(Error::WrongOperand { .. }));
            assert!(!is_late, "{name}: {error:?}");
        }
    });
}

#[test]
fn a_checked_module_is_read_back_from_its_text() {
    look_at_spoiled(|name, module| {
        let read = parse(&print(module.draft()));
        assert_eq!(read.as_ref(), Ok(module.draft()), "{name}");
    });
}

/// Puts a sign into the text, or takes a part of it out, or doubles one.
fn spoil_text(text: &str, dice: &mut Dice) -> String {
    const SIGNS: [&str; 12] = ["v", "b", " ", ",", "(", ")", "{", "}", "=", "9", "\n", "ж"];
    let place = dice.next(text.len());
    let (before, after) = text.split_at_checked(place).unwrap_or((text, ""));
    let gone = dice.next(9);
    let (part, rest) = after.split_at_checked(gone).unwrap_or((after, ""));
    let sign = SIGNS.get(dice.next(SIGNS.len())).expect("there are many");
    match dice.next(3) {
        0 => [before, sign, after].concat(),
        1 => [before, rest].concat(),
        _ => [before, part, part, rest].concat(),
    }
}

#[test]
fn a_spoiled_text_is_read_or_refused_but_never_makes_it_panic() {
    let tries = |(name, draft): (String, Draft), start| {
        let whole = print(&draft);
        let mut dice = Dice(start);
        let mut read = 0;
        for _ in 0..TRIES_PER_CONTRACT {
            let text = spoil_text(&spoil_text(&whole, &mut dice), &mut dice);
            match parse(&text) {
                Ok(draft) => {
                    read += 1;
                    assert_eq!(parse(&print(&draft)), Ok(draft), "{name}");
                }
                Err(WrongText { line, column, .. }) => {
                    let own = text.lines().chain([""]).nth(line - 1);
                    let own = own.expect("the line is in the text");
                    assert!(column <= own.chars().count() + 1, "{name}");
                }
            }
        }
        read
    };
    let read: usize = thread::scope(|scope| {
        let contracts = contracts().into_iter().zip(1..);
        let threads: Vec<_> = contracts
            .map(|(contract, start)| scope.spawn(move || tries(contract, start)))
            .collect();
        let ends = threads.into_iter().map(thread::ScopedJoinHandle::join);
        ends.map(|end| end.expect("nothing has panicked")).sum()
    });
    assert!(read > 100, "only {read} were read");
}

//! What holds for every module, however it came to be.
//!
//! Contracts are spoiled at random and always in the same way. Most of what
//! comes out means nothing, and the check must tell. What it lets through must
//! be written or refused, but never make `emit` panic.

use std::{fs, path::PathBuf, thread};

use ltvm::{Block, BlockId, Draft, Exit, Immediate, Inst, MethodId, Target, Value};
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

#[test]
fn what_is_checked_never_makes_emit_panic() {
    let ops: Vec<Op> = all().collect();
    let passed = thread::scope(|scope| {
        let contracts = contracts().into_iter().zip(1..);
        let threads: Vec<_> = contracts
            .map(|((name, draft), start)| {
                let ops = &ops;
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
                        let Ok(module) = spoiled.verify() else {
                            continue;
                        };
                        passed += 1;
                        if let Ok(code) = emit(&module) {
                            // The cells may be too small for it, but no constant
                            // may turn out to be wrong only now.
                            let error = assemble(&code).err();
                            let is_late = matches!(error, Some(Error::WrongOperand { .. }));
                            assert!(!is_late, "{name}: {error:?}");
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

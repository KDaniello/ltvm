//! Contracts with something wrong in them.
//!
//! They are spoiled at random and always in the same way. Most of what comes out
//! means nothing, and the check must tell. What it lets through is a right module,
//! though no compiler would write it.

use std::thread;

use ltvm::{Block, BlockId, Draft, Exit, Immediate, Inst, MethodId, Module, Target, Value};
use ltvm_asm::{Op, all};

use crate::contract::contracts;

const TRIES_PER_CONTRACT: usize = 400;

/// Numbers that look random. The same start gives the same numbers.
#[derive(Clone, Debug)]
pub struct Dice(u64);

impl Dice {
    #[must_use]
    pub fn new(start: u64) -> Self {
        Self(start)
    }

    /// A number below `sides`.
    pub fn next(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(11);
        usize::try_from(self.0 >> 33).expect("31 bits are few") % sides.max(1)
    }

    /// One of these, if there are any.
    pub fn pick<'a, T>(&mut self, items: &'a mut [T]) -> Option<&'a mut T> {
        let place = self.next(items.len());
        items.get_mut(place)
    }
}

/// Spoils every contract many times and looks at what the check lets through.
pub fn look_at_spoiled(look: impl Fn(&str, &Module) + Sync) {
    let passed = thread::scope(|scope| {
        let contracts = contracts().into_iter().zip(1..);
        let threads: Vec<_> = contracts
            .map(|((name, draft), start)| {
                let look = &look;
                scope.spawn(move || {
                    let mut dice = Dice::new(start);
                    let mut passed = 0;
                    for _ in 0..TRIES_PER_CONTRACT / draft.functions.len() {
                        let mut spoiled = draft.clone();
                        for _ in 0..=dice.next(2) {
                            spoil(&mut spoiled, &mut dice);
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

fn some_op(dice: &mut Dice) -> Op {
    let place = dice.next(all().count());
    all().nth(place).expect("there are many")
}

fn some_value(dice: &mut Dice, blocks: usize) -> Value {
    let value = dice.next(blocks * 6 + 4);
    Value(u32::try_from(value).expect("a function has few values"))
}

/// Changes one thing in the draft, right or wrong.
pub fn spoil(draft: &mut Draft, dice: &mut Dice) {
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
        spoil_block(block, dice, count);
    }
}

fn spoil_block(block: &mut Block, dice: &mut Dice, count: usize) {
    let value = some_value(dice, count);
    let what = dice.next(12);
    let places = block.body.len();
    let place = dice.next(places + 1);
    match (what, dice.pick(&mut block.body)) {
        (0, Some(inst)) => inst.op = some_op(dice),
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

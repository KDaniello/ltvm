//! What holds for every module, however it came to be.
//!
//! Contracts are spoiled at random and always in the same way. Most of what
//! comes out means nothing, and the check must tell. What it lets through must
//! be written or refused, but never make `emit` panic.

use std::thread;

use ltvm::{
    Block, BlockId, Draft, FunctionId, Module, Type, Types, Value, WrongText, parse, print,
};
use ltvm_asm::{Error, assemble};
use ltvm_emit::emit;
use ltvm_fixtures::{Dice, contracts, look_at_spoiled};

const TEXTS_PER_CONTRACT: usize = 400;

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
        let mut dice = Dice::new(start);
        let mut read = 0;
        for _ in 0..TEXTS_PER_CONTRACT {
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

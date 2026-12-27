//! What holds for every module that a pass can get.
//!
//! Contracts are spoiled at random and always in the same way. What the check lets
//! through is a right module, though no compiler would write it, and a pass must keep
//! it so.

use ltvm::{Block, CallId, Draft, FunctionId, Module, Terms, Types, Value};
use ltvm_asm::Version;
use ltvm_emit::emit;
use ltvm_fixtures::{contracts, look_at_spoiled};
use ltvm_opt::{ask_context, call_by_reference, drop_unused, enter_directly, optimize, skip_cells};

/// It knows every instruction that a pass may take.
const NOW: Version = Version(12);

type Pass = fn(Module) -> Draft;

fn passes() -> [(&'static str, Pass); 5] {
    [
        ("drop_unused", drop_unused),
        ("skip_cells", |module| skip_cells(module, NOW)),
        ("ask_context", |module| ask_context(module, NOW)),
        ("call_by_reference", call_by_reference),
        ("enter_directly", enter_directly),
    ]
}

#[test]
fn a_pass_makes_a_right_module_of_every_right_one() {
    look_at_spoiled(|name, module| {
        for (pass, run) in passes() {
            let after = run(module.clone()).verify();
            let after = after.unwrap_or_else(|rejected| panic!("{name}, {pass}: {rejected}"));
            let known = |module: &Module| module.draft().coverage;
            assert_eq!(known(&after), known(module), "{name}, {pass}");
        }
        // What could be written before can be written still.
        let after = optimize(module.clone(), NOW);
        if emit(module).is_ok() {
            assert_eq!(emit(&after).err(), None, "{name}");
        }
    });
}

#[test]
fn a_pass_finds_nothing_more_the_second_time() {
    look_at_spoiled(|name, module| {
        for (pass, run) in passes() {
            let once = run(module.clone()).verify().expect("the law above");
            let twice = run(once.clone());
            assert_eq!(twice, *once.draft(), "{name}, {pass}");
        }
    });
}

/// The same module with other names in the same order.
fn renamed(module: &Module, name: impl Fn(u32) -> u32) -> Module {
    let mut draft = module.draft().clone();
    let change = |value: &mut Value| value.0 = name(value.0);
    for block in draft.functions.iter_mut().flat_map(|own| &mut own.blocks) {
        block.params.iter_mut().for_each(change);
        for inst in &mut block.body {
            inst.args.iter_mut().for_each(change);
            inst.results.iter_mut().for_each(change);
        }
        block.exit.reads_mut().into_iter().for_each(change);
        for way in block.ways_mut() {
            way.target.args.iter_mut().for_each(change);
        }
    }
    draft.verify().expect("a name means nothing")
}

/// The type of each value, and its formula in each chain of calls.
fn told(module: &Module) -> Vec<String> {
    let (types, terms) = (Types::find(module), Terms::find(module));
    let mut told = Vec::new();
    for (place, function) in module.draft().functions.iter().enumerate() {
        let id = FunctionId(place);
        let values: Vec<Value> = function.blocks.iter().flat_map(Block::makes).collect();
        told.extend(values.iter().map(|own| types.of(id, *own).to_string()));
        let calls = (0..).map(CallId).zip(terms.calls());
        for (call, _) in calls.filter(|(_, call)| call.function == id) {
            let texts = values.iter().map(|own| terms.text(terms.of(call, *own)));
            told.extend(texts);
        }
    }
    told
}

#[test]
fn how_great_the_names_are_changes_nothing() {
    for (name, draft) in contracts() {
        let module = draft.verify().expect("what is lifted is right");
        // With great gaps between the names, a list with a place for each of them would
        // not fit into any memory.
        let great = renamed(&module, |own| 20_000 * own + 7);
        assert_eq!(told(&great), told(&module), "{name}");
        assert_eq!(emit(&great), emit(&module), "{name}");
        let [great, usual] = [great, module].map(|module| emit(&optimize(module, NOW)));
        assert_eq!(great, usual, "{name}");
    }
}

#[test]
fn an_old_machine_gets_no_new_instruction() {
    let newest = |draft: &Draft| {
        let blocks = draft.functions.iter().flat_map(|function| &function.blocks);
        let insts = blocks.flat_map(|block| &block.body);
        insts.map(|inst| inst.op.since()).max()
    };
    for (name, draft) in contracts() {
        let before = newest(&draft);
        let module = draft.verify().expect("what is lifted is right");
        let after = optimize(module, Version(0));
        assert!(newest(after.draft()) <= before, "{name}");
    }
}

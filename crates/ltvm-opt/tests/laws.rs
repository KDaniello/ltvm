//! What holds for every module that a pass can get.
//!
//! Contracts are spoiled at random and always in the same way. What the check lets
//! through is a right module, though no compiler would write it, and a pass must keep
//! it so.

use ltvm::{Draft, Module};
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

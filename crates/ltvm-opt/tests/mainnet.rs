//! Contracts that run in the network, after all passes.
//!
//! `mainnet.tsv` tells of each whether all of it can be written again, and the passes
//! must not change that.

use ltvm_asm::{Version, assemble, disassemble};
use ltvm_cell::{read, write};
use ltvm_emit::emit;
use ltvm_fixtures::{Contract, for_each};
use ltvm_lift::lift;
use ltvm_opt::optimize;

/// The version of the machine that the network runs.
const NOW: Version = Version(13);

#[test]
fn a_contract_that_can_be_written_can_be_written_after_all_passes() {
    for_each(|contract| {
        let Contract {
            name,
            is_rebuilt,
            tree,
        } = contract;
        let draft = lift(&disassemble(tree.clone()));
        let module = draft.verify().expect("what is lifted is right");
        match emit(&optimize(module, NOW)) {
            Ok(code) => {
                assert!(is_rebuilt, "{name}");
                let tree = assemble(&code).unwrap_or_else(|error| panic!("{name}: {error}"));
                assert!(read(&write(&tree)).is_ok(), "{name}");
            }
            Err(error) => assert!(!is_rebuilt, "{name}: {error}"),
        }
    });
}

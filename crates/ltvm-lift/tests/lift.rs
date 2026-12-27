use std::{fs, path::PathBuf};

use ltvm::{Block, Coverage, Draft, Exit, MethodId, Reason};
use ltvm_asm::{Body, BodyId, Code, Command, End, Method, Methods, context, disassemble, stack};
use ltvm_cell::{CellId, Tree, read};
use ltvm_lift::lift;

const CONTRACTS: [&str; 11] = [
    "acton-counter",
    "acton-jetton-wallet",
    "acton-multisig-order",
    "acton-notcoin-wallet",
    "acton-root-dns",
    "counter-func",
    "counter-tact",
    "counter-tolk",
    "usdt-minter",
    "usdt-wallet",
    "wallet-v5",
];

fn contract(name: &str) -> Tree {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let bytes = fs::read(fixtures.join(format!("{name}.boc"))).expect("the contract is there");
    read(&bytes).expect("the contract is whole")
}

fn cell() -> CellId {
    contract("counter-tolk").root()
}

fn body(commands: Vec<Command>, end: End) -> Body {
    Body { commands, end }
}

fn code(bodies: Vec<Body>, methods: Methods) -> Code {
    Code {
        cells: contract("counter-tolk").into_cells(),
        bodies,
        entry: BodyId(0),
        methods,
    }
}

fn unknown(reason: Reason) -> Exit {
    Exit::Unknown {
        reason,
        values: vec![],
    }
}

fn exits(module: &Draft) -> Vec<Exit> {
    let blocks = module
        .functions
        .iter()
        .flat_map(|function| &function.blocks);
    blocks.map(|block| block.exit.clone()).collect()
}

#[test]
fn every_method_of_a_contract_becomes_a_function_after_the_entry() {
    for name in CONTRACTS {
        let code = disassemble(contract(name));
        let Methods::Found { methods, .. } = &code.methods else {
            panic!("{name} has a table");
        };
        let expected: Vec<Option<MethodId>> = [None]
            .into_iter()
            .chain(methods.iter().map(|method| Some(method.number)))
            .collect();
        let module = lift(&code);
        let numbers: Vec<Option<MethodId>> = module
            .functions
            .iter()
            .map(|function| function.method)
            .collect();
        // What follows them is code that several of them share.
        let (own, shared) = numbers.split_at(expected.len());
        assert_eq!(own, expected, "{name}");
        assert!(shared.iter().all(Option::is_none), "{name}");
        assert_eq!(module.coverage, Coverage::Full, "{name}");
    }
}

#[test]
fn code_without_commands_takes_and_returns_nothing() {
    let module = lift(&code(vec![body(vec![], End::Finished)], Methods::Absent));
    let empty = Block {
        params: vec![],
        body: vec![],
        exit: Exit::Return(vec![]),
        handler: None,
    };
    assert_eq!(module.functions.len(), 1);
    assert_eq!(module.functions[0].blocks, [empty]);
}

#[test]
fn a_command_that_is_not_described_is_named() {
    let commands = [stack::DEPTH, context::SETCP].map(|op| Command {
        op,
        operands: vec![],
    });
    let module = lift(&code(
        vec![body(commands.to_vec(), End::Finished)],
        Methods::Absent,
    ));
    let reason = Reason::UndescribedInstruction(stack::DEPTH);
    assert_eq!(exits(&module), [unknown(reason)]);
}

#[test]
fn lifting_goes_on_in_the_next_cell() {
    let bodies = vec![
        body(vec![], End::Next(BodyId(2))),
        body(vec![], End::Finished),
        body(vec![], End::Unknown),
    ];
    let module = lift(&code(bodies, Methods::Absent));
    assert_eq!(exits(&module), [unknown(Reason::UnknownInstruction)]);
}

#[test]
fn a_table_that_is_not_read_whole_leaves_the_module_partial() {
    let method = Method {
        number: MethodId(7),
        body: BodyId(0),
    };
    let found = |unread| Methods::Found {
        key_bits: 19,
        methods: vec![method],
        unread,
    };
    for (methods, functions, coverage) in [
        (Methods::Absent, 1, Coverage::Full),
        (found(vec![]), 2, Coverage::Full),
        (found(vec![cell()]), 2, Coverage::Partial),
        (Methods::Unknown, 1, Coverage::Partial),
    ] {
        let module = lift(&code(vec![body(vec![], End::Finished)], methods));
        assert_eq!(module.functions.len(), functions);
        assert_eq!(module.coverage, coverage);
    }
}

#[test]
fn every_contract_is_understood_to_every_end() {
    for name in CONTRACTS {
        let module = lift(&disassemble(contract(name)));
        for exit in exits(&module) {
            let is_known = !matches!(exit, Exit::Unknown { .. });
            assert!(is_known, "{name}: {exit:?}");
        }
    }
}

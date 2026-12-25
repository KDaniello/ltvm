//! Real contracts: the method tables and the number of commands, compared with
//! the C++ tools of TON.

use std::{fs, path::PathBuf};

use ltvm_asm::{Code, End, Methods, disassemble};

fn code(name: &str) -> Code {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let bytes = fs::read(fixtures.join(format!("{name}.boc"))).expect("the contract is there");
    disassemble(ltvm_cell::read(&bytes).expect("the contract is whole"))
}

#[test]
fn method_tables_are_those_that_ton_sees() {
    for (name, expected) in [
        ("acton-counter", vec![0, 117_456]),
        ("acton-jetton-wallet", vec![0, 97_026]),
        ("acton-multisig-order", vec![0, 123_832]),
        ("acton-notcoin-wallet", vec![0, 97_026, 100_881]),
        ("acton-root-dns", vec![0, 123_660]),
        ("counter-func", vec![0, 65_543]),
        // Tact puts the table into a continuation and handles messages itself.
        ("counter-tact", vec![65_543]),
        ("counter-tolk", vec![0, 65_543]),
        ("usdt-minter", vec![0, 20, 78_683, 103_289, 106_029]),
        ("usdt-wallet", vec![0, 97_026, 100_881]),
        (
            "wallet-v5",
            vec![0, 78_748, 81_467, 85_143, 88_459, 117_729, -1],
        ),
    ] {
        let Methods::Found {
            key_bits: 19,
            methods,
            unread,
        } = code(name).methods
        else {
            panic!("{name} has a table");
        };
        assert_eq!(unread, [], "{name}");
        let numbers: Vec<i32> = methods.iter().map(|method| method.number.0).collect();
        assert_eq!(numbers, expected, "{name}");
    }
}

#[test]
fn every_contract_is_understood_whole() {
    for (name, commands) in [
        ("acton-counter", 49),
        ("acton-jetton-wallet", 379),
        ("acton-multisig-order", 420),
        ("acton-notcoin-wallet", 376),
        ("acton-root-dns", 145),
        ("counter-func", 25),
        ("counter-tact", 81),
        ("counter-tolk", 23),
        ("usdt-minter", 837),
        ("usdt-wallet", 571),
        ("wallet-v5", 323),
    ] {
        let bodies = code(name).bodies;
        assert!(bodies.iter().all(|body| body.end != End::Unknown), "{name}");
        let found: usize = bodies.iter().map(|body| body.commands.len()).sum();
        assert_eq!(found, commands, "{name}");
    }
}

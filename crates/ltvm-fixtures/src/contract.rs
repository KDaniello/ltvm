//! Contracts from the files beside the crates, and modules from a text.

use std::{fs, path::PathBuf, thread};

use ltvm::{Draft, Module, parse};
use ltvm_asm::disassemble;
use ltvm_cell::{Tree, read};
use ltvm_lift::lift;

/// A contract that runs in the network.
#[derive(Clone, Debug)]
pub struct Contract {
    pub name: String,
    /// Whether the whole of it comes back from the IR, as the table tells.
    pub is_rebuilt: bool,
    pub tree: Tree,
}

/// The contracts whose source is known, by their names.
#[must_use]
pub fn contracts() -> Vec<(String, Draft)> {
    let files = fs::read_dir(fixtures().join("contracts")).expect("the contracts are there");
    let mut paths: Vec<PathBuf> = files.map(|file| file.expect("a file").path()).collect();
    paths.sort();
    paths.retain(|path| path.extension().is_some_and(|end| end == "boc"));
    let lifted = paths.iter().map(|path| {
        let name = path.file_stem().expect("a file has a name");
        let name = name.to_string_lossy().into_owned();
        (name, lift(&disassemble(tree(path))))
    });
    lifted.collect()
}

/// The contracts of the network, in the order of the table.
#[must_use]
pub fn mainnet() -> Vec<Contract> {
    let table = fs::read_to_string(fixtures().join("mainnet.tsv")).expect("the table is there");
    let lines = table.lines().skip(1).map(|line| {
        let mut columns = line.split('\t');
        let name = columns.next().expect("a name").to_owned();
        let is_rebuilt = columns.nth(1).expect("yes or no") == "yes";
        let path = fixtures().join("mainnet").join(format!("{name}.boc"));
        let tree = tree(&path);
        Contract {
            name,
            is_rebuilt,
            tree,
        }
    });
    lines.collect()
}

/// Does the same with every contract of the network, on several threads at once.
pub fn for_each(check: impl Fn(&Contract) + Sync) {
    let contracts = mainnet();
    let threads = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for first in 0..threads {
            // Large contracts stand next to each other, so each thread takes every
            // n-th one.
            let own = contracts.iter().skip(first).step_by(threads);
            let check = &check;
            scope.spawn(move || own.for_each(check));
        }
    });
}

/// The module of this text. Panics with the reason if it is not one.
#[must_use]
pub fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft
        .verify()
        .unwrap_or_else(|rejected| panic!("{rejected}\n{text}"))
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn tree(path: &PathBuf) -> Tree {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    read(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

//! What each request does. Everything it reads and writes is a file.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use ltvm::{Draft, Module, Types, parse, print, print_typed};
use ltvm_asm::{Version, assemble, disassemble};
use ltvm_cell::{CellId, Tree, read, write};
use ltvm_emit::emit;
use ltvm_lift::lift;
use ltvm_opt::optimize;

use crate::request::{Kinds, Request, usage};

/// The text to print, or the reason why there is none.
type Told = Result<String, String>;

/// How long a contract is. Cells that are the same count once, as in the network.
struct Size {
    bits: usize,
    cells: usize,
}

impl Size {
    fn of(tree: &Tree) -> Self {
        let mut size = Self { bits: 0, cells: 0 };
        let mut left = vec![tree.root()];
        let mut seen: BTreeSet<CellId> = BTreeSet::new();
        while let Some(id) = left.pop() {
            if seen.insert(id) {
                let cell = tree.cell(id);
                size.bits += cell.bits();
                size.cells += 1;
                left.extend(cell.refs());
            }
        }
        size
    }
}

pub(crate) fn run(request: &Request) -> Told {
    match request {
        Request::Show { contract, kinds } => show(contract, *kinds),
        Request::Check { module } => check(module),
        Request::Build { module, to } => build(module, to),
        Request::Optimize {
            contract,
            to,
            version,
        } => shorten(contract, to, *version),
        Request::Help => Ok(usage()),
    }
}

fn show(contract: &Path, kinds: Kinds) -> Told {
    let draft = lift(&disassemble(read_tree(contract)?));
    if kinds == Kinds::Untold {
        return Ok(print(&draft));
    }
    let module = checked(draft, contract)?;
    Ok(print_typed(&module, &Types::find(&module)))
}

fn check(path: &Path) -> Told {
    let module = read_module(path)?;
    let functions = module.draft().functions.len();
    Ok(format!("{}: right, functions: {functions}", path.display()))
}

fn build(path: &Path, to: &Path) -> Told {
    let module = read_module(path)?;
    let size = write_code(&module, path, to)?;
    Ok(format!(
        "{}: bits {}, cells {}",
        to.display(),
        size.bits,
        size.cells
    ))
}

fn shorten(contract: &Path, to: &Path, version: Version) -> Told {
    let tree = read_tree(contract)?;
    let before = Size::of(&tree);
    let module = checked(lift(&disassemble(tree)), contract)?;
    let after = write_code(&optimize(module, version), contract, to)?;
    Ok(format!(
        "{}: bits {} -> {}, cells {} -> {}",
        to.display(),
        before.bits,
        after.bits,
        before.cells,
        after.cells
    ))
}

fn read_tree(path: &Path) -> Result<Tree, String> {
    let bytes = fs::read(path).map_err(|error| about(path, &error))?;
    read(&bytes).map_err(|error| about(path, &error))
}

fn read_module(path: &Path) -> Result<Module, String> {
    let text = fs::read_to_string(path).map_err(|error| about(path, &error))?;
    let draft = parse(&text).map_err(|wrong| about(path, &wrong))?;
    checked(draft, path)
}

fn checked(draft: Draft, path: &Path) -> Result<Module, String> {
    draft.verify().map_err(|rejected| about(path, &rejected))
}

/// Writes the module to the file as a bag of cells.
fn write_code(module: &Module, from: &Path, to: &Path) -> Result<Size, String> {
    let code = emit(module).map_err(|error| about(from, &error))?;
    let tree = assemble(&code).map_err(|error| about(from, &error))?;
    let bytes = write(&tree);
    fs::write(to, &bytes).map_err(|error| about(to, &error))?;
    // Only the bag tells how many of the cells are the same.
    let written = read(&bytes).map_err(|error| about(to, &error))?;
    Ok(Size::of(&written))
}

fn about(path: &Path, error: &impl ToString) -> String {
    let path: PathBuf = path.into();
    format!("{}: {}", path.display(), error.to_string())
}

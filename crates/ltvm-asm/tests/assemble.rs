//! Commands back to cells.

use std::{fs, path::PathBuf};

use ltvm_asm::{
    Body, BodyId, Code, Command, Data, End, Error, Layout, Method, MethodId, Methods, Op, Operand,
    Register, all, arithmetic, assemble, cell, context, control, dictionary, disassemble, stack,
};
use ltvm_cell::{Bits, Cell, Cells, Tree, read, write};

fn command(op: Op, operands: &[Operand]) -> Command {
    let operands = operands.to_vec();
    Command { op, operands }
}

fn number(number: i64) -> Operand {
    Operand::Number(number.into())
}

fn body(commands: Vec<Command>) -> Body {
    let end = End::Finished;
    Body { commands, end }
}

fn code(bodies: Vec<Body>) -> Code {
    Code {
        cells: Cells::default(),
        bodies,
        entry: BodyId(0),
        methods: Methods::Absent,
    }
}

/// The bits of the first cell.
fn root(tree: &Tree) -> String {
    let cell = tree.cell(tree.root());
    let digits = cell.data().iter().map(|byte| format!("{byte:02x}"));
    digits.collect()
}

fn one(op: Op, operands: &[Operand]) -> Result<String, Error> {
    assemble(&code(vec![body(vec![command(op, operands)])])).map(|tree| root(&tree))
}

#[test]
fn real_contracts_come_back_to_the_same_cells() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let mut count = 0;
    for entry in fs::read_dir(fixtures).expect("the contracts are there") {
        let path = entry.expect("the folder can be read").path();
        if path.extension().is_none_or(|extension| extension != "boc") {
            continue;
        }
        let bytes = fs::read(&path).expect("the contract is there");
        let code = disassemble(read(&bytes).expect("the contract is whole"));
        let tree = assemble(&code).expect("the contract is understood");
        // The order of cells in a bag is free, so what was read is compared.
        let again = disassemble(read(&write(&tree)).expect("the bag is whole"));
        assert_eq!(again.bodies, code.bodies, "{}", path.display());
        assert_eq!(assemble(&again), Ok(tree), "{}", path.display());
        count += 1;
    }
    assert_eq!(count, 11);
}

#[test]
fn operands_are_written_as_they_are_read() {
    for (op, operands, hex) in [
        (arithmetic::ADDINT, vec![number(-5)], "a6fb"),
        (control::THROWIFNOT, vec![number(100)], "f2e064"),
        (cell::LDU, vec![number(32)], "d31f"),
        (
            stack::PUXC,
            vec![Operand::Stack(0), Operand::Stack(1)],
            "5202",
        ),
        (context::SETCP, vec![number(0)], "ff00"),
        (arithmetic::PUSHINT_LONG, vec![number(5)], "82000005"),
        (arithmetic::PUSHINT_LONG, vec![number(-1)], "8207ffff"),
        (
            arithmetic::PUSHINT_LONG,
            vec![number(1 << 20)],
            "8208100000",
        ),
        (
            control::PUSHCTR,
            vec![Operand::Register(Register(4))],
            "ed44",
        ),
    ] {
        assert_eq!(one(op, &operands).as_deref(), Ok(hex), "{}", op.name());
    }
}

#[test]
fn an_operand_that_does_not_fit_is_refused() {
    for (op, operands) in [
        (arithmetic::ADDINT, vec![number(128)]),
        (cell::LDU, vec![number(0)]),
        (cell::LDU, vec![Operand::Stack(1)]),
        (cell::LDU, vec![]),
        (stack::PUSH, vec![Operand::Stack(1)]),
        (stack::XCHG_IJ, vec![Operand::Stack(5), Operand::Stack(3)]),
        (control::PUSHCTR, vec![Operand::Register(Register(6))]),
    ] {
        // The second place is the wrong one: it must be deeper than the first.
        let index = usize::from(op == stack::XCHG_IJ);
        let error = Error::WrongOperand { op, index };
        assert_eq!(one(op, &operands), Err(error), "{}", op.name());
    }
}

#[test]
fn code_longer_than_a_cell_goes_on_in_the_next() {
    let commands = vec![command(arithmetic::ADD, &[]); 300];
    let tree = assemble(&code(vec![body(commands.clone())])).expect("the code is right");
    let bits: Vec<usize> = tree.cells().iter().map(Cell::bits).collect();
    assert_eq!(bits, [1016, 1016, 368]);
    let again = disassemble(tree);
    let found = again.bodies.iter().flat_map(|body| body.commands.clone());
    assert_eq!(found.collect::<Vec<_>>(), commands);
}

#[test]
fn carried_code_takes_the_shortest_form_that_has_room() {
    for (commands, name) in [
        (15, "pushcont_short"),
        (16, "pushcont"),
        (125, "pushcont"),
        (126, "pushrefcont"),
    ] {
        let push = command(cell::PUSHCONT_SHORT, &[Operand::Code(BodyId(1))]);
        let inner = body(vec![command(arithmetic::ADD, &[]); commands]);
        let tree = assemble(&code(vec![body(vec![push]), inner])).expect("the code is right");
        let again = disassemble(tree);
        assert_eq!(again.bodies[0].commands[0].op.name(), name, "{commands}");
        assert_eq!(again.bodies[1].commands.len(), commands);
    }
}

#[test]
fn a_method_table_is_built_from_the_methods() {
    let table = [Operand::Methods, number(19)];
    let entry = body(vec![
        command(dictionary::DICTPUSHCONST, &table),
        command(dictionary::DICTIGETJMPZ, &[]),
    ]);
    let bodies = [arithmetic::INC, arithmetic::DEC, arithmetic::NOT];
    let bodies = bodies.map(|op| body(vec![command(op, &[])]));
    let mut contract = code([entry].into_iter().chain(bodies).collect());
    // Out of order: the keys of the table are not signed, so -1 is the last.
    let numbers = [(-1, 1), (0, 2), (65543, 3)];
    let methods: Vec<Method> = numbers
        .iter()
        .map(|(number, body)| Method {
            number: MethodId(*number),
            body: BodyId(*body),
        })
        .collect();
    contract.methods = Methods::Found {
        key_bits: 19,
        methods,
        unread: vec![],
    };
    let again = disassemble(assemble(&contract).expect("the code is right"));
    let Methods::Found { methods, .. } = &again.methods else {
        panic!("the table is there");
    };
    let found = methods.iter().map(|method| {
        let name = again.bodies[method.body.0].commands[0].op.name();
        (method.number.0, name)
    });
    let expected = [(0, "dec"), (65543, "not"), (-1, "inc")];
    assert_eq!(found.collect::<Vec<_>>(), expected);
}

#[test]
fn code_that_leads_to_itself_is_refused() {
    let commands = vec![command(cell::PUSHCONT, &[Operand::Code(BodyId(0))])];
    let error = Error::EndlessCode { body: BodyId(0) };
    assert_eq!(assemble(&code(vec![body(commands)])), Err(error));
}

#[test]
fn code_that_is_not_understood_is_not_written_anew() {
    let mut unknown = body(vec![]);
    unknown.end = End::Unknown;
    let error = Error::UnknownCode { body: BodyId(0) };
    assert_eq!(assemble(&code(vec![unknown])), Err(error));
}

/// Something of every kind, small and great.
fn operands() -> Vec<Operand> {
    let slice = |bytes: usize, bits: usize| {
        let bits = Bits::new(vec![0xAA; bytes], bits).expect("the bytes hold the bits");
        let refs = vec![];
        Operand::Slice(Data { bits, refs })
    };
    let numbers = [-(1 << 40), -129, -16, -1, 0, 1, 5, 200, 255, 300, 1 << 40];
    let places = [-3, -1, 0, 1, 15, 16, 255, 256];
    let registers = [0, 4, 5, 6, 7, 8].map(|number| Operand::Register(Register(number)));
    let slices = [slice(0, 0), slice(1, 8), slice(1, 3), slice(100, 800)];
    let mut samples: Vec<Operand> = numbers.map(number).to_vec();
    samples.extend(places.map(Operand::Stack));
    samples.extend(registers);
    samples.extend(slices);
    samples
}

#[test]
fn an_operand_fits_exactly_if_it_can_be_written() {
    let samples = operands();
    let mut fitting = 0;
    for op in all() {
        // One operand is changed at a time, the others stay the first that fits.
        let carries =
            |layout: &Layout| matches!(layout, Layout::Cell | Layout::CodeRef | Layout::Code(_));
        if op.layout().iter().any(carries) {
            continue;
        }
        let count = op.layout().len();
        for one_operand in &samples {
            for other in &samples {
                let operands: Vec<Operand> = [one_operand, other, other]
                    .into_iter()
                    .take(count)
                    .cloned()
                    .collect();
                let written = one(op, &operands);
                match op.misfit(&operands) {
                    None => {
                        fitting += 1;
                        assert!(written.is_ok(), "{} {operands:?}", op.name());
                    }
                    Some(index) => {
                        let error = Error::WrongOperand { op, index };
                        assert_eq!(written, Err(error), "{} {operands:?}", op.name());
                    }
                }
                if count < 2 {
                    break;
                }
            }
        }
        let many = vec![Operand::Methods; count + 1];
        assert!(op.misfit(&many).is_some(), "{}", op.name());
    }
    assert!(fitting > 1000, "{fitting}");
}

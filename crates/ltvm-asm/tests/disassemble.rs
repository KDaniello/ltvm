use ltvm_asm::{
    Body, BodyId, Code, Command, Data, End, Method, MethodId, Methods, Op, Operand, Register,
    arithmetic, cell, context, control, debug, dictionary, disassemble, stack,
};
use ltvm_cell::{Bits, CellId, Tree, read};

const ENTRY: &str = "ff00f4a413f4bcf2c80b";
const WITHDRAW: &str = "5301bbf2e064a1";

/// A tree of ordinary cells of whole bytes. The first one is the root.
fn tree(cells: &[(&str, &[u8])]) -> Tree {
    let mut body = Vec::new();
    for (hex, refs) in cells {
        let digits: Vec<u32> = hex.chars().filter_map(|sign| sign.to_digit(16)).collect();
        let count = |length| u8::try_from(length).expect("a short cell");
        body.extend([count(refs.len()), count(digits.len())]);
        let bytes = digits
            .chunks(2)
            .map(|pair| pair.iter().fold(0, |byte, digit| byte * 16 + digit));
        body.extend(bytes.map(|byte| u8::try_from(byte).expect("two digits make a byte")));
        body.extend(*refs);
    }
    let count = u8::try_from(cells.len()).expect("few cells");
    let size = u16::try_from(body.len()).expect("few bytes").to_be_bytes();
    let mut bag = vec![
        0xB5, 0xEE, 0x9C, 0x72, 1, 2, count, 1, 0, size[0], size[1], 0,
    ];
    bag.extend(body);
    read(&bag).expect("the bag is whole")
}

fn command(op: Op, operands: &[Operand]) -> Command {
    let operands = operands.to_vec();
    Command { op, operands }
}

fn entry_commands() -> Vec<Command> {
    let table = [Operand::Methods, Operand::Number(19.into())];
    vec![
        command(context::SETCP, &[Operand::Number(0.into())]),
        command(dictionary::DICTPUSHCONST, &table),
        command(dictionary::DICTIGETJMPZ, &[]),
        command(control::THROWARG, &[Operand::Number(11.into())]),
    ]
}

fn withdraw_commands() -> Vec<Command> {
    vec![
        command(stack::PUSH2, &[Operand::Stack(0), Operand::Stack(1)]),
        command(arithmetic::LEQ, &[]),
        command(control::THROWIFNOT, &[Operand::Number(100.into())]),
        command(arithmetic::SUB, &[]),
    ]
}

fn names(body: &Body) -> Vec<&'static str> {
    body.commands
        .iter()
        .map(|command| command.op.name())
        .collect()
}

fn root_and_child(tree: &Tree) -> (CellId, CellId) {
    let root = tree.root();
    let child = tree
        .cell(root)
        .refs()
        .first()
        .expect("the root refers to a cell");
    (root, *child)
}

fn found(methods: Methods) -> (Vec<Method>, Vec<CellId>) {
    match methods {
        Methods::Found {
            key_bits: _,
            methods,
            unread,
        } => (methods, unread),
        Methods::Absent | Methods::Unknown => panic!("the contract has a table"),
    }
}

#[test]
fn a_whole_contract_is_taken_apart() {
    let tree = tree(&[(ENTRY, &[1]), (&format!("d3{WITHDRAW}"), &[])]);
    let entry = Body {
        commands: entry_commands(),
        end: End::Finished,
    };
    let withdraw = Body {
        commands: withdraw_commands(),
        end: End::Finished,
    };
    let method = Method {
        number: MethodId(0),
        body: BodyId(1),
    };
    let expected = Code {
        cells: tree.clone().into_cells(),
        bodies: vec![entry, withdraw],
        entry: BodyId(0),
        methods: Methods::Found {
            key_bits: 19,
            methods: vec![method],
            unread: vec![],
        },
    };
    assert_eq!(disassemble(tree), expected);
}

#[test]
fn code_without_a_table_is_one_body() {
    let code = disassemble(tree(&[(WITHDRAW, &[])]));
    assert_eq!(code.methods, Methods::Absent);
    let [body] = code.bodies.as_slice() else {
        panic!("one body is expected");
    };
    assert_eq!(
        (&body.commands, body.end),
        (&withdraw_commands(), End::Finished)
    );
}

#[test]
fn unknown_bits_end_the_body_and_keep_what_is_before_them() {
    // The machine itself has no instruction that opens with F6.
    for (hex, known) in [
        ("bba1 f600", vec!["leq", "sub"]),
        ("f600", vec![]),
        ("bb f2", vec!["leq"]),
    ] {
        let code = disassemble(tree(&[(hex, &[])]));
        assert_eq!(
            (names(&code.bodies[0]), code.bodies[0].end),
            (known, End::Unknown),
            "{hex}"
        );
        assert_eq!(code.methods, Methods::Unknown);
    }
}

#[test]
fn a_command_without_its_operands_is_not_taken() {
    // SETCP takes all the bits here, and nothing is left for its number.
    // DICTPUSHCONST has its number, but the cell has no reference.
    for (hex, known) in [("a1 ff", vec!["sub"]), ("a1 f4a413", vec!["sub"])] {
        let code = disassemble(tree(&[(hex, &[])]));
        assert_eq!(
            (names(&code.bodies[0]), code.bodies[0].end),
            (known, End::Unknown),
            "{hex}"
        );
    }
}

#[test]
fn an_operand_is_what_the_bits_mean() {
    // 20 is DUP, so PUSH opens with 22 and its limits do not move the place.
    for (hex, op, places) in [
        ("22", stack::PUSH, vec![2]),
        ("2f", stack::PUSH, vec![15]),
        ("5202", stack::PUXC, vec![0, 1]),
        ("5230", stack::PUXC, vec![3, -1]),
    ] {
        let operands: Vec<Operand> = places.into_iter().map(Operand::Stack).collect();
        let code = disassemble(tree(&[(hex, &[])]));
        assert_eq!(code.bodies[0].commands, [command(op, &operands)], "{hex}");
    }
}

#[test]
fn a_number_is_read_with_its_sign() {
    // 8200 to 8207 open a number of 19 bits, 82F0 to 82F7 one of 259.
    let zeros = "0".repeat(64);
    let longest = format!("82f0{zeros}");
    let least = format!("82f7{zeros}");
    for (hex, op, text) in [
        ("7a", arithmetic::PUSHINT_4, "10"),
        ("7b", arithmetic::PUSHINT_4, "-5"),
        ("7f", arithmetic::PUSHINT_4, "-1"),
        ("a67f", arithmetic::ADDINT, "127"),
        ("a680", arithmetic::ADDINT, "-128"),
        ("82000005", arithmetic::PUSHINT_LONG, "5"),
        ("8207fffb", arithmetic::PUSHINT_LONG, "-5"),
        (&longest, arithmetic::PUSHINT_LONG, "0"),
        (
            &least,
            arithmetic::PUSHINT_LONG,
            "-115792089237316195423570985008687907853269984665640564039457584007913129639936",
        ),
    ] {
        let code = disassemble(tree(&[(hex, &[])]));
        let [
            Command {
                op: found,
                operands,
            },
        ] = code.bodies[0].commands.as_slice()
        else {
            panic!("{hex} is one command");
        };
        let [Operand::Number(number)] = operands.as_slice() else {
            panic!("{hex} has one number");
        };
        assert_eq!((*found, number.to_string().as_str()), (op, text), "{hex}");
        assert_eq!(code.bodies[0].end, End::Finished, "{hex}");
    }
}

#[test]
fn a_long_number_that_is_cut_or_too_long_is_not_taken() {
    // 82F8 would open one of 267 bits, and they are all here.
    let too_long = format!("82f8{}", "0".repeat(66));
    for hex in ["820000", "82f0", &too_long] {
        let code = disassemble(tree(&[(hex, &[])]));
        assert_eq!(
            (names(&code.bodies[0]), code.bodies[0].end),
            (vec![], End::Unknown),
            "{hex}"
        );
    }
}

#[test]
fn code_inside_a_command_is_a_body_with_its_own_end() {
    // The two bytes after 92 are the inner code: LEQ and SUB. Then goes SWAP.
    let tree = tree(&[("92bba101", &[])]);
    let code = disassemble(tree);
    let inner = Operand::Code(BodyId(1));
    let expected = [
        command(cell::PUSHCONT_SHORT, &[inner]),
        command(stack::SWAP, &[]),
    ];
    assert_eq!(code.bodies[0].commands, expected);
    assert_eq!(names(&code.bodies[1]), ["leq", "sub"]);
    assert_eq!(code.bodies[1].end, End::Finished);
}

#[test]
fn code_inside_a_command_takes_only_its_own_references() {
    // PUSHCONT of one byte and one reference: the inner code goes on in cell 1,
    // and the outer one in cell 2.
    let code = disassemble(tree(&[("8e81bb", &[1, 2]), ("a1", &[]), ("01", &[])]));
    let ends: Vec<End> = code.bodies.iter().map(|body| body.end).collect();
    let next = |body| End::Next(BodyId(body));
    assert_eq!(ends, [next(2), next(3), End::Finished, End::Finished]);
    assert_eq!(names(&code.bodies[2]), ["swap"]);
    assert_eq!(names(&code.bodies[3]), ["sub"]);
}

#[test]
fn code_and_data_behind_a_reference_are_told_apart() {
    // IFREF and PUSHREF of the same cell: only the first makes it a body.
    let tree = tree(&[("e30088", &[1, 1]), ("a1", &[])]);
    let (_, child) = root_and_child(&tree);
    let code = disassemble(tree);
    let expected = [
        command(control::IFREF, &[Operand::Code(BodyId(1))]),
        command(cell::PUSHREF, &[Operand::Cell(child)]),
    ];
    assert_eq!(code.bodies[0].commands, expected);
    assert_eq!(code.bodies.len(), 2);
}

#[test]
fn data_inside_a_command_ends_before_its_marker() {
    for (hex, op, bytes) in [
        ("8b1aa8", cell::PUSHSLICE, vec![0xAA]),
        ("8b08", cell::PUSHSLICE, vec![]),
        ("8b00", cell::PUSHSLICE, vec![]),
        ("fef14142", debug::DEBUGSTR, vec![0x41, 0x42]),
    ] {
        let tree = tree(&[(hex, &[])]);
        let count = bytes.len() * 8;
        let data = Data {
            bits: Bits::new(bytes, count).expect("the bytes are whole"),
            refs: vec![],
        };
        let expected = [command(op, &[Operand::Slice(data)])];
        assert_eq!(disassemble(tree).bodies[0].commands, expected, "{hex}");
    }
}

#[test]
fn there_is_no_register_6() {
    let code = disassemble(tree(&[("ed44ed47", &[])]));
    let expected =
        [4, 7].map(|number| command(control::PUSHCTR, &[Operand::Register(Register(number))]));
    assert_eq!(code.bodies[0].commands, expected);
    let code = disassemble(tree(&[("ed46", &[])]));
    assert_eq!(code.bodies[0].end, End::Unknown);
}

#[test]
fn a_command_cut_short_leaves_no_code_behind() {
    // The inner code must be three bytes long, and there are two.
    let code = disassemble(tree(&[("93bba1", &[])]));
    assert_eq!((code.bodies.len(), code.bodies[0].end), (1, End::Unknown));
}

#[test]
fn code_goes_on_in_the_next_cell() {
    let code = disassemble(tree(&[("bb", &[1]), ("a1", &[])]));
    assert_eq!(code.bodies[0].end, End::Next(BodyId(1)));
    assert_eq!(
        (names(&code.bodies[1]), code.bodies[1].end),
        (vec!["sub"], End::Finished)
    );
    assert_eq!(code.methods, Methods::Absent);
}

#[test]
fn a_table_is_found_deeper_than_the_entry() {
    let table = format!("d3{WITHDRAW}");
    let cells: [(&str, &[u8]); 3] = [("ff00", &[1]), ("f4a413f4bcf2c80b", &[2]), (&table, &[])];
    let (methods, unread) = found(disassemble(tree(&cells)).methods);
    let expected = Method {
        number: MethodId(0),
        body: BodyId(2),
    };
    assert_eq!((methods, unread), (vec![expected], vec![]));
}

#[test]
fn a_dictionary_that_is_not_jumped_by_is_not_a_method_table() {
    let table = format!("d3{WITHDRAW}");
    let code = disassemble(tree(&[("f4a413bb", &[1]), (&table, &[])]));
    assert_eq!((code.methods, code.bodies.len()), (Methods::Absent, 1));
}

#[test]
fn unknown_code_deeper_than_the_entry_may_hide_a_table() {
    let code = disassemble(tree(&[("bb", &[1]), ("f600", &[])]));
    assert_eq!(code.methods, Methods::Unknown);
}

#[test]
fn a_piece_met_twice_is_one_body() {
    // The key of 19 bits forks at its last bit, and both ways lead to one cell.
    let table = "d2";
    let code = disassemble(tree(&[(ENTRY, &[1]), (table, &[2, 2]), ("00a1", &[])]));
    let (methods, unread) = found(code.methods);
    assert_eq!((methods.len(), unread.len()), (2, 0));
    assert_eq!(methods[0].body, methods[1].body);
    assert_eq!(code.bodies.len(), 2);
}

#[test]
fn a_broken_table_is_named_and_the_entry_stays() {
    for table in ["", "ff", "d2"] {
        let tree = tree(&[(ENTRY, &[1]), (table, &[])]);
        let root = root_and_child(&tree).1;
        let code = disassemble(tree);
        let (methods, unread) = found(code.methods);
        assert_eq!((methods, unread), (vec![], vec![root]), "{table}");
        assert_eq!(code.bodies[0].commands.len(), 4);
    }
}

#[test]
fn a_number_of_32_bits_is_read_and_a_longer_one_is_not() {
    // F4A420 and F4A428 push a dictionary with keys of 32 and 40 bits. A0 and
    // A8 say that a whole key follows.
    for (push, table, number) in [
        ("f4a420", "a07fffffff", Some(i32::MAX)),
        ("f4a420", "a080000000", Some(i32::MIN)),
        ("f4a428", "a87fffffffff", None),
    ] {
        let tree = tree(&[(&format!("{push}f4bc"), &[1]), (table, &[])]);
        let root = root_and_child(&tree).1;
        let (methods, unread) = found(disassemble(tree).methods);
        let numbers: Vec<i32> = methods.iter().map(|method| method.number.0).collect();
        assert_eq!(numbers, Vec::from_iter(number), "{table}");
        let table_is_unread = unread == [root];
        assert_eq!(table_is_unread, number.is_none(), "{table}");
    }
}

#[test]
fn a_few_cells_that_stand_for_half_a_million_methods_are_read_up_to_a_limit() {
    let mut cells: Vec<(&str, Vec<u8>)> = vec![(ENTRY, vec![1])];
    cells.extend((2..=20).map(|next| ("00", vec![next, next])));
    cells.push(("00a1", vec![]));
    let cells: Vec<(&str, &[u8])> = cells
        .iter()
        .map(|(hex, refs)| (*hex, refs.as_slice()))
        .collect();
    let code = disassemble(tree(&cells));
    let (methods, unread) = found(code.methods);
    assert_eq!((methods.len(), code.bodies.len()), (65_536, 2));
    assert_ne!(unread, []);
}

#[test]
fn an_exotic_cell_is_not_read_as_code() {
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, 35, 0, 8, 66, 2];
    bag.extend([0xA1; 32]);
    let code = disassemble(read(&bag).unwrap());
    assert_eq!(
        (names(&code.bodies[0]), code.bodies[0].end),
        (vec![], End::Unknown)
    );
}

#[test]
fn an_exchange_of_places_in_the_wrong_order_is_no_instruction() {
    for (bits, commands, end) in [
        ("1035", 1, End::Finished),
        ("1053", 0, End::Unknown),
        ("1055", 0, End::Unknown),
        ("1005", 0, End::Unknown),
    ] {
        let code = disassemble(tree(&[(bits, &[])]));
        assert_eq!(code.bodies[0].commands.len(), commands, "{bits}");
        assert_eq!(code.bodies[0].end, end, "{bits}");
    }
}

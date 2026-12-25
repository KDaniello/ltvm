use ltvm::{
    Bits, Block, BlockId, Cell, CellId, Coverage, Data, ErrorCode, Exit, ExitCode, Function,
    FunctionId, Immediate, Inst, Kind, MethodId, Module, Reason, Register, Target, Value, print,
};
use ltvm_asm::{arithmetic, control};

fn withdraw() -> Block {
    let [balance, amount, enough, rest] = [0, 1, 2, 3].map(Value);
    Block {
        params: vec![balance, amount],
        body: vec![
            Inst {
                op: arithmetic::LEQ,
                args: vec![amount, balance],
                results: vec![enough],
                immediates: vec![],
            },
            Inst {
                op: control::THROWIFNOT,
                args: vec![enough],
                results: vec![],
                immediates: vec![Immediate::Number(100.into())],
            },
            Inst {
                op: arithmetic::SUB,
                args: vec![balance, amount],
                results: vec![rest],
                immediates: vec![],
            },
        ],
        exit: Exit::Return(vec![rest]),
        handler: None,
    }
}

fn ending(exit: Exit) -> Block {
    Block {
        params: vec![],
        body: vec![],
        exit,
        handler: None,
    }
}

fn unknown(reason: Reason, values: Vec<Value>) -> Block {
    ending(Exit::Unknown { reason, values })
}

fn module(method: Option<MethodId>, blocks: Vec<Block>) -> Module {
    Module {
        functions: vec![Function { method, blocks }],
        cells: vec![],
        coverage: Coverage::Full,
    }
}

#[test]
fn a_contract_prints_line_by_line() {
    let text = "\
fn f0 = method 0 {
b0(v0, v1):
    v2 = leq v1, v0
    throwifnot v2, 100
    v3 = sub v0, v1
    return v3
}
";
    assert_eq!(print(&module(Some(MethodId(0)), vec![withdraw()])), text);
}

#[test]
fn every_exit_has_its_own_line() {
    let blocks = vec![
        ending(Exit::Return(vec![])),
        ending(Exit::Return(vec![Value(4), Value(5)])),
        ending(Exit::ReturnOnly(vec![Value(4)])),
        ending(Exit::ReturnAlt(vec![])),
        ending(Exit::Throw {
            code: ErrorCode::Known(ExitCode(130)),
            arg: None,
        }),
        ending(Exit::Throw {
            code: ErrorCode::Value(Value(4)),
            arg: Some(Value(5)),
        }),
    ];
    let text = "\
fn f0 = method -1 {
b0():
    return
b1():
    return v4, v5
b2():
    return only v4
b3():
    return alt
b4():
    throw 130
b5():
    throw v4 with v5
}
";
    assert_eq!(print(&module(Some(MethodId(-1)), blocks)), text);
}

#[test]
fn a_function_without_a_number_shows_none() {
    let mut module = module(None, vec![ending(Exit::Return(vec![]))]);
    module.functions.push(Function {
        method: Some(MethodId(65543)),
        blocks: vec![],
    });
    let text = "\
fn f0 {
b0():
    return
}

fn f1 = method 65543 {
}
";
    assert_eq!(print(&module), text);
}

#[test]
fn an_empty_module_is_an_empty_text() {
    let mut module = Module {
        functions: vec![],
        cells: vec![],
        coverage: Coverage::Full,
    };
    assert_eq!(print(&module), "");
    module.coverage = Coverage::Partial;
    assert_eq!(print(&module), "unknown methods\n");
}

#[test]
fn a_module_tells_that_functions_may_be_missing() {
    let mut module = module(None, vec![ending(Exit::Return(vec![]))]);
    module.coverage = Coverage::Partial;
    let text = "\
fn f0 {
b0():
    return
}

unknown methods
";
    assert_eq!(print(&module), text);
}

#[test]
fn an_instruction_shows_all_it_gives_and_carries() {
    let mut block = ending(Exit::Return(vec![]));
    block.body = vec![
        Inst {
            op: arithmetic::SUB,
            args: vec![],
            results: vec![Value(1), Value(2)],
            immediates: vec![Immediate::Number((-5).into()), Immediate::Number(6.into())],
        },
        Inst {
            op: arithmetic::SUB,
            args: vec![],
            results: vec![],
            immediates: vec![],
        },
    ];
    let text = "\
fn f0 {
b0():
    v1, v2 = sub -5, 6
    sub
    return
}
";
    assert_eq!(print(&module(None, vec![block])), text);
}

fn data(byte: u8, refs: &[usize]) -> Data {
    Data {
        bits: Bits::new(vec![byte], 8).expect("a byte has 8 bits"),
        refs: refs.iter().copied().map(CellId).collect(),
    }
}

#[test]
fn data_and_cells_are_printed_whole() {
    let mut block = ending(Exit::Return(vec![]));
    block.body = vec![Inst {
        op: arithmetic::SUB,
        args: vec![Value(1)],
        results: vec![],
        immediates: vec![
            Immediate::Slice(data(0xAB, &[0, 1])),
            Immediate::Register(Register(4)),
            Immediate::Cell(CellId(1)),
        ],
    }];
    let mut module = module(None, vec![block]);
    let kinds = [
        Kind::Ordinary,
        Kind::Library,
        Kind::PrunedBranch,
        Kind::MerkleProof,
        Kind::MerkleUpdate,
    ];
    module.cells = kinds
        .map(|kind| Cell {
            kind,
            data: data(1, &[1]),
        })
        .to_vec();
    let text = "\
cell0 = x{01} cell1
cell1 = library x{01} cell1
cell2 = pruned branch x{01} cell1
cell3 = merkle proof x{01} cell1
cell4 = merkle update x{01} cell1

fn f0 {
b0():
    sub v1, x{AB} cell0 cell1, c4, cell1
    return
}
";
    assert_eq!(print(&module), text);
}

fn to(block: usize, args: &[u32]) -> Target {
    Target {
        block: BlockId(block),
        args: args.iter().copied().map(Value).collect(),
    }
}

fn ways() -> Vec<Block> {
    let call = Inst {
        op: control::CALLDICT,
        args: vec![Value(1)],
        results: vec![],
        immediates: vec![Immediate::Function(FunctionId(3))],
    };
    let mut caught = ending(Exit::Jump(to(1, &[4, 5])));
    caught.handler = Some(to(2, &[]));
    vec![
        caught,
        ending(Exit::Branch {
            condition: Value(1),
            yes: to(1, &[]),
            no: to(2, &[3]),
        }),
        ending(Exit::Repeat {
            count: Value(1),
            again: to(1, &[2]),
            after: to(2, &[]),
        }),
        ending(Exit::Either {
            inst: call,
            yes: to(1, &[]),
            no: to(2, &[]),
        }),
        ending(Exit::Method {
            number: Value(1),
            values: vec![Value(0)],
            missing: to(2, &[]),
        }),
    ]
}

#[test]
fn every_way_out_of_a_block_names_where_it_leads() {
    let blocks = ways();
    let text = "\
fn f0 {
b0() catch b2():
    jump b1(v4, v5)
b1():
    if v1 then b1() else b2(v3)
b2():
    repeat v1 in b1(v2) then b2()
b3():
    calldict v1, f3 then b1() else b2()
b4():
    method v1 with v0 else b2()
}
";
    assert_eq!(print(&module(None, blocks)), text);
}

#[test]
fn every_reason_to_stop_has_its_own_line() {
    let blocks = vec![
        unknown(Reason::UnknownInstruction, vec![]),
        unknown(Reason::UndescribedInstruction(control::IFELSE), vec![]),
        unknown(Reason::UnknownJump, vec![Value(4), Value(5)]),
        unknown(Reason::TooLarge, vec![]),
        unknown(Reason::EmptyStack, vec![]),
    ];
    let text = "\
fn f0 {
b0():
    unknown instruction
b1():
    undescribed ifelse
b2():
    unknown jump with v4, v5
b3():
    too large
b4():
    empty stack
}
";
    assert_eq!(print(&module(None, blocks)), text);
}

//! Code written by hand, seen as text.

use ltvm::{
    Bits, Block, Cell, CellId, Data, Draft, Editor, Exit, Function, FunctionId, Immediate, Inst,
    Kind, MethodId, Register, Value, parse, print,
};
use ltvm_asm::{arithmetic, cell, control};

fn method(number: i32) -> Function {
    Function {
        method: Some(MethodId(number)),
        blocks: vec![],
    }
}

/// The text of a function that was written so.
fn written(write: impl FnOnce(&mut Editor<'_>)) -> String {
    let mut function = method(0);
    write(&mut Editor::new(&mut function));
    let mut draft = Draft::with_dispatcher();
    draft.functions = vec![function];
    print(&draft)
}

fn data(count: usize, refs: Vec<CellId>) -> Data {
    let bits = Bits::new(vec![0; count.div_ceil(8)], count).expect("the bytes hold the bits");
    Data { bits, refs }
}

#[test]
fn an_empty_contract_looks_for_a_method_and_is_right() {
    let draft = Draft::with_dispatcher();
    let text = "\
fn f0 {
b0(v0):
    setcp 0
    method v0 else b1()
b1():
    throw 11 with v0
}
";
    assert_eq!(print(&draft), text);
    let module = draft.verify().expect("there is nothing wrong with it");
    assert!(module.draft().functions.iter().all(Function::is_dispatcher));
}

#[test]
fn every_value_and_every_block_has_a_number_of_its_own() {
    let text = written(|code| {
        let [left, right] = code.new_values();
        let start = code.add_block(&[left, right]);
        let result = code.new_value();
        let done = code.add_block(&[result]);
        let other = code.add_block(&[]);
        let [sum] = code.push(start, arithmetic::ADD, &[left, right], &[]);
        let exit = Exit::Branch {
            condition: sum,
            yes: done.with(&[sum]),
            no: other.with(&[]),
        };
        code.end(start, exit);
        let zero = code.number(other, 0.into());
        code.end(other, Exit::Jump(done.with(&[zero])));
        code.end(done, Exit::Return(vec![result]));
    });
    let expected = "\
fn f0 = method 0 {
b0(v0, v1):
    v3 = add v0, v1
    if v3 then b1(v3) else b2()
b1(v2):
    return v2
b2():
    v4 = pushint_4 0
    jump b1(v4)
}
";
    assert_eq!(text, expected);
}

#[test]
fn code_is_added_to_a_function_that_was_there() {
    let text = "\
fn f0 {
b0(v0):
    v9 = inc v0
    return v9
}
";
    let mut draft = parse(text).expect("the text is whole");
    let mut code = Editor::new(draft.functions.first_mut().expect("there is one"));
    let start = ltvm::BlockId(0);
    let caught = code.add_block(&[]);
    let [] = code.push(start, control::THROWIF, &[Value(9)], &[100.into()]);
    let [three] = code.push(caught, arithmetic::DEC, &[Value(0)], &[]);
    code.end(caught, Exit::Return(vec![three]));
    code.set_handler(start, caught.with(&[]));
    let text = "\
fn f0 {
b0(v0) catch b1():
    v9 = inc v0
    throwif v9, 100
    return v9
b1():
    v10 = dec v0
    return v10
}
";
    assert_eq!(print(&draft), text);
}

#[test]
fn an_instruction_can_come_whole_with_as_many_results_as_it_needs() {
    let text = written(|code| {
        let start = code.add_block(&[]);
        let results: Vec<Value> = (0..3).map(|_| code.new_value()).collect();
        let inst = Inst {
            op: control::CALLDICT,
            args: vec![],
            results: results.clone(),
            immediates: vec![FunctionId(1).into()],
        };
        code.push_inst(start, inst);
        code.end(start, Exit::Return(results));
    });
    assert!(
        text.contains("    v0, v1, v2 = calldict f1\n    return v0, v1, v2\n"),
        "{text}"
    );
}

#[test]
fn a_constant_is_pushed_by_what_can_hold_it() {
    let text = written(|code| {
        let start = code.add_block(&[]);
        for number in [10, 11, 300, 70000] {
            code.number(start, number.into());
        }
        for (count, refs) in [(123, vec![]), (124, vec![]), (0, vec![CellId(0)])] {
            code.slice(start, data(count, refs));
        }
    });
    let ops = text.lines().filter_map(|line| line.split_once(" = push"));
    let ops: Vec<&str> = ops.filter_map(|(_, op)| op.split(' ').next()).collect();
    let expected = [
        "int_4",
        "int_8",
        "int_16",
        "int_long",
        "slice",
        "slice_long",
        "slice_long",
    ];
    assert_eq!(ops, expected);
}

#[test]
fn everything_that_an_instruction_can_carry_becomes_a_constant_of_it() {
    let own = data(1, vec![]);
    let pairs: [(Immediate, Immediate); 6] = [
        (5.into(), Immediate::Number(5.into())),
        (ltvm::Int::from(5).into(), Immediate::Number(5.into())),
        (Register(4).into(), Immediate::Register(Register(4))),
        (own.clone().into(), Immediate::Slice(own)),
        (CellId(1).into(), Immediate::Cell(CellId(1))),
        (FunctionId(1).into(), Immediate::Function(FunctionId(1))),
    ];
    for (made, expected) in pairs {
        assert_eq!(made, expected);
    }
}

#[test]
fn what_is_added_to_a_contract_tells_its_place() {
    let mut draft = Draft::with_dispatcher();
    let cell = Cell {
        kind: Kind::Ordinary,
        data: data(0, vec![]),
    };
    assert_eq!(draft.add_cell(cell.clone()), CellId(0));
    assert_eq!(draft.add_cell(cell), CellId(1));
    assert_eq!(draft.free_method(), MethodId(1));
    assert_eq!(draft.add_function(method(1)), FunctionId(1));
    assert_eq!(draft.add_function(method(3)), FunctionId(2));
    assert_eq!(draft.add_function(method(-1)), FunctionId(3));
    assert_eq!(draft.free_method(), MethodId(2));
}

#[test]
fn a_block_that_was_not_ended_is_told_by_the_check() {
    for body in [false, true] {
        let mut function = method(0);
        let mut code = Editor::new(&mut function);
        let start = code.add_block(&[]);
        if body {
            code.number(start, 1.into());
        }
        let mut draft = Draft::with_dispatcher();
        draft.add_function(function);
        let rejected = draft.verify().expect_err("the block has no end");
        let faults = rejected.to_string();
        assert!(faults.starts_with("f1 b0, exit: "), "{faults}");
    }
}

#[test]
fn a_wrong_number_of_results_is_told_by_the_check() {
    let mut function = method(0);
    let mut code = Editor::new(&mut function);
    let start = code.add_block(&[]);
    let [_, _] = code.push(start, cell::NEWC, &[], &[]);
    code.end(start, Exit::Return(vec![]));
    let mut draft = Draft::with_dispatcher();
    draft.add_function(function);
    let rejected = draft.verify().expect_err("it gives one value");
    assert!(rejected.to_string().starts_with("f1 b0, instruction 0: "));
}

#[test]
fn a_new_end_takes_the_place_of_the_old_one() {
    let text = written(|code| {
        let start = code.add_block(&[]);
        code.end(start, Exit::Unreachable);
        code.end(start, Exit::Return(vec![]));
    });
    assert!(text.contains("    return\n"), "{text}");
    assert!(!text.contains("unreachable"), "{text}");
}

#[test]
#[should_panic(expected = "the block is one of this function")]
fn a_block_of_another_function_is_not_taken() {
    let mut other = method(1);
    let mut code = Editor::new(&mut other);
    let _: ltvm::BlockId = code.add_block(&[]);
    let foreign = code.add_block(&[]);
    let mut function = method(0);
    let mut code = Editor::new(&mut function);
    code.add_block(&[]);
    code.end(foreign, Exit::Return(vec![]));
}

#[test]
fn a_block_starts_empty_and_without_a_handler() {
    let mut function = method(0);
    Editor::new(&mut function).add_block(&[Value(3)]);
    let expected = Block {
        params: vec![Value(3)],
        body: vec![],
        exit: Exit::Unreachable,
        handler: None,
    };
    assert_eq!(function.blocks, [expected]);
}

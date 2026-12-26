//! Each rule by which a type is found, on the shortest module where it is seen.

use ltvm::{
    Block, BlockId, Clash, Coverage, Draft, ErrorCode, Exit, ExitCode, Function, FunctionId,
    Immediate, Inst, InstId, MethodId, Module, Op, Place, Reason, Register, Spot, Target, Type,
    Types, Value, print_typed,
};
use ltvm_asm::{Effect, all, arithmetic, cell, context, control, dictionary, tuple};

const C3: Register = Register(3);
const C4: Register = Register(4);
const C7: Register = Register(7);

fn values(numbers: &[u32]) -> Vec<Value> {
    numbers.iter().copied().map(Value).collect()
}

fn inst(op: Op, args: &[u32], results: &[u32], immediates: &[Immediate]) -> Inst {
    Inst {
        op,
        args: values(args),
        results: values(results),
        immediates: immediates.to_vec(),
    }
}

fn block(params: &[u32], body: Vec<Inst>, exit: Exit) -> Block {
    Block {
        params: values(params),
        body,
        exit,
        handler: None,
    }
}

fn guarded(block: Block, handler: Target) -> Block {
    Block {
        handler: Some(handler),
        ..block
    }
}

fn to(block: usize, args: &[u32]) -> Target {
    Target {
        block: BlockId(block),
        args: values(args),
    }
}

fn returns(numbers: &[u32]) -> Exit {
    Exit::Return(values(numbers))
}

fn branch(condition: u32, yes: Target, no: Target) -> Exit {
    let condition = Value(condition);
    Exit::Branch { condition, yes, no }
}

fn number(number: i64) -> Immediate {
    Immediate::Number(number.into())
}

fn push(result: u32, value: i64) -> Inst {
    inst(arithmetic::PUSHINT_4, &[], &[result], &[number(value)])
}

fn null(result: u32) -> Inst {
    inst(tuple::PUSHNULL, &[], &[result], &[])
}

fn read(result: u32, index: i64) -> Inst {
    inst(context::GETGLOB, &[], &[result], &[number(index)])
}

fn write(value: u32, index: i64) -> Inst {
    inst(context::SETGLOB, &[value], &[], &[number(index)])
}

fn save(result: u32, register: Register) -> Inst {
    let register = Immediate::Register(register);
    inst(control::PUSHCTR, &[], &[result], &[register])
}

fn restore(value: u32, register: Register) -> Inst {
    let register = Immediate::Register(register);
    inst(control::POPCTR, &[value], &[], &[register])
}

fn call(function: usize, args: &[u32], results: &[u32]) -> Inst {
    let function = Immediate::Function(FunctionId(function));
    inst(control::CALLDICT, args, results, &[function])
}

fn method(number: i32, blocks: Vec<Block>) -> Function {
    let method = Some(MethodId(number));
    Function { method, blocks }
}

fn plain(blocks: Vec<Block>) -> Function {
    let method = None;
    Function { method, blocks }
}

/// An entry that only looks for a method.
fn dispatcher() -> Function {
    let exit = Exit::Method {
        number: Value(4),
        values: values(&[0, 1, 2, 3]),
        missing: to(1, &[]),
    };
    let code = ErrorCode::Known(ExitCode(11));
    let missing = Exit::Throw { code, arg: None };
    plain(vec![
        block(&[0, 1, 2, 3, 4], vec![], exit),
        block(&[], vec![], missing),
    ])
}

fn module(functions: Vec<Function>) -> Module {
    let draft = Draft {
        functions,
        cells: vec![],
        coverage: Coverage::Full,
    };
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// The types of some values of a contract with this one method, which gets
/// whatever a message brings.
fn on_message(blocks: Vec<Block>, numbers: &[u32]) -> Vec<Type> {
    of(&module(vec![dispatcher(), method(0, blocks)]), 1, numbers)
}

fn of(module: &Module, function: usize, numbers: &[u32]) -> Vec<Type> {
    let types = Types::find(module);
    let numbers = numbers.iter().copied().map(Value);
    let kinds = numbers.map(|value| types.of(FunctionId(function), value));
    kinds.collect()
}

#[test]
fn a_type_stands_where_the_value_is_made() {
    let body = vec![
        inst(cell::CTOS, &[2], &[4], &[]),
        inst(cell::LDU, &[4], &[5, 6], &[number(32)]),
    ];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], body, returns(&[5]))]),
    ]);
    let text = "\
fn f0 {
b0(v0: int, v1: int, v2: cell, v3: slice, v4: int):
    method v4 with v0, v1, v2, v3 else b1()
b1():
    throw 11
}

fn f1 = method 0 {
b0(v0: int, v1: int, v2: cell, v3: slice):
    v4: slice = ctos v2
    v5: int, v6: slice = ldu v4, 32
    return v5
}
";
    assert_eq!(print_typed(&module, &Types::find(&module)), text);
}

#[test]
fn a_parameter_is_of_every_kind_that_comes() {
    let blocks = vec![
        block(&[0], vec![null(1)], branch(0, to(1, &[0]), to(1, &[1]))),
        block(&[2], vec![], returns(&[2])),
    ];
    let module = module(vec![plain(blocks)]);
    assert_eq!(
        of(&module, 0, &[0, 1, 2]),
        [Type::INT, Type::NULL, Type::INT.or(Type::NULL)]
    );
}

#[test]
fn a_loop_gives_its_parameters_what_comes_around() {
    // Null comes to b1 only from b2, and so to b2 only on the second turn.
    let blocks = vec![
        block(&[0], vec![], Exit::Jump(to(1, &[0]))),
        block(&[1], vec![push(2, 1)], branch(2, to(2, &[1]), to(3, &[]))),
        block(&[3], vec![null(4)], Exit::Jump(to(1, &[4]))),
        block(&[], vec![], returns(&[])),
    ];
    let module = module(vec![plain(blocks)]);
    let either = Type::INT.or(Type::NULL);
    assert_eq!(of(&module, 0, &[1, 3]), [either, either]);
}

#[test]
fn a_count_comes_first_to_every_turn() {
    let exit = Exit::Repeat {
        count: Value(0),
        again: to(1, &[2]),
        after: to(2, &[]),
    };
    let blocks = vec![
        block(&[0, 1, 2, 3], vec![], exit),
        block(&[4, 5], vec![], returns(&[])),
        block(&[], vec![], returns(&[])),
    ];
    assert_eq!(on_message(blocks, &[4, 5]), [Type::INT, Type::CELL]);
}

#[test]
fn each_outcome_gives_its_own_values() {
    let inst = inst(dictionary::DICTUGET, &[0, 4, 1], &[], &[]);
    let (yes, no) = (to(1, &[2]), to(2, &[2]));
    let blocks = vec![
        block(&[0, 1, 2, 3], vec![null(4)], Exit::Either { inst, yes, no }),
        block(&[5, 6], vec![], returns(&[])),
        block(&[7], vec![], returns(&[])),
    ];
    let types = on_message(blocks, &[5, 6, 7]);
    assert_eq!(types, [Type::CELL, Type::SLICE, Type::CELL]);
}

#[test]
fn an_error_brings_anything_and_a_number() {
    let first = block(&[0, 1, 2, 3], vec![], returns(&[]));
    let blocks = vec![
        guarded(first, to(1, &[2])),
        block(&[4, 5, 6], vec![], returns(&[])),
    ];
    let types = on_message(blocks, &[4, 5, 6]);
    assert_eq!(types, [Type::CELL, Type::ANY, Type::INT]);
}

#[test]
fn a_choice_is_of_the_kinds_it_is_made_from() {
    let body = vec![inst(control::CONDSEL, &[0, 2, 3], &[4], &[])];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[4]);
    assert_eq!(types, [Type::CELL.or(Type::SLICE)]);
}

#[test]
fn a_register_holds_one_kind() {
    let body = vec![save(4, C3), save(5, C4), save(6, C7)];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[4, 5, 6]);
    assert_eq!(types, [Type::CONT, Type::CELL, Type::TUPLE]);
}

#[test]
fn a_method_gets_what_those_who_run_it_bring() {
    let takes = |number| method(number, vec![block(&[0, 1, 2], vec![], returns(&[]))]);
    let module = module(vec![
        dispatcher(),
        takes(0),
        takes(-1),
        takes(-2),
        takes(85143),
    ]);
    let by_message = [Type::INT, Type::CELL, Type::SLICE];
    assert_eq!(of(&module, 1, &[0, 1, 2]), by_message);
    assert_eq!(of(&module, 2, &[0, 1, 2]), by_message);
    assert_eq!(of(&module, 3, &[0, 1, 2]), [Type::INT; 3]);
    assert_eq!(of(&module, 4, &[0, 1, 2]), [Type::ANY; 3]);
    // The clock goes through the entry too.
    let entry = [
        Type::ANY,
        Type::INT,
        Type::INT.or(Type::CELL),
        Type::INT.or(Type::SLICE),
    ];
    assert_eq!(of(&module, 0, &[0, 1, 2, 3]), entry);
}

#[test]
fn an_entry_that_does_more_can_be_asked_too() {
    let module = module(vec![plain(vec![block(&[0, 1], vec![], returns(&[]))])]);
    assert_eq!(of(&module, 0, &[0, 1]), [Type::ANY, Type::INT]);
}

#[test]
fn a_method_gets_what_an_entry_that_does_more_hands_on() {
    let exit = Exit::Method {
        number: Value(0),
        values: values(&[1]),
        missing: to(1, &[]),
    };
    let entry = plain(vec![
        block(&[0], vec![null(1)], exit),
        block(&[], vec![], returns(&[])),
    ]);
    let main = method(0, vec![block(&[0, 1], vec![], returns(&[]))]);
    // What lies under the null is what the caller of the entry left there.
    assert_eq!(
        of(&module(vec![entry, main]), 1, &[0, 1]),
        [Type::ANY, Type::NULL]
    );
}

#[test]
fn a_function_gets_and_gives_what_goes_through_the_calls() {
    let main = vec![call(2, &[2], &[4]), call(2, &[3], &[5])];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], main, returns(&[]))]),
        method(7, vec![block(&[0], vec![], returns(&[0]))]),
    ]);
    let either = Type::CELL.or(Type::SLICE);
    assert_eq!(of(&module, 2, &[0]), [either]);
    assert_eq!(of(&module, 1, &[4, 5]), [either, either]);
}

#[test]
fn a_function_gives_what_any_of_its_ways_gives() {
    let either = vec![
        block(&[0, 1, 2], vec![], branch(0, to(1, &[]), to(2, &[]))),
        block(&[], vec![], returns(&[1])),
        block(&[], vec![], returns(&[2])),
    ];
    let main = vec![call(2, &[0, 2, 3], &[4])];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], main, returns(&[]))]),
        plain(either),
    ]);
    assert_eq!(of(&module, 1, &[4]), [Type::CELL.or(Type::SLICE)]);
}

#[test]
fn nothing_comes_after_a_call_that_never_comes_back() {
    let code = ErrorCode::Known(ExitCode(100));
    let fail = Exit::Throw { code, arg: None };
    let main = vec![block(&[], vec![call(2, &[], &[])], Exit::Unreachable)];
    let caller = vec![block(&[], vec![call(1, &[], &[]), null(0)], returns(&[]))];
    let functions = vec![
        plain(caller),
        plain(main),
        plain(vec![block(&[], vec![], fail)]),
    ];
    let draft = Draft {
        functions,
        cells: vec![],
        coverage: Coverage::Full,
    };
    let module = draft.verify().expect("a call may come back to nobody");
    assert_eq!(of(&module, 0, &[0]), [Type::NEVER]);
}

#[test]
fn a_method_that_is_called_only_where_nothing_comes_is_still_asked() {
    let main = vec![
        push(4, 0),
        inst(control::THROWIFNOT, &[4], &[], &[number(100)]),
        call(2, &[2], &[]),
    ];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], main, returns(&[]))]),
        method(7, vec![block(&[0], vec![], returns(&[]))]),
    ]);
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn code_that_is_a_value_can_get_anything() {
    let function = Immediate::Function(FunctionId(2));
    let main = vec![
        inst(cell::PUSHCONT, &[], &[4], std::slice::from_ref(&function)),
        call(2, &[2], &[]),
    ];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], main, returns(&[]))]),
        plain(vec![block(&[0], vec![], returns(&[]))]),
    ]);
    assert_eq!(of(&module, 1, &[4]), [Type::CONT]);
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn a_global_is_null_until_it_is_written() {
    let body = vec![read(4, 1), write(2, 1), read(5, 1), read(6, 2)];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[4, 5, 6]);
    assert_eq!(types, [Type::DICT, Type::CELL, Type::NULL]);
}

#[test]
fn a_global_written_on_one_way_can_still_be_null() {
    let blocks = vec![
        block(&[0, 1, 2, 3], vec![], branch(0, to(1, &[]), to(2, &[]))),
        block(&[], vec![write(2, 1), write(3, 2)], Exit::Jump(to(3, &[]))),
        block(&[], vec![write(2, 1)], Exit::Jump(to(3, &[]))),
        block(&[], vec![read(4, 1), read(5, 2)], returns(&[])),
    ];
    let types = on_message(blocks, &[4, 5]);
    assert_eq!(types, [Type::CELL, Type::SLICE.or(Type::NULL)]);
}

#[test]
fn a_call_can_write_a_global_for_its_caller() {
    let main = vec![call(2, &[2], &[]), read(4, 1), read(5, 2)];
    let load = vec![
        block(
            &[0],
            vec![write(0, 1), push(1, 1)],
            branch(1, to(1, &[]), to(2, &[])),
        ),
        block(&[], vec![write(0, 2)], returns(&[])),
        block(&[], vec![], returns(&[])),
    ];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], main, returns(&[]))]),
        plain(load),
    ]);
    assert_eq!(of(&module, 1, &[4, 5]), [Type::CELL, Type::DICT]);
}

#[test]
fn a_function_can_rely_only_on_what_all_its_callers_wrote() {
    let main = |body: Vec<Inst>| vec![block(&[0, 1, 2, 3], body, returns(&[]))];
    let module = module(vec![
        dispatcher(),
        method(0, main(vec![write(2, 1), write(2, 2), call(3, &[], &[])])),
        method(-1, main(vec![write(2, 1), call(3, &[], &[])])),
        plain(vec![block(&[], vec![read(0, 1), read(1, 2)], returns(&[]))]),
    ]);
    assert_eq!(of(&module, 3, &[0, 1]), [Type::CELL, Type::DICT]);
}

#[test]
fn an_error_comes_before_what_its_block_writes() {
    let first = block(&[0, 1, 2, 3], vec![write(2, 1)], Exit::Jump(to(1, &[])));
    let second = block(&[], vec![write(2, 2)], returns(&[]));
    let blocks = vec![
        first,
        guarded(second, to(2, &[])),
        block(&[4, 5], vec![read(6, 1), read(7, 2)], returns(&[])),
    ];
    assert_eq!(on_message(blocks, &[6, 7]), [Type::CELL, Type::DICT]);
}

#[test]
fn a_tuple_put_back_undoes_what_was_written_since() {
    // It also goes through a parameter, as in a handler.
    let body = vec![write(2, 1), save(4, C7), write(2, 2), restore(4, C7)];
    let blocks = vec![
        block(&[0, 1, 2, 3], body, Exit::Jump(to(1, &[4]))),
        block(
            &[5],
            vec![read(6, 1), read(7, 2), restore(5, C7), read(8, 1)],
            returns(&[]),
        ),
    ];
    let types = on_message(blocks, &[6, 7, 8]);
    // Of the parameter it is known only that it was saved in this function.
    assert_eq!(types, [Type::CELL, Type::DICT, Type::DICT]);
}

#[test]
fn a_tuple_from_elsewhere_can_hold_anything() {
    let body = vec![
        write(2, 1),
        inst(tuple::TUPLE, &[0, 1], &[4], &[number(2)]),
        restore(4, C7),
        read(5, 1),
        inst(context::NOW, &[], &[6], &[]),
    ];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[5, 6]);
    assert_eq!(types, [Type::ANY, Type::ANY]);
}

#[test]
fn a_global_whose_number_is_not_known_can_be_any() {
    let body = vec![
        write(2, 1),
        inst(context::SETGLOBVAR, &[3, 0], &[], &[]),
        read(4, 1),
    ];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[4]);
    assert_eq!(types, [Type::ANY]);
}

#[test]
fn every_field_of_the_context_is_lost_with_it() {
    // These do not read a field, or look at what they read.
    let count_themselves = [context::RANDU256, context::GASCONSUMED, context::GLOBALID];
    let mut count = 0;
    for op in all() {
        let is_context = op.codes().start() >> 16 == 0xF8;
        let Effect::Fixed { takes: [], gives } = op.effect() else {
            continue;
        };
        if !is_context || gives.is_empty() || !op.layout().is_empty() {
            continue;
        }
        let results: Vec<u32> = (5..).take(gives.len()).collect();
        let body = vec![
            inst(tuple::TUPLE, &[], &[4], &[number(0)]),
            restore(4, C7),
            inst(op, &[], &results, &[]),
        ];
        let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &results);
        if count_themselves.contains(&op) {
            assert_eq!(types, gives, "{}", op.name());
        } else {
            assert_eq!(types, vec![Type::ANY; gives.len()], "{}", op.name());
            count += 1;
        }
    }
    assert_eq!(count, 29);
}

#[test]
fn a_tuple_gives_back_what_was_put_in() {
    let body = vec![
        inst(tuple::TUPLE, &[0, 2], &[4], &[number(2)]),
        inst(tuple::SETINDEX, &[4, 3], &[5], &[number(0)]),
        inst(tuple::TPUSH, &[5, 0], &[6], &[]),
        inst(tuple::UNTUPLE, &[6], &[7, 8, 9], &[number(3)]),
        inst(tuple::INDEX, &[4], &[10], &[number(1)]),
        inst(tuple::LAST, &[6], &[11], &[]),
        push(12, 1),
        inst(tuple::INDEXVAR, &[4, 12], &[13], &[]),
        inst(tuple::INDEXVAR, &[4, 0], &[14], &[]),
        inst(context::BALANCE, &[], &[15], &[]),
        inst(tuple::INDEX, &[15], &[16], &[number(1)]),
    ];
    let types = on_message(
        vec![block(&[0, 1, 2, 3], body, returns(&[]))],
        &[7, 8, 9, 10, 11, 13, 14, 16],
    );
    let expected = [
        Type::SLICE,
        Type::CELL,
        Type::INT,
        Type::CELL,
        Type::INT,
        Type::CELL,
        // Its number is not known.
        Type::ANY,
        Type::DICT,
    ];
    assert_eq!(types, expected);
}

#[test]
fn a_field_is_unknown_if_tuples_of_two_lengths_come() {
    let pair = |args: &[u32], result, count| inst(tuple::TUPLE, args, &[result], &[number(count)]);
    let blocks = vec![
        block(&[0, 1, 2, 3], vec![], branch(0, to(1, &[]), to(2, &[]))),
        block(&[], vec![pair(&[2, 3], 4, 2)], Exit::Jump(to(3, &[4, 4]))),
        block(
            &[],
            vec![pair(&[2, 0], 5, 2), pair(&[2], 6, 1)],
            Exit::Jump(to(3, &[5, 6])),
        ),
        block(
            &[7, 8],
            vec![
                inst(tuple::UNTUPLE, &[7], &[9, 10], &[number(2)]),
                inst(tuple::INDEX, &[8], &[11], &[number(0)]),
            ],
            returns(&[]),
        ),
    ];
    let types = on_message(blocks, &[9, 10, 11]);
    assert_eq!(types, [Type::CELL, Type::SLICE.or(Type::INT), Type::ANY]);
}

#[test]
fn a_tuple_in_a_tuple_is_not_looked_into() {
    let body = vec![
        inst(tuple::TUPLE, &[0], &[4], &[number(1)]),
        inst(tuple::TUPLE, &[4], &[5], &[number(1)]),
        inst(tuple::UNTUPLE, &[5], &[6], &[number(1)]),
        inst(tuple::UNTUPLE, &[6], &[7], &[number(1)]),
    ];
    let types = on_message(vec![block(&[0, 1, 2, 3], body, returns(&[]))], &[6, 7]);
    assert_eq!(types, [Type::TUPLE, Type::ANY]);
}

/// What method 0 and global variable 1 of a contract come to be, if it can also
/// go to a block with this exit.
fn beside(exit: Exit, coverage: Coverage) -> Vec<Type> {
    let blocks = vec![
        block(
            &[0, 1, 2, 3],
            vec![push(6, 1), write(6, 1), read(4, 1)],
            branch(0, to(1, &[]), to(2, &[])),
        ),
        block(&[], vec![save(5, C3)], exit),
        block(&[], vec![], returns(&[])),
    ];
    let draft = Draft {
        functions: vec![dispatcher(), method(0, blocks)],
        cells: vec![],
        coverage,
    };
    let module = draft.verify().unwrap_or_else(|faults| panic!("{faults}"));
    of(&module, 1, &[3, 4])
}

#[test]
fn code_that_is_not_known_can_do_anything() {
    let unknown = |reason| Exit::Unknown {
        reason,
        values: vec![],
    };
    let run = Exit::Run {
        code: Value(5),
        values: vec![],
        then: None,
    };
    let anything = [Type::ANY, Type::ANY];
    for exit in [
        run,
        unknown(Reason::UnknownJump),
        unknown(Reason::UnknownInstruction),
        unknown(Reason::UndescribedInstruction(tuple::EXPLODE)),
        unknown(Reason::TooLarge),
    ] {
        assert_eq!(beside(exit, Coverage::Full), anything);
    }
    assert_eq!(beside(returns(&[]), Coverage::Partial), anything);

    let known = [Type::SLICE, Type::INT];
    assert_eq!(beside(returns(&[]), Coverage::Full), known);
    // An empty stack is a sure failure: no code runs after it.
    assert_eq!(beside(unknown(Reason::EmptyStack), Coverage::Full), known);
}

#[test]
fn what_goes_on_after_code_that_is_not_known_can_get_anything() {
    let run = Exit::Run {
        code: Value(4),
        values: vec![],
        then: Some(FunctionId(2)),
    };
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], vec![save(4, C3)], run)]),
        plain(vec![block(&[0], vec![], returns(&[]))]),
    ]);
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn nothing_comes_after_a_sure_failure() {
    let fails = |op, value| {
        let body = vec![push(4, value), inst(op, &[4], &[], &[number(100)]), null(5)];
        let blocks = vec![
            block(&[0, 1, 2, 3], body, Exit::Jump(to(1, &[2]))),
            block(&[6], vec![], returns(&[])),
        ];
        on_message(blocks, &[5, 6]) == [Type::NEVER, Type::NEVER]
    };
    assert!(fails(control::THROWIFNOT, 0));
    assert!(!fails(control::THROWIFNOT, 1));
    assert!(fails(control::THROWIF, 1));
    assert!(!fails(control::THROWIF, 0));
}

#[test]
fn a_clash_tells_the_place_and_the_kinds() {
    let body = vec![
        inst(cell::CTOS, &[2], &[4], &[]),
        inst(arithmetic::ADD, &[0, 4], &[5], &[]),
        // Nothing comes here, so it is no clash.
        inst(cell::CTOS, &[0], &[6], &[]),
    ];
    let module = module(vec![
        dispatcher(),
        method(0, vec![block(&[0, 1, 2, 3], body, returns(&[]))]),
        method(
            -1,
            vec![
                block(&[0, 1, 2, 3], vec![], branch(2, to(1, &[0]), to(1, &[0]))),
                block(&[4], vec![], returns(&[])),
            ],
        ),
    ]);
    let types = Types::find(&module);
    let clash = |function, spot, index, gets| Clash {
        place: Place::Block(FunctionId(function), BlockId(0), spot),
        index,
        wants: Type::INT,
        gets,
    };
    let expected = [
        clash(1, Spot::Inst(InstId(1)), 1, Type::SLICE),
        clash(2, Spot::Exit, 0, Type::CELL),
    ];
    assert_eq!(types.clashes(&module), expected);
    assert_eq!(types.of(FunctionId(1), Value(5)), Type::NEVER);
    assert_eq!(types.of(FunctionId(2), Value(4)), Type::NEVER);
}

#[test]
fn a_kind_that_can_be_right_is_no_clash() {
    let blocks = vec![
        block(
            &[0, 1, 2, 3],
            vec![null(4)],
            branch(0, to(1, &[2]), to(1, &[4])),
        ),
        block(&[5], vec![inst(cell::CTOS, &[5], &[6], &[])], returns(&[])),
    ];
    let module = module(vec![dispatcher(), method(0, blocks)]);
    let types = Types::find(&module);
    assert_eq!(types.clashes(&module), []);
    assert_eq!(types.of(FunctionId(1), Value(6)), Type::SLICE);
}

#[test]
fn a_value_that_is_not_there_has_no_type() {
    let module = module(vec![plain(vec![block(&[0], vec![], returns(&[]))])]);
    assert_eq!(of(&module, 0, &[1]), [Type::NEVER]);
    assert_eq!(of(&module, 1, &[0]), [Type::NEVER]);
}

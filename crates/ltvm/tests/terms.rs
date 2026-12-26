//! Each rule by which a formula or a condition is found, on the shortest module where it is seen.

use ltvm::{
    Block, BlockId, CallId, Caller, Condition, Coverage, Data, Draft, ErrorCode, Exit, ExitCode,
    Function, FunctionId, Immediate, Input, Inputs, Inst, InstId, MethodId, Module, Op, Place,
    Reason, Register, Spot, Target, Term, Terms, Value,
};
use ltvm_asm::{arithmetic, cell, context, control, dictionary, tuple};
use ltvm_cell::Bits;

const C3: Register = Register(3);
const C4: Register = Register(4);
const C7: Register = Register(7);
/// What a message brings: the balance, the coins, the message and its body.
const START: [u32; 4] = [0, 1, 2, 3];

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

/// One contract with this method for messages, and the functions after it.
fn on_message(blocks: Vec<Block>, others: Vec<Function>) -> Module {
    let own = [dispatcher(), method(0, blocks)];
    module(own.into_iter().chain(others).collect())
}

/// The only call of a function.
fn call_of(terms: &Terms, function: usize) -> CallId {
    let calls = terms.calls().iter().enumerate();
    let mut own = calls.filter(|(_, call)| call.function == FunctionId(function));
    let (Some((place, _)), None) = (own.next(), own.next()) else {
        panic!("f{function} is not called once");
    };
    CallId(place)
}

fn texts_in(terms: &Terms, call: CallId, numbers: &[u32]) -> Vec<String> {
    let texts = numbers
        .iter()
        .map(|number| terms.text(terms.of(call, Value(*number))));
    texts.collect()
}

/// The formulas of some values of a method that a message runs.
fn texts(blocks: Vec<Block>, numbers: &[u32]) -> Vec<String> {
    let terms = Terms::find(&on_message(blocks, vec![]));
    texts_in(&terms, call_of(&terms, 1), numbers)
}

fn one(body: Vec<Inst>, numbers: &[u32]) -> Vec<String> {
    texts(vec![block(&[0, 1, 2, 3], body, returns(&[]))], numbers)
}

/// What holds at the start of a block, or before one of its instructions.
fn known_in(terms: &Terms, function: usize, block: usize, step: usize) -> Vec<String> {
    let place = Place::Block(
        FunctionId(function),
        BlockId(block),
        Spot::Inst(InstId(step)),
    );
    let known = terms.known(call_of(terms, function), place);
    let text = |condition: &Condition| {
        let is = if condition.is_zero { "is" } else { "is not" };
        format!("{} {is} 0", terms.text(condition.term))
    };
    known.iter().map(text).collect()
}

fn known(blocks: Vec<Block>, block: usize, step: usize) -> Vec<String> {
    known_in(&Terms::find(&on_message(blocks, vec![])), 1, block, step)
}

fn throw(op: Op, flag: u32) -> Inst {
    inst(op, &[flag], &[], &[number(100)])
}

fn less(args: [u32; 2], result: u32) -> Inst {
    inst(arithmetic::LESS, &args, &[result], &[])
}

#[test]
fn a_formula_tells_how_the_value_is_made() {
    let body = vec![
        inst(cell::CTOS, &[2], &[4], &[]),
        inst(cell::LDU, &[4], &[5, 6], &[number(4)]),
        inst(cell::LDU, &[3], &[7, 8], &[number(32)]),
        less([5, 7], 9),
    ];
    let expected = [
        "ldu(ctos(message), 4).1",
        "less(ldu(ctos(message), 4).0, ldu(body, 32).0)",
    ];
    assert_eq!(one(body, &[6, 9]), expected);
}

#[test]
fn what_is_written_in_the_code_is_told_as_it_is() {
    let empty = || Data {
        bits: Bits::default(),
        refs: vec![],
    };
    let power = |op, result, value| inst(op, &[], &[result], &[number(value)]);
    let body = vec![
        push(4, 7),
        power(arithmetic::PUSHPOW2, 5, 8),
        power(arithmetic::PUSHPOW2DEC, 6, 8),
        power(arithmetic::PUSHNEGPOW2, 7, 8),
        null(8),
        inst(cell::PUSHSLICE, &[], &[9], &[Immediate::Slice(empty())]),
        inst(context::NOW, &[], &[10], &[]),
    ];
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![]);
    let terms = Terms::find(&module);
    let call = call_of(&terms, 1);
    let expected = ["7", "256", "255", "-256", "null"];
    assert_eq!(texts_in(&terms, call, &[4, 5, 6, 7, 8]), expected);
    let term = |number| terms.term(terms.of(call, Value(number)));
    assert_eq!(*term(9), Term::Slice(empty()));
    assert_eq!(*term(10), Term::Input(Input::Context(context::NOW)));
}

#[test]
fn the_same_work_has_the_same_term_in_every_function() {
    let read = |from: u32, first: u32| {
        vec![
            inst(cell::CTOS, &[from], &[first], &[]),
            inst(cell::LDU, &[first], &[first + 1, first + 2], &[number(4)]),
        ]
    };
    let mut body = read(2, 4);
    body.push(call(2, &[2], &[]));
    let other = plain(vec![block(&[0], read(0, 1), returns(&[]))]);
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![other]);
    let terms = Terms::find(&module);
    let own = terms.of(call_of(&terms, 1), Value(5));
    assert_eq!(terms.of(call_of(&terms, 2), Value(2)), own);
}

#[test]
fn a_run_starts_with_what_the_one_who_makes_it_brings() {
    let nothing = |params: &[u32]| vec![block(params, vec![], returns(&[]))];
    let functions = vec![
        dispatcher(),
        method(0, nothing(&[0, 1, 2, 3, 4])),
        method(-1, nothing(&[0])),
        method(-2, nothing(&[0])),
        method(70000, nothing(&[0, 1])),
    ];
    let terms = Terms::find(&module(functions));
    let of = |function, numbers: &[u32]| {
        let call = call_of(&terms, function);
        let caller = terms.calls()[call.0].caller;
        (caller, texts_in(&terms, call, numbers).join(" "))
    };
    let expected = "balance coins message body selector";
    assert_eq!(of(0, &[0, 1, 2, 3, 4]), (Caller::Message, expected.into()));
    // What lies under the four that a message brings is not known.
    let expected = "made of unknown balance coins message body";
    assert_eq!(of(1, &[0, 1, 2, 3, 4]), (Caller::Message, expected.into()));
    assert_eq!(of(2, &[0]), (Caller::Message, "body".into()));
    assert_eq!(of(3, &[0]), (Caller::Clock, "asked0".into()));
    assert_eq!(of(4, &[0, 1]), (Caller::Asked, "asked0 asked1".into()));
}

#[test]
fn each_chain_of_calls_has_its_own_answer() {
    let body = vec![call(2, &[0], &[4]), call(2, &[1], &[5])];
    let next = plain(vec![block(
        &[0],
        vec![inst(arithmetic::INC, &[0], &[1], &[])],
        returns(&[1]),
    )]);
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![next]);
    let terms = Terms::find(&module);
    let calls = terms.calls().iter().enumerate();
    let inner = calls.filter(|(_, call)| call.function == FunctionId(2));
    let inner: Vec<(CallId, Caller)> = inner
        .map(|(place, call)| (CallId(place), call.caller))
        .collect();
    let from = |step| {
        let place = Place::Block(FunctionId(1), BlockId(0), Spot::Inst(InstId(step)));
        Caller::Call(call_of(&terms, 1), place)
    };
    let [(first, one), (second, other)] = inner.as_slice() else {
        panic!("{inner:?}");
    };
    assert_eq!([*one, *other], [from(0), from(1)]);
    assert_eq!(
        texts_in(&terms, *first, &[0, 1]),
        ["balance", "inc(balance)"]
    );
    assert_eq!(texts_in(&terms, *second, &[0, 1]), ["coins", "inc(coins)"]);
    let given = texts_in(&terms, call_of(&terms, 1), &[4, 5]);
    assert_eq!(given, ["inc(balance)", "inc(coins)"]);
}

#[test]
fn a_chain_that_comes_back_to_itself_is_cut() {
    let again = plain(vec![block(&[0], vec![call(2, &[0], &[1])], returns(&[1]))]);
    let body = vec![write(1, 1), call(2, &[0], &[4]), read(5, 1)];
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![again]);
    let terms = Terms::find(&module);
    let unknown = "made of unknown";
    let given = texts_in(&terms, call_of(&terms, 1), &[4, 5]);
    assert_eq!(given, [unknown, unknown]);
    // Once from the method, and once by code that is not known: what was cut off
    // can be given anything.
    let calls = terms.calls().iter();
    let inner = calls.filter(|call| call.function == FunctionId(2));
    let callers: Vec<Caller> = inner.map(|call| call.caller).collect();
    assert!(
        matches!(callers.as_slice(), [Caller::Call(..), Caller::Unknown]),
        "{callers:?}"
    );
}

#[test]
fn a_value_that_comes_by_two_ways_is_one_of_two() {
    let blocks = vec![
        block(&START, vec![], branch(0, to(1, &[0, 2]), to(1, &[1, 2]))),
        block(
            &[4, 5],
            vec![inst(arithmetic::INC, &[4], &[6], &[])],
            returns(&[]),
        ),
    ];
    let expected = [
        "one of(balance, coins)",
        "message",
        "inc(one of(balance, coins))",
    ];
    assert_eq!(texts(blocks, &[4, 5, 6]), expected);
}

#[test]
fn a_way_without_a_formula_does_not_hide_the_others() {
    let blocks = vec![
        block(
            &START,
            vec![inst(context::RANDU256, &[], &[4], &[])],
            branch(0, to(1, &[4]), to(1, &[1])),
        ),
        block(&[5], vec![], returns(&[])),
    ];
    assert_eq!(texts(blocks, &[5]), ["one of(coins, made of random)"]);
}

#[test]
fn of_more_than_eight_ways_the_first_ones_are_kept() {
    // All blocks but the last are a chain, and a way leads out of each to the last.
    let ways = |last: usize| {
        let mut blocks = vec![block(&START, vec![], Exit::Jump(to(1, &[1])))];
        for place in 1..last {
            let own = u32::try_from(place).unwrap() * 10;
            let next = branch(own, to(last, &[own]), to(place + 1, &[own + 1]));
            let body = vec![inst(arithmetic::INC, &[own], &[own + 1], &[])];
            blocks.push(block(&[own], body, next));
        }
        blocks.push(block(&[990], vec![], returns(&[])));
        texts(blocks, &[990]).remove(0)
    };
    let inc = |count: usize| format!("{}coins{}", "inc(".repeat(count), ")".repeat(count));
    let first = |count: usize| (0..count).map(inc).collect::<Vec<_>>().join(", ");
    assert_eq!(ways(8), format!("one of({})", first(8)));
    // The place of the rest among them tells nothing.
    let nine = ways(9);
    assert!(
        nine.contains(&first(7)) && nine.contains("made of coins"),
        "{nine}"
    );
    assert!(!nine.contains(&inc(7)), "{nine}");
}

#[test]
fn a_loop_keeps_only_the_formula_that_does_not_change() {
    let blocks = vec![
        block(&START, vec![push(4, 0)], Exit::Jump(to(1, &[4, 3, 1]))),
        block(&[5, 6, 7], vec![], branch(7, to(2, &[]), to(3, &[]))),
        block(
            &[],
            vec![inst(cell::LDU, &[6], &[8, 9], &[number(8)])],
            Exit::Jump(to(1, &[8, 9, 7])),
        ),
        block(&[], vec![], returns(&[])),
    ];
    let expected = [
        "made of body",
        "made of body",
        "coins",
        "ldu(made of body, 8).0",
    ];
    assert_eq!(texts(blocks, &[5, 6, 7, 8]), expected);
}

#[test]
fn a_count_of_turns_is_made_of_the_whole_count() {
    let exit = Exit::Repeat {
        count: Value(1),
        again: to(1, &[2]),
        after: to(2, &[]),
    };
    let blocks = vec![
        block(&START, vec![], exit),
        block(&[4, 5], vec![], returns(&[])),
        block(&[], vec![], returns(&[])),
    ];
    assert_eq!(texts(blocks, &[4, 5]), ["made of coins", "message"]);
}

/// Looks something up, and goes to b1 with a slice or to b2 without one.
fn lookup() -> Vec<Block> {
    let inst = inst(dictionary::DICTUGET, &[1, 4, 0], &[], &[]);
    let (yes, no) = (to(1, &[]), to(2, &[]));
    vec![
        block(&START, vec![null(4)], Exit::Either { inst, yes, no }),
        block(&[5], vec![push(9, 1)], returns(&[])),
        block(&[], vec![push(8, 1)], returns(&[])),
    ]
}

#[test]
fn an_outcome_tells_what_it_gives_and_that_it_was_so() {
    let looked = "dictuget(coins, null, balance)";
    assert_eq!(texts(lookup(), &[5]), [format!("{looked}.0")]);
    assert_eq!(known(lookup(), 1, 0), [format!("{looked}.1 is not 0")]);
    assert_eq!(known(lookup(), 2, 0), [format!("{looked}.1 is 0")]);
}

#[test]
fn an_error_brings_the_memory_of_any_time_and_what_held_before() {
    let body = vec![
        throw(control::THROWIF, 0),
        write(2, 1),
        restore(2, C4),
        write(3, 1),
    ];
    let blocks = vec![
        block(
            &START,
            vec![throw(control::THROWIF, 1)],
            Exit::Jump(to(1, &[])),
        ),
        guarded(block(&[], body, returns(&[])), to(2, &[1])),
        block(&[5, 6, 7], vec![save(8, C4), read(9, 1)], returns(&[])),
    ];
    let unknown = "made of unknown";
    let expected = [
        "coins",
        unknown,
        unknown,
        "made of message, storage",
        "made of message, body",
    ];
    assert_eq!(texts(blocks.clone(), &[5, 6, 7, 8, 9]), expected);
    assert_eq!(known(blocks, 2, 0), ["coins is 0"]);
}

#[test]
fn storage_and_globals_hold_what_was_written_last() {
    let body = vec![
        save(4, C4),
        read(5, 1),
        restore(2, C4),
        write(0, 1),
        write(1, 1),
        save(6, C4),
        read(7, 1),
        read(8, 2),
    ];
    let expected = ["storage", "null", "message", "coins", "null"];
    assert_eq!(one(body, &[4, 5, 6, 7, 8]), expected);
}

#[test]
fn a_global_written_on_one_way_can_still_be_null() {
    let blocks = vec![
        block(&START, vec![], branch(0, to(1, &[]), to(2, &[]))),
        block(&[], vec![write(1, 1)], Exit::Jump(to(2, &[]))),
        block(&[], vec![read(4, 1)], returns(&[])),
    ];
    assert_eq!(texts(blocks, &[4]), ["one of(coins, null)"]);
}

#[test]
fn a_write_to_a_variable_that_is_not_known_can_be_to_any() {
    let body = vec![
        write(0, 1),
        inst(context::SETGLOBVAR, &[3, 0], &[], &[]),
        read(4, 1),
    ];
    assert_eq!(one(body, &[4]), ["made of unknown"]);
}

#[test]
fn what_a_call_writes_is_seen_after_it() {
    let writes = plain(vec![block(
        &[0],
        vec![read(1, 1), write(0, 1)],
        returns(&[]),
    )]);
    let body = vec![write(1, 1), call(2, &[0], &[]), read(4, 1)];
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![writes]);
    let terms = Terms::find(&module);
    assert_eq!(texts_in(&terms, call_of(&terms, 2), &[1]), ["coins"]);
    assert_eq!(texts_in(&terms, call_of(&terms, 1), &[4]), ["balance"]);
}

#[test]
fn a_context_put_back_undoes_what_was_written_since() {
    let body = vec![
        write(0, 1),
        save(4, C7),
        write(1, 1),
        restore(4, C7),
        read(5, 1),
    ];
    assert_eq!(one(body, &[5]), ["balance"]);
    let body = vec![
        write(0, 1),
        inst(tuple::TUPLE, &[0, 1], &[4], &[number(2)]),
        restore(4, C7),
        read(5, 1),
        inst(context::NOW, &[], &[6], &[]),
    ];
    let expected = ["made of unknown", "made of unknown"];
    assert_eq!(one(body, &[5, 6]), expected);
}

#[test]
fn after_code_that_is_not_known_nothing_is() {
    let run = |then| Exit::Run {
        code: Value(4),
        values: vec![],
        then,
    };
    let first = |exit| vec![block(&START, vec![write(1, 1), save(4, C3)], exit)];
    let after = plain(vec![block(
        &[0],
        vec![read(1, 1), save(2, C4)],
        returns(&[]),
    )]);
    let module = on_message(first(run(Some(FunctionId(2)))), vec![after]);
    let terms = Terms::find(&module);
    let unknown = "made of unknown";
    for (place, call) in terms.calls().iter().enumerate() {
        if call.function == FunctionId(2) {
            let own = texts_in(&terms, CallId(place), &[0, 1, 2]);
            assert_eq!(own, [unknown; 3]);
        }
    }
}

#[test]
fn code_that_is_not_known_can_run_any_method_again() {
    let is_run = |exit, coverage| {
        let blocks = vec![block(&START, vec![save(4, C3)], exit)];
        let mut draft = on_message(blocks, vec![]).into_draft();
        draft.coverage = coverage;
        let terms = Terms::find(&draft.verify().unwrap());
        let mut calls = terms.calls().iter();
        calls.any(|call| call.function == FunctionId(1) && call.caller == Caller::Unknown)
    };
    let unclear = |reason| Exit::Unknown {
        reason,
        values: vec![],
    };
    let run = Exit::Run {
        code: Value(4),
        values: vec![],
        then: None,
    };
    assert!(is_run(run, Coverage::Full));
    assert!(is_run(unclear(Reason::UnknownJump), Coverage::Full));
    assert!(is_run(returns(&[]), Coverage::Partial));
    assert!(!is_run(returns(&[]), Coverage::Full));
    // An empty stack is a sure failure: no code runs after it.
    assert!(!is_run(unclear(Reason::EmptyStack), Coverage::Full));
}

#[test]
fn what_is_new_at_every_reading_has_no_formula() {
    let body = vec![
        inst(context::RANDU256, &[], &[4], &[]),
        inst(context::GASCONSUMED, &[], &[5], &[]),
        inst(context::RAND, &[1], &[6], &[]),
    ];
    let expected = ["made of random", "made of gas", "made of coins, random"];
    assert_eq!(one(body, &[4, 5, 6]), expected);
}

#[test]
fn a_tuple_gives_back_what_was_put_in() {
    let body = vec![
        inst(tuple::TUPLE, &[0, 1], &[4], &[number(2)]),
        inst(tuple::UNTUPLE, &[4], &[5, 6], &[number(2)]),
        inst(tuple::SETINDEX, &[4, 2], &[7], &[number(0)]),
        inst(tuple::INDEX, &[7], &[8], &[number(0)]),
        inst(tuple::INDEX, &[7], &[9], &[number(1)]),
        inst(tuple::INDEX, &[7], &[10], &[number(2)]),
        push(11, 1),
        inst(tuple::INDEXVAR, &[7, 11], &[12], &[]),
        inst(tuple::INDEXVAR, &[7, 0], &[13], &[]),
    ];
    let expected = [
        "balance",
        "coins",
        "tuple(message, coins, 2)",
        "message",
        "coins",
        "index(tuple(message, coins, 2), 2)",
        "coins",
        "indexvar(tuple(message, coins, 2), balance)",
    ];
    assert_eq!(one(body, &[5, 6, 7, 8, 9, 10, 12, 13]), expected);
}

#[test]
fn a_throw_that_did_not_happen_tells_from_the_next_instruction_on() {
    let body = vec![
        less([0, 1], 4),
        throw(control::THROWIFNOT, 4),
        throw(control::THROWIF, 0),
        push(5, 1),
    ];
    let blocks = vec![
        block(&START, body, Exit::Jump(to(1, &[]))),
        block(&[], vec![push(6, 1)], returns(&[])),
    ];
    let less = "less(balance, coins) is not 0";
    let nothing: [&str; 0] = [];
    assert_eq!(known(blocks.clone(), 0, 0), nothing);
    assert_eq!(known(blocks.clone(), 0, 1), nothing);
    assert_eq!(known(blocks.clone(), 0, 2), [less]);
    assert_eq!(known(blocks.clone(), 0, 3), ["balance is 0", less]);
    assert_eq!(known(blocks, 1, 0), ["balance is 0", less]);
}

#[test]
fn where_ways_meet_only_what_holds_on_each_is_left() {
    let check = |flag| vec![throw(control::THROWIF, flag)];
    let blocks = vec![
        block(&START, vec![], branch(0, to(1, &[]), to(2, &[]))),
        block(&[], check(1), Exit::Jump(to(3, &[]))),
        block(&[], check(1), Exit::Jump(to(3, &[]))),
        block(&[], vec![push(4, 1)], returns(&[])),
    ];
    assert_eq!(known(blocks.clone(), 1, 0), ["balance is not 0"]);
    assert_eq!(known(blocks.clone(), 2, 0), ["balance is 0"]);
    assert_eq!(known(blocks, 3, 0), ["coins is 0"]);
}

#[test]
fn a_loop_knows_only_what_held_before_it() {
    let blocks = vec![
        block(
            &START,
            vec![throw(control::THROWIF, 0)],
            Exit::Jump(to(1, &[])),
        ),
        block(&[], vec![push(4, 1)], branch(1, to(2, &[]), to(3, &[]))),
        block(&[], vec![], Exit::Jump(to(1, &[]))),
        block(&[], vec![push(5, 1)], returns(&[])),
    ];
    assert_eq!(known(blocks.clone(), 1, 0), ["balance is 0"]);
    assert_eq!(known(blocks, 3, 0), ["balance is 0", "coins is 0"]);
}

#[test]
fn a_condition_goes_into_a_call_and_comes_back_from_it() {
    let checks = plain(vec![block(
        &[0],
        vec![throw(control::THROWIFNOT, 0)],
        returns(&[]),
    )]);
    let body = vec![throw(control::THROWIF, 1), call(2, &[0], &[]), push(4, 1)];
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![checks]);
    let terms = Terms::find(&module);
    assert_eq!(known_in(&terms, 2, 0, 0), ["coins is 0"]);
    assert_eq!(
        known_in(&terms, 1, 0, 2),
        ["balance is not 0", "coins is 0"]
    );
}

/// All that is known after a throw that did not happen, by what an instruction
/// gives for `balance` and `coins`, or for the first of them and a number.
fn after(throws: Op, inst: Inst) -> Vec<String> {
    let body = vec![inst, throw(throws, 4), push(5, 1)];
    known(vec![block(&START, body, returns(&[]))], 0, 2)
}

#[test]
fn a_condition_on_two_numbers_tells_of_each_where_it_can() {
    let of_both = |op| inst(op, &[0, 1], &[4], &[]);
    let (and, or) = (of_both(arithmetic::AND), of_both(arithmetic::OR));
    let expected = [
        "balance is not 0",
        "coins is not 0",
        "and(balance, coins) is not 0",
    ];
    assert_eq!(after(control::THROWIFNOT, and.clone()), expected);
    let expected = ["and(balance, coins) is 0"];
    assert_eq!(after(control::THROWIF, and), expected);
    let expected = ["balance is 0", "coins is 0", "or(balance, coins) is 0"];
    assert_eq!(after(control::THROWIF, or.clone()), expected);
    let expected = ["or(balance, coins) is not 0"];
    assert_eq!(after(control::THROWIFNOT, or), expected);
}

#[test]
fn a_comparison_with_zero_tells_of_the_number() {
    let of = |op, own| inst(op, &[0], &[4], &[number(own)]);
    let equal = of(arithmetic::EQINT, 0);
    let expected = ["balance is 0", "eqint(balance, 0) is not 0"];
    assert_eq!(after(control::THROWIFNOT, equal.clone()), expected);
    let expected = ["balance is not 0", "eqint(balance, 0) is 0"];
    assert_eq!(after(control::THROWIF, equal), expected);
    let differs = of(arithmetic::NEQINT, 0);
    let expected = ["balance is not 0", "neqint(balance, 0) is not 0"];
    assert_eq!(after(control::THROWIFNOT, differs.clone()), expected);
    let expected = ["balance is 0", "neqint(balance, 0) is 0"];
    assert_eq!(after(control::THROWIF, differs), expected);
    let with_one = of(arithmetic::EQINT, 1);
    let expected = ["eqint(balance, 1) is not 0"];
    assert_eq!(after(control::THROWIFNOT, with_one), expected);
}

#[test]
fn a_number_turned_over_is_zero_only_for_one() {
    let not = inst(arithmetic::NOT, &[0], &[4], &[]);
    let expected = ["balance is not 0", "not(balance) is 0"];
    assert_eq!(after(control::THROWIF, not.clone()), expected);
    // Of `1` it is `-2`, and neither is zero.
    let expected = ["not(balance) is not 0"];
    assert_eq!(after(control::THROWIFNOT, not), expected);
}

#[test]
fn nothing_is_made_where_no_run_comes() {
    let blocks = vec![
        block(
            &START,
            vec![push(4, 0)],
            branch(4, to(1, &[0]), to(1, &[1])),
        ),
        block(
            &[5],
            vec![throw(control::THROWIFNOT, 4), push(6, 1)],
            returns(&[]),
        ),
    ];
    // Only the way of a zero is there, and after it the throw is sure.
    assert_eq!(texts(blocks, &[5, 6]), ["coins", "never"]);
    let terms = Terms::find(&on_message(
        vec![block(&START, vec![], returns(&[]))],
        vec![],
    ));
    let missing = terms.of(call_of(&terms, 1), Value(99));
    assert_eq!(*terms.term(missing), Term::OneOf(vec![]));
}

#[test]
fn nothing_comes_after_null_where_it_always_fails() {
    let body = vec![null(4), inst(cell::CTOS, &[4], &[5], &[]), push(6, 1)];
    assert_eq!(one(body, &[4, 5, 6]), ["null", "never", "never"]);
    // A dictionary can be null, for that is an empty one.
    let body = vec![null(4), inst(cell::CDEPTH, &[4], &[5], &[]), push(6, 1)];
    assert_eq!(one(body, &[5, 6]), ["cdepth(null)", "1"]);
}

#[test]
fn nothing_comes_after_a_call_that_never_comes_back() {
    let code = ErrorCode::Known(ExitCode(5));
    let throws = plain(vec![block(&[], vec![], Exit::Throw { code, arg: None })]);
    let body = vec![call(2, &[], &[]), push(4, 1)];
    let module = on_message(vec![block(&START, body, returns(&[]))], vec![throws]);
    let terms = Terms::find(&module);
    assert_eq!(texts_in(&terms, call_of(&terms, 1), &[4]), ["never"]);
}

#[test]
fn inputs_tell_what_a_value_is_made_of() {
    let body = vec![
        save(4, C4),
        inst(cell::CTOS, &[4], &[5], &[]),
        inst(cell::LDU, &[5], &[6, 7], &[number(8)]),
        less([6, 1], 8),
        inst(context::GETPARAM, &[], &[9], &[number(2)]),
        push(10, 1),
    ];
    let terms = Terms::find(&on_message(vec![block(&START, body, returns(&[]))], vec![]));
    let of = |number| terms.inputs(terms.of(call_of(&terms, 1), Value(number)));
    assert_eq!(of(6), Inputs::STORAGE);
    assert_eq!(of(8), Inputs::STORAGE.or(Inputs::COINS));
    assert_eq!(of(9), Inputs::CONTEXT);
    assert_eq!(of(10), Inputs::NOTHING);
    assert_eq!(of(8).to_string(), "coins, storage");
    assert_eq!(of(10).to_string(), "nothing");
}

#[test]
fn a_long_formula_is_cut_in_the_text() {
    let add = |number: u32| inst(arithmetic::INC, &[number], &[number + 1], &[]);
    let body = (4..30).map(add).collect();
    let blocks = vec![block(&[0, 1, 2, 3, 4], body, returns(&[]))];
    let expected = format!("{}..{}", "inc(".repeat(16), ")".repeat(16));
    assert_eq!(texts(blocks, &[30]), [expected]);
}

#[test]
fn a_place_outside_the_call_has_no_conditions() {
    let body = vec![throw(control::THROWIF, 0), push(4, 1)];
    let terms = Terms::find(&on_message(vec![block(&START, body, returns(&[]))], vec![]));
    let call = call_of(&terms, 1);
    let at = |function, block| {
        let spot = Spot::Exit;
        terms.known(
            call,
            Place::Block(FunctionId(function), BlockId(block), spot),
        )
    };
    assert_eq!(at(1, 0).len(), 1);
    assert_eq!(at(0, 0), []);
    assert_eq!(at(1, 7), []);
}

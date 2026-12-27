//! Each rule by which a formula or a condition is found, on the shortest module where it is seen.

use ltvm::{
    BlockId, CallId, Caller, Condition, Data, FunctionId, Input, Inputs, InstId, Module, Place,
    Spot, Term, Terms, Value,
};
use ltvm_asm::context;
use ltvm_cell::Bits;
use ltvm_fixtures::module;

/// An entry that only looks for a method.
const ENTRY: &str = "
fn f0 {
b0(v0, v1, v2, v3, v4):
    method v4 with v0, v1, v2, v3 else b1()
b1():
    throw 11
}
";
/// What is known of a value after code that is not.
const UNKNOWN: &str = "made of unknown";

/// These functions after such an entry, the first of them is `f1`.
fn contract(functions: &str) -> Module {
    module(&format!("{ENTRY}{functions}"))
}

/// A contract with this one method, which a message runs. It gets the balance, the
/// coins, the message and its body.
fn on_message(blocks: &str) -> Terms {
    Terms::find(&contract(&format!("fn f1 = method 0 {{\n{blocks}\n}}")))
}

/// The same for a method of one block.
fn in_block(body: &str) -> Terms {
    on_message(&format!("b0(v0, v1, v2, v3):\n{body}\nreturn"))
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

/// The formulas of some values of the method that a message runs.
fn texts(terms: &Terms, numbers: &[u32]) -> Vec<String> {
    texts_in(terms, call_of(terms, 1), numbers)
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

fn known(terms: &Terms, block: usize, step: usize) -> Vec<String> {
    known_in(terms, 1, block, step)
}

#[test]
fn a_formula_tells_how_the_value_is_made() {
    let terms = in_block(
        "v4 = ctos v2
        v5, v6 = ldu v4, 4
        v7, v8 = ldu v3, 32
        v9 = less v5, v7",
    );
    let expected = [
        "ldu(ctos(message), 4).1",
        "less(ldu(ctos(message), 4).0, ldu(body, 32).0)",
    ];
    assert_eq!(texts(&terms, &[6, 9]), expected);
}

#[test]
fn what_is_written_in_the_code_is_told_as_it_is() {
    let terms = in_block(
        "v4 = pushint_4 7
        v5 = pushpow2 8
        v6 = pushpow2dec 8
        v7 = pushnegpow2 8
        v8 = pushnull
        v9 = pushslice x{}
        v10 = now",
    );
    let expected = ["7", "256", "255", "-256", "null"];
    assert_eq!(texts(&terms, &[4, 5, 6, 7, 8]), expected);
    let term = |number| terms.term(terms.of(call_of(&terms, 1), Value(number)));
    let empty = Data {
        bits: Bits::default(),
        refs: vec![],
    };
    assert_eq!(*term(9), Term::Slice(empty));
    assert_eq!(*term(10), Term::Input(Input::Context(context::NOW)));
}

#[test]
fn constants_that_differ_only_in_length_make_different_terms() {
    let terms = in_block(
        "v4 = sdbegins v3, x{8}
        v5 = sdbegins v3, x{80}",
    );
    let expected = ["sdbegins(body, x{8})", "sdbegins(body, x{80})"];
    assert_eq!(texts(&terms, &[4, 5]), expected);
}

#[test]
fn the_same_work_has_the_same_term_in_every_function() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = ctos v2
            v5, v6 = ldu v4, 4
            calldict v2, f2
            return
        }
        fn f2 {
        b0(v0):
            v1 = ctos v0
            v2, v3 = ldu v1, 4
            return
        }",
    ));
    let own = terms.of(call_of(&terms, 1), Value(5));
    assert_eq!(terms.of(call_of(&terms, 2), Value(2)), own);
}

#[test]
fn a_function_called_by_its_code_is_followed_like_any_other() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = callref v2, f2
            return
        }
        fn f2 {
        b0(v0):
            v1 = ctos v0
            return v1
        }",
    ));
    assert_eq!(texts(&terms, &[4]), ["ctos(message)"]);
    let caller = terms.calls()[call_of(&terms, 2).0].caller;
    assert!(matches!(caller, Caller::Call(..)), "{caller:?}");
}

#[test]
fn a_run_starts_with_what_the_one_who_makes_it_brings() {
    let methods = [
        (1, "0", "v0, v1, v2, v3, v4"),
        (2, "-1", "v0"),
        (3, "-2", "v0"),
        (4, "70000", "v0, v1"),
    ];
    let methods = methods.map(|(place, method, params)| {
        format!("fn f{place} = method {method} {{\nb0({params}):\nreturn\n}}\n")
    });
    let terms = Terms::find(&contract(&methods.concat()));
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
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = calldict v0, f2
            v5 = calldict v1, f2
            return
        }
        fn f2 {
        b0(v0):
            v1 = inc v0
            return v1
        }",
    ));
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
    let expected = ["balance", "inc(balance)"];
    assert_eq!(texts_in(&terms, *first, &[0, 1]), expected);
    let expected = ["coins", "inc(coins)"];
    assert_eq!(texts_in(&terms, *second, &[0, 1]), expected);
    let given = texts(&terms, &[4, 5]);
    assert_eq!(given, ["inc(balance)", "inc(coins)"]);
}

#[test]
fn a_chain_that_comes_back_to_itself_is_cut() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            setglob v1, 1
            v4 = calldict v0, f2
            v5 = getglob 1
            return
        }
        fn f2 {
        b0(v0):
            v1 = calldict v0, f2
            return v1
        }",
    ));
    assert_eq!(texts(&terms, &[4, 5]), [UNKNOWN, UNKNOWN]);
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
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            if v0 then b1(v0, v2) else b1(v1, v2)
        b1(v4, v5):
            v6 = inc v4
            return",
    );
    let expected = [
        "one of(balance, coins)",
        "message",
        "inc(one of(balance, coins))",
    ];
    assert_eq!(texts(&terms, &[4, 5, 6]), expected);
}

#[test]
fn a_way_without_a_formula_does_not_hide_the_others() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            v4 = randu256
            if v0 then b1(v4) else b1(v1)
        b1(v5):
            return",
    );
    assert_eq!(texts(&terms, &[5]), ["one of(coins, made of random)"]);
}

#[test]
fn of_more_than_eight_ways_the_first_ones_are_kept() {
    // All blocks but the last are a chain, and a way leads out of each to the last.
    let ways = |last: usize| {
        let chain = (1..last).map(|place| {
            let (own, more, next) = (place * 10, place * 10 + 1, place + 1);
            format!(
                "b{place}(v{own}):
                    v{more} = inc v{own}
                    if v{own} then b{last}(v{own}) else b{next}(v{more})\n"
            )
        });
        let chain: String = chain.collect();
        let text = format!(
            "b0(v0, v1, v2, v3):
                jump b1(v1)
            {chain}
            b{last}(v990):
                return"
        );
        texts(&on_message(&text), &[990]).remove(0)
    };
    let inc = |count: usize| format!("{}coins{}", "inc(".repeat(count), ")".repeat(count));
    let first = |count: usize| (0..count).map(inc).collect::<Vec<_>>().join(", ");
    assert_eq!(ways(8), format!("one of({})", first(8)));
    // The place of the rest among them tells nothing.
    let nine = ways(9);
    let has_first = nine.contains(&first(7)) && !nine.contains(&inc(7));
    assert!(has_first && nine.contains("made of coins"), "{nine}");
}

#[test]
fn a_loop_keeps_only_the_formula_that_does_not_change() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            v4 = pushint_4 0
            jump b1(v4, v3, v1)
        b1(v5, v6, v7):
            if v7 then b2() else b3()
        b2():
            v8, v9 = ldu v6, 8
            jump b1(v8, v9, v7)
        b3():
            return",
    );
    let expected = [
        "made of body",
        "made of body",
        "coins",
        "ldu(made of body, 8).0",
    ];
    assert_eq!(texts(&terms, &[5, 6, 7, 8]), expected);
}

#[test]
fn a_count_of_turns_is_made_of_the_whole_count() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            repeat v1 in b1(v2) then b2()
        b1(v4, v5):
            return
        b2():
            return",
    );
    assert_eq!(texts(&terms, &[4, 5]), ["made of coins", "message"]);
}

#[test]
fn an_outcome_tells_what_it_gives_and_that_it_was_so() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            v4 = pushnull
            dictuget v1, v4, v0 then b1() else b2()
        b1(v5):
            v9 = pushint_4 1
            return
        b2():
            v8 = pushint_4 1
            return",
    );
    let looked = "dictuget(coins, null, balance)";
    assert_eq!(texts(&terms, &[5]), [format!("{looked}.0")]);
    assert_eq!(known(&terms, 1, 0), [format!("{looked}.1 is not 0")]);
    assert_eq!(known(&terms, 2, 0), [format!("{looked}.1 is 0")]);
}

#[test]
fn an_error_brings_the_memory_of_any_time_and_what_held_before() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            throwif v1, 100
            jump b1()
        b1() catch b2(v1):
            throwif v0, 100
            setglob v2, 1
            popctr v2, c4
            setglob v3, 1
            return
        b2(v5, v6, v7):
            v8 = pushctr c4
            v9 = getglob 1
            return",
    );
    let expected = [
        "coins",
        UNKNOWN,
        UNKNOWN,
        "made of message, storage",
        "made of message, body",
    ];
    assert_eq!(texts(&terms, &[5, 6, 7, 8, 9]), expected);
    assert_eq!(known(&terms, 2, 0), ["coins is 0"]);
}

#[test]
fn storage_and_globals_hold_what_was_written_last() {
    let terms = in_block(
        "v4 = pushctr c4
        v5 = getglob 1
        popctr v2, c4
        setglob v0, 1
        setglob v1, 1
        v6 = pushctr c4
        v7 = getglob 1
        v8 = getglob 2",
    );
    let expected = ["storage", "null", "message", "coins", "null"];
    assert_eq!(texts(&terms, &[4, 5, 6, 7, 8]), expected);
}

#[test]
fn a_global_written_on_one_way_can_still_be_null() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            if v0 then b1() else b2()
        b1():
            setglob v1, 1
            jump b2()
        b2():
            v4 = getglob 1
            return",
    );
    assert_eq!(texts(&terms, &[4]), ["one of(coins, null)"]);
}

#[test]
fn a_write_to_a_variable_that_is_not_known_can_be_to_any() {
    let terms = in_block(
        "setglob v0, 1
        setglobvar v3, v0
        v4 = getglob 1",
    );
    assert_eq!(texts(&terms, &[4]), [UNKNOWN]);
}

#[test]
fn what_a_call_writes_is_seen_after_it() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            setglob v1, 1
            calldict v0, f2
            v4 = getglob 1
            return
        }
        fn f2 {
        b0(v0):
            v1 = getglob 1
            setglob v0, 1
            return
        }",
    ));
    assert_eq!(texts_in(&terms, call_of(&terms, 2), &[1]), ["coins"]);
    assert_eq!(texts(&terms, &[4]), ["balance"]);
}

#[test]
fn a_context_put_back_undoes_what_was_written_since() {
    let terms = in_block(
        "setglob v0, 1
        v4 = pushctr c7
        setglob v1, 1
        popctr v4, c7
        v5 = getglob 1",
    );
    assert_eq!(texts(&terms, &[5]), ["balance"]);
    let terms = in_block(
        "setglob v0, 1
        v4 = tuple v0, v1, 2
        popctr v4, c7
        v5 = getglob 1
        v6 = now",
    );
    assert_eq!(texts(&terms, &[5, 6]), [UNKNOWN, UNKNOWN]);
}

#[test]
fn after_code_that_is_not_known_nothing_is() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            setglob v1, 1
            v4 = pushctr c3
            run v4 then f2
        }
        fn f2 {
        b0(v0):
            v1 = getglob 1
            v2 = pushctr c4
            return
        }",
    ));
    for (place, call) in terms.calls().iter().enumerate() {
        if call.function == FunctionId(2) {
            let own = texts_in(&terms, CallId(place), &[0, 1, 2]);
            assert_eq!(own, [UNKNOWN; 3]);
        }
    }
}

#[test]
fn code_that_is_not_known_can_run_any_method_again() {
    let is_run = |exit: &str, after: &str| {
        let terms = Terms::find(&contract(&format!(
            "fn f1 = method 0 {{
            b0(v0, v1, v2, v3):
                v4 = pushctr c3
                {exit}
            }}
            {after}"
        )));
        let mut calls = terms.calls().iter();
        calls.any(|call| call.function == FunctionId(1) && call.caller == Caller::Unknown)
    };
    assert!(is_run("run v4", ""));
    assert!(is_run("unknown jump", ""));
    assert!(is_run("return", "unknown methods"));
    assert!(!is_run("return", ""));
    // An empty stack is a sure failure: no code runs after it.
    assert!(!is_run("empty stack", ""));
}

#[test]
fn what_is_new_at_every_reading_has_no_formula() {
    let terms = in_block(
        "v4 = randu256
        v5 = gasconsumed
        v6 = rand v1",
    );
    let expected = ["made of random", "made of gas", "made of coins, random"];
    assert_eq!(texts(&terms, &[4, 5, 6]), expected);
}

#[test]
fn a_tuple_gives_back_what_was_put_in() {
    let terms = in_block(
        "v4 = tuple v0, v1, 2
        v5, v6 = untuple v4, 2
        v7 = setindex v4, v2, 0
        v8 = index v7, 0
        v9 = index v7, 1
        v10 = index v7, 2
        v11 = pushint_4 1
        v12 = indexvar v7, v11
        v13 = indexvar v7, v0",
    );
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
    assert_eq!(texts(&terms, &[5, 6, 7, 8, 9, 10, 12, 13]), expected);
}

#[test]
fn a_throw_that_did_not_happen_tells_from_the_next_instruction_on() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            v4 = less v0, v1
            throwifnot v4, 100
            throwif v0, 100
            v5 = pushint_4 1
            jump b1()
        b1():
            v6 = pushint_4 1
            return",
    );
    let less = "less(balance, coins) is not 0";
    let nothing: [&str; 0] = [];
    assert_eq!(known(&terms, 0, 0), nothing);
    assert_eq!(known(&terms, 0, 1), nothing);
    assert_eq!(known(&terms, 0, 2), [less]);
    assert_eq!(known(&terms, 0, 3), ["balance is 0", less]);
    assert_eq!(known(&terms, 1, 0), ["balance is 0", less]);
}

#[test]
fn where_ways_meet_only_what_holds_on_each_is_left() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            if v0 then b1() else b2()
        b1():
            throwif v1, 100
            jump b3()
        b2():
            throwif v1, 100
            jump b3()
        b3():
            v4 = pushint_4 1
            return",
    );
    assert_eq!(known(&terms, 1, 0), ["balance is not 0"]);
    assert_eq!(known(&terms, 2, 0), ["balance is 0"]);
    assert_eq!(known(&terms, 3, 0), ["coins is 0"]);
}

#[test]
fn a_loop_knows_only_what_held_before_it() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            throwif v0, 100
            jump b1()
        b1():
            v4 = pushint_4 1
            if v1 then b2() else b3()
        b2():
            jump b1()
        b3():
            v5 = pushint_4 1
            return",
    );
    assert_eq!(known(&terms, 1, 0), ["balance is 0"]);
    assert_eq!(known(&terms, 3, 0), ["balance is 0", "coins is 0"]);
}

#[test]
fn a_condition_goes_into_a_call_and_comes_back_from_it() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            throwif v1, 100
            calldict v0, f2
            v4 = pushint_4 1
            return
        }
        fn f2 {
        b0(v0):
            throwifnot v0, 100
            return
        }",
    ));
    assert_eq!(known_in(&terms, 2, 0, 0), ["coins is 0"]);
    let expected = ["balance is not 0", "coins is 0"];
    assert_eq!(known_in(&terms, 1, 0, 2), expected);
}

/// All that is known after a throw that did not happen, by what an instruction
/// gives for `v0` and `v1`: `balance` and `coins`.
fn after(throws: &str, inst: &str) -> Vec<String> {
    let body = format!("v4 = {inst}\n{throws} v4, 100\nv5 = pushint_4 1");
    known(&in_block(&body), 0, 2)
}

#[test]
fn a_condition_on_two_numbers_tells_of_each_where_it_can() {
    let expected = [
        "balance is not 0",
        "coins is not 0",
        "and(balance, coins) is not 0",
    ];
    assert_eq!(after("throwifnot", "and v0, v1"), expected);
    let expected = ["and(balance, coins) is 0"];
    assert_eq!(after("throwif", "and v0, v1"), expected);
    let expected = ["balance is 0", "coins is 0", "or(balance, coins) is 0"];
    assert_eq!(after("throwif", "or v0, v1"), expected);
    let expected = ["or(balance, coins) is not 0"];
    assert_eq!(after("throwifnot", "or v0, v1"), expected);
}

#[test]
fn a_comparison_with_zero_tells_of_the_number() {
    let expected = ["balance is 0", "eqint(balance, 0) is not 0"];
    assert_eq!(after("throwifnot", "eqint v0, 0"), expected);
    let expected = ["balance is not 0", "eqint(balance, 0) is 0"];
    assert_eq!(after("throwif", "eqint v0, 0"), expected);
    let expected = ["balance is not 0", "neqint(balance, 0) is not 0"];
    assert_eq!(after("throwifnot", "neqint v0, 0"), expected);
    let expected = ["balance is 0", "neqint(balance, 0) is 0"];
    assert_eq!(after("throwif", "neqint v0, 0"), expected);
    let expected = ["eqint(balance, 1) is not 0"];
    assert_eq!(after("throwifnot", "eqint v0, 1"), expected);
}

#[test]
fn a_number_turned_over_is_zero_only_for_one() {
    let expected = ["balance is not 0", "not(balance) is 0"];
    assert_eq!(after("throwif", "not v0"), expected);
    // Of `1` it is `-2`, and neither is zero.
    let expected = ["not(balance) is not 0"];
    assert_eq!(after("throwifnot", "not v0"), expected);
}

#[test]
fn nothing_is_made_where_no_run_comes() {
    let terms = on_message(
        "b0(v0, v1, v2, v3):
            v4 = pushint_4 0
            if v4 then b1(v0) else b1(v1)
        b1(v5):
            throwifnot v4, 100
            v6 = pushint_4 1
            return",
    );
    // Only the way of a zero is there, and after it the throw is sure.
    assert_eq!(texts(&terms, &[5, 6]), ["coins", "never"]);
    let terms = in_block("");
    let missing = terms.of(call_of(&terms, 1), Value(99));
    assert_eq!(*terms.term(missing), Term::OneOf(vec![]));
}

#[test]
fn nothing_comes_after_null_where_it_always_fails() {
    let terms = in_block(
        "v4 = pushnull
        v5 = ctos v4
        v6 = pushint_4 1",
    );
    assert_eq!(texts(&terms, &[4, 5, 6]), ["null", "never", "never"]);
    // A dictionary can be null, for that is an empty one.
    let terms = in_block(
        "v4 = pushnull
        v5 = cdepth v4
        v6 = pushint_4 1",
    );
    assert_eq!(texts(&terms, &[5, 6]), ["cdepth(null)", "1"]);
}

#[test]
fn nothing_comes_after_a_call_that_never_comes_back() {
    let terms = Terms::find(&contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            calldict f2
            v4 = pushint_4 1
            return
        }
        fn f2 {
        b0():
            throw 5
        }",
    ));
    assert_eq!(texts(&terms, &[4]), ["never"]);
}

#[test]
fn inputs_tell_what_a_value_is_made_of() {
    let terms = in_block(
        "v4 = pushctr c4
        v5 = ctos v4
        v6, v7 = ldu v5, 8
        v8 = less v6, v1
        v9 = getparam 2
        v10 = pushint_4 1",
    );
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
    let adds = (4..30).map(|number| format!("v{} = inc v{number}\n", number + 1));
    let adds: String = adds.collect();
    let terms = on_message(&format!("b0(v0, v1, v2, v3, v4):\n{adds}return"));
    let expected = format!("{}..{}", "inc(".repeat(16), ")".repeat(16));
    assert_eq!(texts(&terms, &[30]), [expected]);
}

#[test]
fn a_place_outside_the_call_has_no_conditions() {
    let terms = in_block("throwif v0, 100\nv4 = pushint_4 1");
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

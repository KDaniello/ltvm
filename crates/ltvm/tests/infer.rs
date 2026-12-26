//! Each rule by which a type is found, on the shortest module where it is seen.

use ltvm::{
    BlockId, Clash, FunctionId, InstId, Module, Place, Spot, Type, Types, Value, parse, print_typed,
};
use ltvm_asm::{Effect, all, context};

/// An entry that only looks for a method.
const ENTRY: &str = "
fn f0 {
b0(v0, v1, v2, v3, v4):
    method v4 with v0, v1, v2, v3 else b1()
b1():
    throw 11
}
";

fn module(text: &str) -> Module {
    let draft = parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"));
    draft.verify().unwrap_or_else(|faults| panic!("{faults}"))
}

/// These functions after such an entry, the first of them is `f1`.
fn contract(functions: &str) -> Module {
    module(&format!("{ENTRY}{functions}"))
}

/// The types of some values of a contract with this one method, which gets
/// whatever a message brings.
fn on_message(blocks: &str, numbers: &[u32]) -> Vec<Type> {
    let module = contract(&format!("fn f1 = method 0 {{\n{blocks}\n}}"));
    of(&module, 1, numbers)
}

/// The same for a method of one block.
fn in_block(body: &str, numbers: &[u32]) -> Vec<Type> {
    let block = format!("b0(v0, v1, v2, v3):\n{body}\nreturn");
    on_message(&block, numbers)
}

fn of(module: &Module, function: usize, numbers: &[u32]) -> Vec<Type> {
    let types = Types::find(module);
    let numbers = numbers.iter().copied().map(Value);
    let kinds = numbers.map(|value| types.of(FunctionId(function), value));
    kinds.collect()
}

#[test]
fn a_type_stands_where_the_value_is_made() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = ctos v2
            v5, v6 = ldu v4, 32
            return v5
        }",
    );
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
    let module = module(
        "fn f0 {
        b0(v0):
            v1 = pushnull
            if v0 then b1(v0) else b1(v1)
        b1(v2):
            return v2
        }",
    );
    assert_eq!(
        of(&module, 0, &[0, 1, 2]),
        [Type::INT, Type::NULL, Type::INT.or(Type::NULL)]
    );
}

#[test]
fn a_loop_gives_its_parameters_what_comes_around() {
    // Null comes to b1 only from b2, and so to b2 only on the second turn.
    let module = module(
        "fn f0 {
        b0(v0):
            jump b1(v0)
        b1(v1):
            v2 = pushint_4 1
            if v2 then b2(v1) else b3()
        b2(v3):
            v4 = pushnull
            jump b1(v4)
        b3():
            return
        }",
    );
    let either = Type::INT.or(Type::NULL);
    assert_eq!(of(&module, 0, &[1, 3]), [either, either]);
}

#[test]
fn a_count_comes_first_to_every_turn() {
    let blocks = "
        b0(v0, v1, v2, v3):
            repeat v0 in b1(v2) then b2()
        b1(v4, v5):
            return
        b2():
            return";
    assert_eq!(on_message(blocks, &[4, 5]), [Type::INT, Type::CELL]);
}

#[test]
fn each_outcome_gives_its_own_values() {
    let blocks = "
        b0(v0, v1, v2, v3):
            v4 = pushnull
            dictuget v0, v4, v1 then b1(v2) else b2(v2)
        b1(v5, v6):
            return
        b2(v7):
            return";
    let types = on_message(blocks, &[5, 6, 7]);
    assert_eq!(types, [Type::CELL, Type::SLICE, Type::CELL]);
}

#[test]
fn an_error_brings_anything_and_a_number() {
    let blocks = "
        b0(v0, v1, v2, v3) catch b1(v2):
            return
        b1(v4, v5, v6):
            return";
    let types = on_message(blocks, &[4, 5, 6]);
    assert_eq!(types, [Type::CELL, Type::ANY, Type::INT]);
}

#[test]
fn a_choice_is_of_the_kinds_it_is_made_from() {
    let types = in_block("v4 = condsel v0, v2, v3", &[4]);
    assert_eq!(types, [Type::CELL.or(Type::SLICE)]);
}

#[test]
fn a_register_holds_one_kind() {
    let body = "
        v4 = pushctr c3
        v5 = pushctr c4
        v6 = pushctr c7";
    let types = in_block(body, &[4, 5, 6]);
    assert_eq!(types, [Type::CONT, Type::CELL, Type::TUPLE]);
}

#[test]
fn a_method_gets_what_those_who_run_it_bring() {
    let takes =
        |place, method| format!("fn f{place} = method {method} {{\nb0(v0, v1, v2):\nreturn\n}}\n");
    let methods = [(1, 0), (2, -1), (3, -2), (4, 85143)];
    let methods: String = methods.map(|(place, method)| takes(place, method)).concat();
    let module = contract(&methods);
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
    let module = module("fn f0 {\nb0(v0, v1):\nreturn\n}");
    assert_eq!(of(&module, 0, &[0, 1]), [Type::ANY, Type::INT]);
}

#[test]
fn a_method_gets_what_an_entry_that_does_more_hands_on() {
    let module = module(
        "fn f0 {
        b0(v0):
            v1 = pushnull
            method v0 with v1 else b1()
        b1():
            return
        }
        fn f1 = method 0 {
        b0(v0, v1):
            return
        }",
    );
    // What lies under the null is what the caller of the entry left there.
    assert_eq!(of(&module, 1, &[0, 1]), [Type::ANY, Type::NULL]);
}

#[test]
fn a_function_gets_and_gives_what_goes_through_the_calls() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = calldict v2, f2
            v5 = calldict v3, f2
            return
        }
        fn f2 = method 7 {
        b0(v0):
            return v0
        }",
    );
    let either = Type::CELL.or(Type::SLICE);
    assert_eq!(of(&module, 2, &[0]), [either]);
    assert_eq!(of(&module, 1, &[4, 5]), [either, either]);
}

#[test]
fn a_function_gives_what_any_of_its_ways_gives() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = calldict v0, v2, v3, f2
            return
        }
        fn f2 {
        b0(v0, v1, v2):
            if v0 then b1() else b2()
        b1():
            return v1
        b2():
            return v2
        }",
    );
    assert_eq!(of(&module, 1, &[4]), [Type::CELL.or(Type::SLICE)]);
}

#[test]
fn nothing_comes_after_a_call_that_never_comes_back() {
    let module = module(
        "fn f0 {
        b0():
            calldict f1
            v0 = pushnull
            return
        }
        fn f1 {
        b0():
            calldict f2
            unreachable
        }
        fn f2 {
        b0():
            throw 100
        }",
    );
    assert_eq!(of(&module, 0, &[0]), [Type::NEVER]);
}

#[test]
fn a_method_that_is_called_only_where_nothing_comes_is_still_asked() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = pushint_4 0
            throwifnot v4, 100
            calldict v2, f2
            return
        }
        fn f2 = method 7 {
        b0(v0):
            return
        }",
    );
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn code_that_is_a_value_can_get_anything() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = pushcont f2
            calldict v2, f2
            return
        }
        fn f2 {
        b0(v0):
            return
        }",
    );
    assert_eq!(of(&module, 1, &[4]), [Type::CONT]);
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn a_global_is_null_until_it_is_written() {
    let body = "
        v4 = getglob 1
        setglob v2, 1
        v5 = getglob 1
        v6 = getglob 2";
    let types = in_block(body, &[4, 5, 6]);
    assert_eq!(types, [Type::DICT, Type::CELL, Type::NULL]);
}

#[test]
fn a_global_written_on_one_way_can_still_be_null() {
    let blocks = "
        b0(v0, v1, v2, v3):
            if v0 then b1() else b2()
        b1():
            setglob v2, 1
            setglob v3, 2
            jump b3()
        b2():
            setglob v2, 1
            jump b3()
        b3():
            v4 = getglob 1
            v5 = getglob 2
            return";
    let types = on_message(blocks, &[4, 5]);
    assert_eq!(types, [Type::CELL, Type::SLICE.or(Type::NULL)]);
}

#[test]
fn a_call_can_write_a_global_for_its_caller() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            calldict v2, f2
            v4 = getglob 1
            v5 = getglob 2
            return
        }
        fn f2 {
        b0(v0):
            setglob v0, 1
            v1 = pushint_4 1
            if v1 then b1() else b2()
        b1():
            setglob v0, 2
            return
        b2():
            return
        }",
    );
    assert_eq!(of(&module, 1, &[4, 5]), [Type::CELL, Type::DICT]);
}

#[test]
fn a_function_can_rely_only_on_what_all_its_callers_wrote() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            setglob v2, 1
            setglob v2, 2
            calldict f3
            return
        }
        fn f2 = method -1 {
        b0(v0, v1, v2, v3):
            setglob v2, 1
            calldict f3
            return
        }
        fn f3 {
        b0():
            v0 = getglob 1
            v1 = getglob 2
            return
        }",
    );
    assert_eq!(of(&module, 3, &[0, 1]), [Type::CELL, Type::DICT]);
}

#[test]
fn an_error_comes_before_what_its_block_writes() {
    let blocks = "
        b0(v0, v1, v2, v3):
            setglob v2, 1
            jump b1()
        b1() catch b2():
            setglob v2, 2
            return
        b2(v4, v5):
            v6 = getglob 1
            v7 = getglob 2
            return";
    assert_eq!(on_message(blocks, &[6, 7]), [Type::CELL, Type::DICT]);
}

#[test]
fn a_tuple_put_back_undoes_what_was_written_since() {
    // It also goes through a parameter, as in a handler.
    let blocks = "
        b0(v0, v1, v2, v3):
            setglob v2, 1
            v4 = pushctr c7
            setglob v2, 2
            popctr v4, c7
            jump b1(v4)
        b1(v5):
            v6 = getglob 1
            v7 = getglob 2
            popctr v5, c7
            v8 = getglob 1
            return";
    let types = on_message(blocks, &[6, 7, 8]);
    // Of the parameter it is known only that it was saved in this function.
    assert_eq!(types, [Type::CELL, Type::DICT, Type::DICT]);
}

#[test]
fn a_tuple_from_elsewhere_can_hold_anything() {
    let body = "
        setglob v2, 1
        v4 = tuple v0, v1, 2
        popctr v4, c7
        v5 = getglob 1
        v6 = now";
    assert_eq!(in_block(body, &[5, 6]), [Type::ANY, Type::ANY]);
}

#[test]
fn a_global_whose_number_is_not_known_can_be_any() {
    let body = "
        setglob v2, 1
        setglobvar v3, v0
        v4 = getglob 1";
    assert_eq!(in_block(body, &[4]), [Type::ANY]);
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
        let names: Vec<String> = results.iter().map(|result| format!("v{result}")).collect();
        let body = format!(
            "v4 = tuple 0
            popctr v4, c7
            {} = {}",
            names.join(", "),
            op.name()
        );
        let types = in_block(&body, &results);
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
    let body = "
        v4 = tuple v0, v2, 2
        v5 = setindex v4, v3, 0
        v6 = tpush v5, v0
        v7, v8, v9 = untuple v6, 3
        v10 = index v4, 1
        v11 = last v6
        v12 = pushint_4 1
        v13 = indexvar v4, v12
        v14 = indexvar v4, v0
        v15 = balance
        v16 = index v15, 1";
    let expected = [
        (7, Type::SLICE),
        (8, Type::CELL),
        (9, Type::INT),
        (10, Type::CELL),
        (11, Type::INT),
        (13, Type::CELL),
        // Its number is not known.
        (14, Type::ANY),
        (16, Type::DICT),
    ];
    let (numbers, types): (Vec<u32>, Vec<Type>) = expected.into_iter().unzip();
    assert_eq!(in_block(body, &numbers), types);
}

#[test]
fn a_field_is_unknown_if_tuples_of_two_lengths_come() {
    let blocks = "
        b0(v0, v1, v2, v3):
            if v0 then b1() else b2()
        b1():
            v4 = tuple v2, v3, 2
            jump b3(v4, v4)
        b2():
            v5 = tuple v2, v0, 2
            v6 = tuple v2, 1
            jump b3(v5, v6)
        b3(v7, v8):
            v9, v10 = untuple v7, 2
            v11 = index v8, 0
            return";
    let types = on_message(blocks, &[9, 10, 11]);
    assert_eq!(types, [Type::CELL, Type::SLICE.or(Type::INT), Type::ANY]);
}

#[test]
fn a_tuple_in_a_tuple_is_not_looked_into() {
    let body = "
        v4 = tuple v0, 1
        v5 = tuple v4, 1
        v6 = untuple v5, 1
        v7 = untuple v6, 1";
    assert_eq!(in_block(body, &[6, 7]), [Type::TUPLE, Type::ANY]);
}

/// What method 0 and global variable 1 of a contract come to be, if it can also
/// go to a block with this exit. After the method stands this.
fn beside(exit: &str, after: &str) -> Vec<Type> {
    let module = contract(&format!(
        "fn f1 = method 0 {{
        b0(v0, v1, v2, v3):
            v6 = pushint_4 1
            setglob v6, 1
            v4 = getglob 1
            if v0 then b1() else b2()
        b1():
            v5 = pushctr c3
            {exit}
        b2():
            return
        }}
        {after}"
    ));
    of(&module, 1, &[3, 4])
}

#[test]
fn code_that_is_not_known_can_do_anything() {
    let anything = [Type::ANY, Type::ANY];
    for exit in [
        "run v5",
        "unknown jump",
        "unknown instruction",
        "undescribed explode",
        "too large",
    ] {
        assert_eq!(beside(exit, ""), anything, "{exit}");
    }
    assert_eq!(beside("return", "unknown methods"), anything);

    let known = [Type::SLICE, Type::INT];
    assert_eq!(beside("return", ""), known);
    // An empty stack is a sure failure: no code runs after it.
    assert_eq!(beside("empty stack", ""), known);
}

#[test]
fn what_goes_on_after_code_that_is_not_known_can_get_anything() {
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = pushctr c3
            run v4 then f2
        }
        fn f2 {
        b0(v0):
            return
        }",
    );
    assert_eq!(of(&module, 2, &[0]), [Type::ANY]);
}

#[test]
fn nothing_comes_after_a_sure_failure() {
    let fails = |op, value| {
        let blocks = format!(
            "b0(v0, v1, v2, v3):
                v4 = pushint_4 {value}
                {op} v4, 100
                v5 = pushnull
                jump b1(v2)
            b1(v6):
                return"
        );
        on_message(&blocks, &[5, 6]) == [Type::NEVER, Type::NEVER]
    };
    assert!(fails("throwifnot", 0));
    assert!(!fails("throwifnot", 1));
    assert!(fails("throwif", 1));
    assert!(!fails("throwif", 0));
}

#[test]
fn a_clash_tells_the_place_and_the_kinds() {
    // Nothing comes to v6, so it is no clash.
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = ctos v2
            v5 = add v0, v4
            v6 = ctos v0
            return
        }
        fn f2 = method -1 {
        b0(v0, v1, v2, v3):
            if v2 then b1(v0) else b1(v0)
        b1(v4):
            return
        }",
    );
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
    let module = contract(
        "fn f1 = method 0 {
        b0(v0, v1, v2, v3):
            v4 = pushnull
            if v0 then b1(v2) else b1(v4)
        b1(v5):
            v6 = ctos v5
            return
        }",
    );
    let types = Types::find(&module);
    assert_eq!(types.clashes(&module), []);
    assert_eq!(types.of(FunctionId(1), Value(6)), Type::SLICE);
}

#[test]
fn a_value_that_is_not_there_has_no_type() {
    let module = module("fn f0 {\nb0(v0):\nreturn\n}");
    assert_eq!(of(&module, 0, &[1]), [Type::NEVER]);
    assert_eq!(of(&module, 1, &[0]), [Type::NEVER]);
}

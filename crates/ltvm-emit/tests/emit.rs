//! IR back to code.
//!
//! What a contract does can only be told by the machine. Here it is checked
//! that the code is the one that was meant, and that it says the same when it
//! is lifted again.

use std::{fs, path::PathBuf};

use ltvm::{BlockId, Coverage, Draft, Exit, FunctionId, MethodId, parse, print};
use ltvm_asm::{BodyId, Code, End, Methods, Operand, assemble, disassemble};
use ltvm_cell::{read, write};
use ltvm_emit::{Error, emit};
use ltvm_lift::lift;

fn contract(name: &str) -> Draft {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let bytes = fs::read(fixtures.join(format!("{name}.boc"))).expect("the contract is there");
    lift(&disassemble(read(&bytes).expect("the contract is whole")))
}

/// The IR of a program of one cell.
fn program(hex: &str) -> Draft {
    let length = u8::try_from(hex.len() / 2).expect("a short program");
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, length + 2, 0];
    bag.extend([0, 2 * length]);
    for at in (0..hex.len()).step_by(2) {
        let byte = hex.get(at..at + 2).expect("bytes are whole");
        bag.push(u8::from_str_radix(byte, 16).expect("two digits make a byte"));
    }
    lift(&disassemble(read(&bag).expect("the bag is whole")))
}

/// A module written by hand.
fn hand(text: &str) -> Draft {
    parse(text).unwrap_or_else(|wrong| panic!("{wrong}\n{text}"))
}

/// Checks a draft and writes it.
fn emitted(draft: &Draft) -> Result<Code, Error> {
    let module = draft.clone().verify();
    emit(&module.unwrap_or_else(|rejected| panic!("{rejected}")))
}

/// Writes a module, puts it into cells and takes the cells apart again.
fn remake(module: &Draft) -> Code {
    let code = emitted(module).expect("the module can be written");
    let tree = assemble(&code).expect("the code can be put into cells");
    disassemble(read(&write(&tree)).expect("the bag is whole"))
}

/// The commands of a body, and those of the code in them.
fn text(code: &Code, id: BodyId) -> String {
    let body = code.bodies.get(id.0).expect("a body id is in its code");
    let commands = body.commands.iter().map(|command| {
        let operands = command.operands.iter().map(|operand| match operand {
            Operand::Number(number) => format!(" {number}"),
            Operand::Stack(place) => format!(" s{place}"),
            Operand::Register(register) => format!(" c{}", register.0),
            Operand::Code(id) => format!(" {{{}}}", text(code, *id)),
            Operand::Methods => " methods".into(),
            Operand::Cell(_) | Operand::Slice(_) => " data".into(),
        });
        command.op.name().to_string() + &operands.collect::<String>()
    });
    let commands: Vec<String> = commands.collect();
    assert_eq!(body.end, End::Finished);
    commands.join(", ")
}

fn written(hex: &str) -> String {
    let code = remake(&program(hex));
    text(&code, code.entry)
}

#[test]
fn every_contract_is_written_and_understood_again() {
    for name in [
        "acton-counter",
        "acton-jetton-wallet",
        "acton-multisig-order",
        "acton-notcoin-wallet",
        "acton-root-dns",
        "counter-func",
        "counter-tact",
        "counter-tolk",
        "usdt-minter",
        "usdt-wallet",
        "wallet-v5",
    ] {
        let module = contract(name);
        let again = lift(&remake(&module));
        assert_eq!(again.coverage, Coverage::Full, "{name}");
        let numbers = |module: &Draft| -> Vec<Option<MethodId>> {
            module
                .functions
                .iter()
                .map(|function| function.method)
                .collect()
        };
        // Code that is called from several places can be written there instead.
        let methods = |module: &Draft| {
            let all = numbers(module).into_iter();
            all.flatten().collect::<Vec<MethodId>>()
        };
        assert_eq!(methods(&again), methods(&module), "{name}");
        let mut blocks = again.functions.iter().flat_map(|function| &function.blocks);
        let is_known = blocks.all(|block| !matches!(block.exit, Exit::Unknown { .. }));
        assert!(is_known, "{name}");
    }
}

#[test]
fn a_contract_that_was_written_here_is_written_so_again() {
    for name in [
        "acton-counter",
        "acton-jetton-wallet",
        "acton-notcoin-wallet",
        "counter-func",
        "counter-tolk",
    ] {
        let once = lift(&remake(&contract(name)));
        let twice = lift(&remake(&once));
        assert_eq!(print(&twice), print(&once), "{name}");
    }
}

#[test]
fn values_are_copied_only_if_they_are_needed_later() {
    // push2 s0 s1, leq, throwifnot 100, sub
    let expected = "2dup, geq, throwifnot 100, sub";
    assert_eq!(written("5301bbf2e064a1"), expected);
}

#[test]
fn values_that_lie_the_other_way_round_get_the_mirrored_instruction() {
    for (one, other) in [
        ("sub", "subr"),
        ("less", "greater"),
        ("leq", "geq"),
        ("equal", "equal"),
        ("add", "add"),
        ("stref", "strefr"),
        ("stslice", "stslicer"),
        ("stb", "stbr"),
    ] {
        for (op, mirrored) in [(one, other), (other, one)] {
            let draft = hand(&format!(
                "fn f0 {{\nb0(v0, v1):\nv2 = {op} v1, v0\nreturn v2\n}}"
            ));
            let code = remake(&draft);
            assert_eq!(text(&code, code.entry), mirrored);
        }
    }
}

#[test]
fn a_constant_is_pushed_where_it_is_read() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0, v1):
            v2 = pushint_8 100
            v3 = pushint_4 7
            v4 = mul v0, v1
            v5 = add v4, v2
            throwif v5, 9
            return v3
        }",
    ));
    let expected = "mul, pushint_8 100, add, throwif 9, pushint_4 7";
    assert_eq!(text(&code, code.entry), expected);
}

#[test]
fn a_fork_with_a_short_end_does_not_come_back() {
    // IF:<{ INC }>ELSE<{ DEC }> 5 INT ADD
    let expected = "pushcont_short {inc, pushint_4 5, add}, ifjmp, dec, pushint_4 5, add";
    assert_eq!(written("91a491a5e275a0"), expected);
}

#[test]
fn an_arm_without_code_is_a_return() {
    // IF:<{ 1 INT }>
    assert_eq!(written("9171de"), "ifnotret, pushint_4 1");
}

#[test]
fn a_loop_of_the_machine_stays_one() {
    // UNTIL:<{ DEC DUP 0 LESSINT }>
    let until = "pushcont_short {dec, dup, lessint 0}, until";
    assert_eq!(written("94a520c100e6"), until);
    // WHILE:<{ DUP 0 GTINT }>DO<{ DEC }>
    let while_ = "pushcont_short {dup, gtint 0}, pushcont_short {dec}, while";
    assert_eq!(written("9320c20091a5e8"), while_);
    // REPEAT:<{ INC }>
    assert_eq!(written("91a4e4"), "pushcont_short {inc}, repeat");
}

#[test]
fn a_loop_that_goes_on_while_something_holds_asks_the_opposite() {
    // `until` ends the loop when it holds.
    for (goes_on, ends) in [
        ("less", "geq"),
        ("geq", "less"),
        ("greater", "leq"),
        ("leq", "greater"),
        ("equal", "neq"),
        ("neq", "equal"),
    ] {
        let code = remake(&hand(&format!(
            "fn f0 {{
            b0(v0, v1):
                jump b1(v0)
            b1(v2):
                v3 = inc v2
                v4 = {goes_on} v1, v3
                if v4 then b1(v3) else b2()
            b2():
                return v3
            }}"
        )));
        let written = text(&code, code.entry);
        assert!(written.contains(&format!("{ends}}}, until")), "{written}");
    }
}

#[test]
fn a_loop_that_can_be_left_keeps_the_return_of_the_function() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0):
            jump b1(v0)
        b1(v1):
            v2 = dec v1
            v3 = eqint v2, 5
            if v3 then b2() else b3()
        b2():
            v4 = pushint_4 1
            return v4
        b3():
            v5 = lessint v2, 0
            if v5 then b4() else b1(v2)
        b4():
            v6 = pushint_4 2
            return v6
        }",
    ));
    let written = text(&code, code.entry);
    assert!(written.starts_with("pushctr c0, "), "{written}");
    assert!(written.contains("popctr c0, "), "{written}");
}

#[test]
fn a_handler_is_set_and_put_back() {
    // <{ DIV }> PUSHCONT <{ NIP }> PUSHCONT TRY INC
    let set = "setcontctr c0, pushctr c2, tuck, swap, setcontctr c2, popctr c2";
    let run = "rotrev, div, swap, popctr c2, inc";
    let expected = format!("pushcont_short {{inc, nip}}, pushctr c0, swap, {set}, {run}");
    assert_eq!(written("92a9049131f2ffa4"), expected);
}

#[test]
fn a_handler_in_a_loop_gets_the_values_of_the_turn() {
    // On the machine it gives 3 and 2 for 5: what the third turn has begun with.
    let code = remake(&hand(
        "fn f0 {
        b0(v0):
            v9 = pushint_4 0
            jump b1(v0, v9)
        b1(v1, v8) catch b3(v1, v8):
            v2 = dec v1
            v7 = inc v8
            v3 = eqint v2, 2
            throwif_short v3, 9
            if v2 then b1(v2, v7) else b2()
        b2():
            return v2
        b3(v4, v10, v5, v6):
            return only v4, v10, v6
        }",
    ));
    let written = text(&code, code.entry);
    let turn = written.find("pushcont {").expect("the code of a turn");
    let set = written
        .find("setcontargs 2 -1")
        .expect("two values are given");
    assert!(set > turn && written.ends_with("}, again"), "{written}");
}

#[test]
fn a_handler_is_set_once_for_all_that_it_looks_after() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0, v1):
            jump b1()
        b1() catch b4():
            v2 = div v0, v1
            if v2 then b2() else b3()
        b2() catch b4():
            v3 = div v1, v2
            throwif_short v3, 5
            jump b3()
        b3() catch b4():
            v4 = add v0, v1
            return v4
        b4(v5, v6):
            return only v6
        }",
    ));
    let written = text(&code, code.entry);
    assert_eq!(written.matches("setcontctr c2").count(), 1, "{written}");
}

#[test]
fn a_stack_with_much_that_nobody_needs_is_cleared() {
    // Each block makes fifteen values that only its other way reads.
    let blocks: Vec<String> = (0..30)
        .map(|place| {
            let made: Vec<String> = (1..16)
                .map(|own| format!("v{}", place * 16 + own))
                .collect();
            let (made, flag) = (made.join(", "), place * 16 + 16);
            let params = if place == 0 { "v0" } else { "" };
            format!(
                "b{}({params}):
                {made} = untuple v0, 15
                v{flag} = isnull v0
                if v{flag} then b{}() else b{}()
                b{}():
                return {made}\n",
                place * 2,
                place * 2 + 2,
                place * 2 + 1,
                place * 2 + 1
            )
        })
        .collect();
    let blocks = blocks.concat();
    let draft = hand(&format!("fn f0 {{\n{blocks}b60():\nreturn v0\n}}"));
    assert_eq!(emitted(&draft).err(), None);
}

#[test]
fn a_function_that_must_not_lose_what_the_caller_has_sees_only_its_own() {
    // CONT:<{ DUP CONT:<{ 2DROP }> 1 -1 SETCONTARGS CONT:<{ DUP 5 THROWIF }> SWAP TRY
    // }> 1 -1 CALLXARGS
    let written = written("9c20915bec1f9320f24501f2ffdb01");
    assert!(written.starts_with("pushcont"), "{written}");
    assert!(written.ends_with("}, callxargs 1"), "{written}");
}

#[test]
fn a_method_that_may_empty_the_stack_is_called_with_a_part_of_it() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0):
            v1 = calldict v0, f1
            return v1
        }
        fn f1 = method 5 {
        b0(v0):
            return only v0
        }",
    ));
    let written = text(&code, code.entry);
    let call = "preparedict 5, callxargs_1 2 1";
    assert!(written.ends_with(call), "{written}");
}

#[test]
fn a_function_cannot_both_lose_the_stack_and_keep_it() {
    let draft = hand(
        "fn f0 {
        b0() catch b1():
            return only
        b1(v0, v1):
            return
        }",
    );
    let function = FunctionId(0);
    assert_eq!(emitted(&draft), Err(Error::WrongReturn { function }));
}

#[test]
fn a_handler_may_hold_more_values_than_fit_into_a_short_command() {
    let values: Vec<String> = (0..20).map(|number| format!("v{number}")).collect();
    let values = values.join(", ");
    let code = remake(&hand(&format!(
        "fn f0 {{
        b0({values}):
            jump b1()
        b1() catch b2():
            throw 5
        b2(v50, v51):
            return only {values}
        }}"
    )));
    let written = text(&code, code.entry);
    let push = "pushint_8 20, pushint_4 -1, setcontvarargs";
    assert!(written.contains(push), "{written}");
}

#[test]
fn one_handler_of_two_forks_runs_once() {
    // DUP IF:<{ CONT:<{ 2DROP 7 INT }> CONT:<{ 5 THROW }> TRY }>
    // ELSE<{ CONT:<{ 2DROP 7 INT }> CONT:<{ 6 THROW }> TRY }>
    let hex = "2098925b7792f205f2ff98925b7792f206f2ffe2";
    let module = program(hex);
    assert_eq!(print(&lift(&remake(&module))), print(&module));
}

#[test]
fn a_loop_goes_on_after_a_caught_error() {
    // c2 SAVE SAMEALTSAVE 0 INT WHILE:<{ DUP 4 LESSINT }>DO<{ DUP
    // CONT:<{ 2DROP }> 1 -1 SETCONTARGS CONT:<{ DUP 5 THROWIF }> SWAP TRY INC }>
    let again = lift(&remake(&program(
        "eda2edfb709320c1049d20915bec1f9320f24501f2ffa4e8",
    )));
    let mut blocks = again.functions.iter().flat_map(|function| &function.blocks);
    assert!(blocks.all(|block| !matches!(block.exit, Exit::Unknown { .. })));
}

#[test]
fn code_that_is_a_value_is_run_and_the_rest_goes_on() {
    // INC SWAP BLESS EXECUTE ADD
    let written = written("a401ed1ed8a0");
    let expected = "inc, swap, bless, execute, pushcont_short {add}, jmpx";
    assert_eq!(written, expected);
}

#[test]
fn loops_say_the_same_when_they_are_lifted_again() {
    for hex in [
        // WHILE:<{ DUP 0 GTINT }>DO<{ DEC }>
        "9320c20091a5e8",
        // UNTIL:<{ DEC DUP 0 LESSINT }>
        "94a520c100e6",
        // <{ SAMEALTSAVE AGAIN:<{ DEC DUP 0 LESSINT IFRETALT }> }> PUSHCONT EXECUTE INC
        "9aedfb96a520c100e308ead8a4",
    ] {
        let module = program(hex);
        assert_eq!(print(&lift(&remake(&module))), print(&module), "{hex}");
    }
}

#[test]
fn a_loop_with_two_ways_in_gets_a_chooser() {
    // b0 leads into the circle of b1 and b2 at both of them.
    let draft = hand(
        "fn f0 {
        b0(v0, v1):
            if v1 then b1(v0) else b2(v0)
        b1(v2):
            if v2 then b2(v2) else b3(v2)
        b2(v3):
            if v3 then b1(v3) else b3(v3)
        b3(v4):
            return v4
        }",
    );
    let again = lift(&remake(&draft));
    let mut blocks = again.functions[0].blocks.iter();
    assert!(blocks.all(|block| !matches!(block.exit, Exit::Unknown { .. })));
}

#[test]
fn a_module_that_is_not_known_whole_is_refused() {
    let partial = hand("fn f0 {\nb0():\nreturn\n}\nunknown methods");
    assert_eq!(emitted(&partial), Err(Error::MissingMethods));
    let unknown = hand("fn f0 {\nb0():\nunknown jump\n}");
    let error = Error::UnknownCode {
        function: FunctionId(0),
        block: BlockId(0),
    };
    assert_eq!(emitted(&unknown), Err(error));
}

#[test]
fn a_call_needs_a_method_number() {
    let draft = hand("fn f0 {\nb0():\ncalldict f0\nreturn\n}");
    let function = FunctionId(0);
    assert_eq!(emitted(&draft), Err(Error::WrongCall { function }));
}

/// A contract whose entry calls the method with the number.
fn calling(number: i32) -> Draft {
    hand(&format!(
        "fn f0 {{
        b0():
            calldict f1
            return
        }}
        fn f1 = method {number} {{
        b0():
            return
        }}"
    ))
}

/// A contract whose entry calls a function by its code, once or more often.
fn calling_by_code(calls: usize, body: &str) -> Draft {
    let calls: Vec<String> = (0..calls)
        .map(|place| format!("v{} = callref v{place}, f1", place + 1))
        .collect();
    let last = calls.len();
    let calls = calls.join("\n");
    hand(&format!(
        "fn f0 {{\nb0(v0):\n{calls}\nreturn v{last}\n}}\nfn f1 {{\n{body}\n}}"
    ))
}

fn entry_of(draft: &Draft) -> String {
    let code = remake(draft);
    text(&code, code.entry)
}

/// The body of a function that adds 100 so many times.
fn adding(times: usize) -> (String, String) {
    let steps: Vec<String> = (0..times)
        .map(|place| format!("v{} = addint v{place}, 100", place + 1))
        .collect();
    let body = format!("b0(v0):\n{}\nreturn v{times}", steps.join("\n"));
    (body, vec!["addint 100"; times].join(", "))
}

#[test]
fn a_function_called_by_its_code_stands_in_its_place() {
    let body = "b0(v0):\nv1 = inc v0\nreturn v1";
    assert_eq!(entry_of(&calling_by_code(2, body)), "inc, inc");
}

#[test]
fn a_function_that_returns_early_is_still_called() {
    let body = "b0(v0):\nif v0 then b1() else b2()
        b1():\nv1 = pushint_4 1\nreturn v1
        b2():\nv2 = pushint_4 2\nthrowif v2, 9\nv3 = pushint_4 3\nreturn v3";
    let written = entry_of(&calling_by_code(1, body));
    assert!(written.starts_with("pushcont_short {"), "{written}");
    assert!(written.ends_with("}, execute"), "{written}");
}

#[test]
fn code_cannot_lie_in_itself() {
    for own in ["callref f1", "callref f2"] {
        let draft = hand(&format!(
            "fn f0 {{\nb0():\ncallref f1\nreturn\n}}
            fn f1 {{\nb0():\n{own}\nreturn\n}}
            fn f2 {{\nb0():\ncallref f1\nreturn\n}}"
        ));
        let code = emitted(&draft).expect("only the cells tell");
        let error = assemble(&code).expect_err("a cell cannot hold itself");
        let is_endless = matches!(error, ltvm_asm::Error::EndlessCode { .. });
        assert!(is_endless, "{own}: {error}");
    }
}

#[test]
fn a_long_function_lies_in_a_cell_if_it_is_called_twice() {
    let (body, added) = adding(20);
    assert_eq!(entry_of(&calling_by_code(1, &body)), added);
    let expected = format!("callref {{{added}}}, callref {{{added}}}");
    assert_eq!(entry_of(&calling_by_code(2, &body)), expected);
}

#[test]
fn the_table_leads_to_the_cell_of_a_long_function_that_is_called() {
    for (times, is_shared) in [(15, false), (40, true)] {
        let (body, added) = adding(times);
        let mut draft = calling_by_code(1, &body);
        draft.functions[1].method = Some(MethodId(5));
        let code = emitted(&draft).expect("the module can be written");
        let call = format!("callref {{{added}}}");
        let expected = if is_shared { call } else { added };
        assert_eq!(text(&code, code.entry), expected);
        let Methods::Found { methods, .. } = &code.methods else {
            panic!("there is a method");
        };
        let own = &code.bodies[methods[0].body.0];
        assert_eq!(own.commands.is_empty(), is_shared, "{own:?}");
    }
}

#[test]
fn code_that_reads_c3_gets_the_entry_if_there_are_no_methods() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0):
            v1 = inc v0
            v2 = pushctr c3
            return v1, v2
        }",
    ));
    assert_eq!(text(&code, code.entry), "inc, pushctr c3");
}

#[test]
fn a_new_value_takes_the_place_of_one_that_nobody_needs() {
    let code = remake(&hand(
        "fn f0 {
        b0(v0, v1, v2, v3, v4, v5):
            if v5 then b1() else b2(v1)
        b1():
            v6 = ctos v0
            v7, v9 = ldu v6, 8
            jump b2(v7)
        b2(v8):
            v10 = add v2, v8
            v11 = add v3, v10
            v12 = add v4, v11
            return v12
        }",
    ));
    let unchanged = "pop s4, xchg_0i s2, add, add, add";
    let changed = "xchg_0i s4, ctos, ldu 8, drop, pop s3, xchg_0i s2, add, add, add";
    let expected = format!("pushcont_short {{{unchanged}}}, ifnotjmp, {changed}");
    assert_eq!(text(&code, code.entry), expected);
}

/// A loop where one arm does much work and ends so.
fn loop_with_an_arm(end: &str) -> String {
    let steps: Vec<String> = (0..20)
        .map(|place| format!("v{} = addint v{}, 100", place + 21, place + 20))
        .collect();
    let steps = steps.join("\n");
    let code = remake(&hand(&format!(
        "fn f0 {{
        b0(v0):
            jump b1(v0)
        b1(v1):
            v2 = dec v1
            v3 = lessint v2, 9
            if v3 then b2() else b4(v2)
        b2():
            v20 = inc v2
            {steps}
            {end}
        b3():
            return
        b4(v5):
            v6 = add v5, v5
            if v6 then b1(v6) else b3()
        }}"
    )));
    text(&code, code.entry)
}

#[test]
fn a_long_arm_that_can_end_the_loop_lies_in_a_cell() {
    let rare = loop_with_an_arm("if v40 then b3() else b4(v40)");
    assert!(rare.contains("ifjmpref {"), "{rare}");
    let common = loop_with_an_arm("jump b4(v40)");
    assert!(!common.contains("ref"), "{common}");
}

#[test]
fn an_entry_with_code_of_its_own_lets_methods_be_called() {
    let code = remake(&calling(5));
    let dispatcher = "pushcont {dictpushconst methods 19, dictigetjmpz}, popctr c3";
    let expected = format!("{dispatcher}, calldict 5");
    assert_eq!(text(&code, code.entry), expected);
}

#[test]
fn a_call_by_any_number_is_written() {
    for (number, call) in [
        (0xFF, "calldict 255"),
        (0x100, "calldict_long 256"),
        (0x3FFF, "calldict_long 16383"),
        (0x4000, "pushint_16 16384, pushctr c3, execute"),
        (70000, "pushint_long 70000, pushctr c3, execute"),
        (-2, "pushint_4 -2, pushctr c3, execute"),
        (-129, "pushint_16 -129, pushctr c3, execute"),
    ] {
        let code = remake(&calling(number));
        let written = text(&code, code.entry);
        assert!(
            written.ends_with(&format!("popctr c3, {call}")),
            "{written}"
        );
    }
}

#[test]
fn a_method_number_fits_into_a_key() {
    for number in [1 << 18, -(1 << 18) - 1] {
        let methods = [(1, 7), (2, number)].map(|(place, number)| {
            format!("fn f{place} = method {number} {{\nb0():\nreturn\n}}\n")
        });
        let entry = "fn f0 {\nb0():\nreturn\n}\n";
        let draft = hand(&format!("{entry}{}", methods.concat()));
        let function = FunctionId(2);
        assert_eq!(emitted(&draft), Err(Error::WrongMethod { function }));
    }
}

#[test]
fn more_values_than_can_be_reached_are_refused() {
    let pushes = (1..300).map(|number| format!("v{number} = pushint_4 1\n"));
    let pushes: String = pushes.collect();
    let all: Vec<String> = (0..300).rev().map(|number| format!("v{number}")).collect();
    let all = all.join(", ");
    let draft = hand(&format!("fn f0 {{\nb0(v0):\n{pushes}return {all}\n}}"));
    let function = FunctionId(0);
    assert_eq!(emitted(&draft), Err(Error::StackTooDeep { function }));
}

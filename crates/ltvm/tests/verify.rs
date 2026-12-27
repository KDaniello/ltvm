//! Each rule is broken once in a draft that is right, and nothing else is found.

use ltvm::{
    Bits, Block, BlockId, Cell, CellId, Coverage, Data, Draft, ErrorCode, Exit, ExitCode, Fault,
    Flow, Function, FunctionId, Immediate, Inst, InstId, Kind, MethodId, Op, Place, Reason,
    Register, Rule, Spot, Target, Value,
};
use ltvm_asm::{arithmetic, cell, control, crypto, stack, tuple};

/// Numbers that look random. The same start gives the same numbers.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(11);
        usize::try_from(self.0 >> 33).expect("31 bits are few") % sides
    }

    /// Empty blocks that lead to each other in some way.
    fn blocks(&mut self) -> Vec<Block> {
        let count = 1 + self.next(7);
        let mut blocks = Vec::new();
        for _ in 0..count {
            let [yes, no, caught] = [(); 3].map(|()| to(self.next(count), &[]));
            let condition = Value(0);
            let exit = match self.next(3) {
                0 => Exit::Return(vec![]),
                1 => Exit::Jump(yes),
                _ => Exit::Branch { condition, yes, no },
            };
            let mut block = block(&[], vec![], exit);
            block.handler = (self.next(3) == 0).then_some(caught);
            blocks.push(block);
        }
        blocks
    }
}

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

fn to(block: usize, args: &[u32]) -> Target {
    Target {
        block: BlockId(block),
        args: values(args),
    }
}

fn number(number: i64) -> Immediate {
    Immediate::Number(number.into())
}

fn throw(code: u16) -> Exit {
    let code = ErrorCode::Known(ExitCode(code));
    Exit::Throw { code, arg: None }
}

fn cell(byte: u8, refs: &[usize]) -> Cell {
    Cell {
        kind: Kind::Ordinary,
        data: Data {
            bits: Bits::new(vec![byte], 8).expect("a byte has 8 bits"),
            refs: refs.iter().copied().map(CellId).collect(),
        },
    }
}

/// ```text
/// cell0 = x{01}
/// cell1 = x{02} cell0
///
/// fn f0 {
/// b0(v0, v1) catch b3(v0):
///     v2 = pushint_4 5
///     v3, v4 = calldict v0, v2, f1
///     v5 = pushref cell1
///     if v3 then b1() else b2(v4)
/// b1():
///     return v5
/// b2(v6):
///     v7 = inc v6
///     return v7
/// b3(v8, v9, v10):
///     calldict f2
///     unreachable
/// }
///
/// fn f1 = method 5 {
/// b0(v0, v1):
///     return v1, v0
/// }
///
/// fn f2 = method 6 {
/// b0():
///     throw 7
/// }
/// ```
fn right() -> Draft {
    let mut start = block(
        &[0, 1],
        vec![
            inst(arithmetic::PUSHINT_4, &[], &[2], &[number(5)]),
            inst(control::CALLDICT, &[0, 2], &[3, 4], &[call(1)]),
            inst(cell::PUSHREF, &[], &[5], &[Immediate::Cell(CellId(1))]),
        ],
        Exit::Branch {
            condition: Value(3),
            yes: to(1, &[]),
            no: to(2, &[4]),
        },
    );
    start.handler = Some(to(3, &[0]));
    let blocks = vec![
        start,
        block(&[], vec![], Exit::Return(values(&[5]))),
        block(
            &[6],
            vec![inst(arithmetic::INC, &[6], &[7], &[])],
            Exit::Return(values(&[7])),
        ),
        block(
            &[8, 9, 10],
            vec![inst(control::CALLDICT, &[], &[], &[call(2)])],
            Exit::Unreachable,
        ),
    ];
    let swap = block(&[0, 1], vec![], Exit::Return(values(&[1, 0])));
    Draft {
        functions: vec![
            function(None, blocks),
            function(Some(5), vec![swap]),
            function(Some(6), vec![block(&[], vec![], throw(7))]),
        ],
        cells: vec![cell(1, &[]), cell(2, &[0])],
        coverage: Coverage::Full,
    }
}

fn function(method: Option<i32>, blocks: Vec<Block>) -> Function {
    Function {
        method: method.map(MethodId),
        blocks,
    }
}

fn call(function: usize) -> Immediate {
    Immediate::Function(FunctionId(function))
}

fn faults(draft: Draft) -> Vec<Fault> {
    draft.verify().map_or_else(|error| error.faults, |_| vec![])
}

/// What is found if the draft is right but for this change.
fn after(change: impl Fn(&mut Draft)) -> Vec<Fault> {
    let mut draft = right();
    change(&mut draft);
    assert_ne!(draft, right(), "something must change");
    faults(draft)
}

fn at(function: usize, block: usize, spot: Spot) -> Place {
    Place::Block(FunctionId(function), BlockId(block), spot)
}

fn at_inst(block: usize, inst: usize) -> Place {
    at(0, block, Spot::Inst(InstId(inst)))
}

fn one(place: Place, rule: Rule) -> Vec<Fault> {
    vec![Fault { place, rule }]
}

/// The faults of a function that is the only one.
fn alone(blocks: Vec<Block>) -> Vec<Fault> {
    faults(Draft {
        functions: vec![function(None, blocks)],
        cells: vec![],
        coverage: Coverage::Full,
    })
}

#[test]
fn a_right_draft_becomes_a_module_and_comes_back_unchanged() {
    let module = right().verify().expect("nothing is wrong");
    assert_eq!(module.draft(), &right());
    assert_eq!(module.into_draft(), right());
}

#[test]
fn a_rejected_draft_comes_back_whole() {
    let mut draft = right();
    draft.functions.clear();
    let rejected = draft.clone().verify().expect_err("there is no entry");
    assert_eq!(rejected.draft, draft);
}

#[test]
fn a_module_starts_with_a_function_that_has_a_block() {
    let found = after(|draft| draft.functions.clear());
    assert_eq!(found, one(Place::Module, Rule::NoEntry));
    let found = after(|draft| draft.functions.push(function(None, vec![])));
    assert_eq!(found, one(Place::Function(FunctionId(3)), Rule::NoBlocks));
}

#[test]
fn a_method_number_is_one_of_a_kind() {
    let found = after(|draft| draft.functions[2].method = Some(MethodId(5)));
    let rule = Rule::SameMethod(FunctionId(1));
    assert_eq!(found, one(Place::Function(FunctionId(2)), rule));
}

#[test]
fn what_is_named_must_be_there() {
    let found = after(|draft| draft.functions[0].blocks[0].body[1].immediates = vec![call(3)]);
    let rule = Rule::NoSuchFunction(FunctionId(3));
    assert_eq!(found, one(at_inst(0, 1), rule));

    let found = after(|draft| {
        draft.functions[0].blocks[1].exit = Exit::Run {
            code: Value(5),
            values: vec![],
            then: Some(FunctionId(9)),
        };
    });
    let rule = Rule::NoSuchFunction(FunctionId(9));
    assert_eq!(found, one(at(0, 1, Spot::Exit), rule));

    let found = after(|draft| draft.functions[0].blocks[1].exit = Exit::Jump(to(4, &[])));
    let rule = Rule::NoSuchBlock(BlockId(4));
    assert_eq!(found, one(at(0, 1, Spot::Exit), rule));

    let found = after(|draft| {
        draft.functions[0].blocks[0].body[2].immediates = vec![Immediate::Cell(CellId(2))];
    });
    let rule = Rule::NoSuchCell(CellId(2));
    assert_eq!(found, one(at_inst(0, 2), rule));

    let found = after(|draft| draft.cells[0].data.refs = vec![CellId(7)]);
    let rule = Rule::NoSuchCell(CellId(7));
    assert_eq!(found, one(Place::Cell(CellId(0)), rule));
}

#[test]
fn cells_are_such_as_can_be_made() {
    let found = after(|draft| draft.cells[1].data.refs = vec![CellId(1)]);
    let place = Place::Cell(CellId(1));
    assert_eq!(found, one(place, Rule::EndlessCell));

    let found = after(|draft| draft.cells[1].data.refs = vec![CellId(0); 5]);
    let error = ltvm_cell::Error::TooManyRefs { cell: 1 };
    assert_eq!(found, one(place, Rule::WrongCell(error)));

    let found = after(|draft| {
        draft.cells[1].data.bits = Bits::new(vec![0; 128], 1024).expect("1024 bits");
    });
    let error = ltvm_cell::Error::TooManyBits { cell: 1 };
    assert_eq!(found, one(place, Rule::WrongCell(error)));

    let found = after(|draft| draft.cells[1].kind = Kind::Library);
    let error = ltvm_cell::Error::WrongExotic { cell: 1 };
    assert_eq!(found, one(place, Rule::WrongCell(error)));
}

#[test]
fn a_value_is_made_once_and_leaves_room_for_new_names() {
    let found = after(|draft| draft.functions[0].blocks[3].params[2] = Value(9));
    let rule = Rule::MadeTwice(Value(9));
    assert_eq!(found, one(at(0, 3, Spot::Params), rule));

    let great = Value(u32::MAX);
    let found = after(|draft| draft.functions[0].blocks[3].params[2] = great);
    assert_eq!(found, one(at(0, 3, Spot::Params), Rule::TooGreat(great)));
}

#[test]
fn a_value_is_read_only_where_it_is_known() {
    let read = |block: usize, value: u32| {
        after(move |draft| {
            draft.functions[0].blocks[block].exit = Exit::Return(values(&[value]));
        })
    };
    let missing = Rule::NeverMade(Value(99));
    assert_eq!(read(2, 99), one(at(0, 2, Spot::Exit), missing));
    // v7 is made in b2, and b1 is not after it.
    let elsewhere = Rule::MadeElsewhere(Value(7));
    assert_eq!(read(1, 7), one(at(0, 1, Spot::Exit), elsewhere));
    // v2 is made in b0, which every way goes through.
    assert_eq!(read(2, 2), []);

    let found = after(|draft| draft.functions[0].blocks[0].body[1].args[1] = Value(5));
    let rule = Rule::MadeElsewhere(Value(5));
    assert_eq!(found, one(at_inst(0, 1), rule), "v5 is made later");
}

#[test]
fn a_handler_does_not_know_what_its_block_has_made() {
    let found = after(|draft| draft.functions[0].blocks[0].handler = Some(to(3, &[2])));
    let rule = Rule::MadeElsewhere(Value(2));
    assert_eq!(found, one(at(0, 0, Spot::Handler), rule));

    // The same if the handler reads it itself.
    let found = after(|draft| {
        draft.functions[0].blocks[3] = block(&[8, 9, 10], vec![], Exit::Return(values(&[2])));
    });
    assert_eq!(found, one(at(0, 3, Spot::Exit), rule));

    // The parameters of the block were there before the error.
    let found = after(|draft| {
        draft.functions[0].blocks[3] = block(&[8, 9, 10], vec![], Exit::Return(values(&[1])));
    });
    assert_eq!(found, []);
}

#[test]
fn a_block_gets_as_many_values_as_it_has_parameters() {
    let wrong = |block, wants, gets| Rule::WrongParams {
        block: BlockId(block),
        wants,
        gets,
    };
    let found = after(|draft| {
        draft.functions[0].blocks[0].exit = Exit::Jump(to(2, &[]));
    });
    assert_eq!(found[0], one(at(0, 0, Spot::Exit), wrong(2, 1, 0))[0]);

    let found = after(|draft| draft.functions[0].blocks[0].handler = Some(to(3, &[])));
    let rule = wrong(3, 3, 2);
    assert_eq!(found, one(at(0, 0, Spot::Handler), rule));
}

#[test]
fn a_repeat_gives_its_turn_the_count_that_is_left() {
    // The first parameter of the turn is the count that is left.
    let turn = |params: &[u32]| {
        let exit = |count| Exit::Repeat {
            count: Value(count),
            again: to(1, &[]),
            after: to(2, &[]),
        };
        alone(vec![
            block(&[0], vec![], exit(0)),
            block(params, vec![], exit(0)),
            block(&[], vec![], Exit::Return(vec![])),
        ])
    };
    assert_eq!(turn(&[1]), []);
    assert_eq!(turn(&[]).len(), 2);
}

#[test]
fn an_instruction_with_two_outcomes_gives_each_way_its_own_values() {
    // `lduq` gives a number and a slice, or the slice alone.
    let load = |yes: &[u32], no: &[u32], results: &[u32]| {
        alone(vec![
            block(
                &[0],
                vec![],
                Exit::Either {
                    inst: inst(cell::LDUQ, &[0], results, &[number(8)]),
                    yes: to(1, &[]),
                    no: to(2, &[]),
                },
            ),
            block(yes, vec![], Exit::Return(vec![])),
            block(no, vec![], Exit::Return(vec![])),
        ])
    };
    assert_eq!(load(&[1, 2], &[3], &[]), []);
    let rule = |block, wants, gets| Rule::WrongParams {
        block: BlockId(block),
        wants,
        gets,
    };
    let place = at(0, 0, Spot::Exit);
    assert_eq!(load(&[1], &[3], &[]), one(place, rule(1, 1, 2)));
    assert_eq!(load(&[1, 2], &[], &[]), one(place, rule(2, 0, 1)));
    let op = cell::LDUQ;
    let rule = Rule::WrongResults {
        op,
        gives: 0,
        named: 1,
    };
    assert_eq!(load(&[1, 2], &[3], &[4]), one(place, rule));
}

#[test]
fn an_instruction_takes_and_gives_what_its_row_tells() {
    let op = arithmetic::INC;
    let found = after(|draft| draft.functions[0].blocks[2].body[0].args = values(&[6, 6]));
    let rule = Rule::WrongArgs {
        op,
        wants: 1,
        gets: 2,
    };
    assert_eq!(found, one(at_inst(2, 0), rule));

    let found = after(|draft| draft.functions[0].blocks[2].body[0].results.push(Value(70)));
    let rule = Rule::WrongResults {
        op,
        gives: 1,
        named: 2,
    };
    assert_eq!(found, one(at_inst(2, 0), rule));

    // Here the constant tells how many: `tuple 2`.
    let op = tuple::TUPLE;
    let pack = |args: &[u32]| {
        let body = vec![inst(op, args, &[3], &[number(2)])];
        alone(vec![block(&[0, 1, 2], body, Exit::Return(vec![]))])
    };
    assert_eq!(pack(&[0, 1]), []);
    let rule = Rule::WrongArgs {
        op,
        wants: 2,
        gets: 3,
    };
    assert_eq!(pack(&[0, 1, 2]), one(at_inst(0, 0), rule));
}

#[test]
fn a_constant_is_of_the_right_kind_and_size() {
    let op = arithmetic::PUSHINT_4;
    let wrong = |index| one(at_inst(0, 0), Rule::WrongImmediate { op, index });
    for (immediates, index) in [
        (vec![number(11)], 0),
        (vec![Immediate::Register(Register(4))], 0),
        (vec![call(1)], 0),
        (vec![], 0),
        (vec![number(1), number(1)], 1),
    ] {
        let found = after(|draft| {
            draft.functions[0].blocks[0].body[0].immediates = immediates.clone();
        });
        assert_eq!(found, wrong(index), "{immediates:?}");
    }
    let found = after(|draft| draft.functions[2].blocks[0].exit = throw(2048));
    let rule = Rule::WrongCode(ExitCode(2048));
    assert_eq!(found, one(at(2, 0, Spot::Exit), rule));
    assert_eq!(
        after(|draft| draft.functions[2].blocks[0].exit = throw(2047)),
        []
    );
}

#[test]
fn only_what_makes_values_stands_in_a_block() {
    for op in [
        stack::SWAP,
        cell::LDUQ,
        control::IFELSE,
        control::THROW,
        control::JMPX,
        control::RUNVMX,
    ] {
        let found = after(|draft| draft.functions[0].blocks[2].body[0].op = op);
        let rule = Rule::Misplaced(op);
        assert_eq!(found, one(at_inst(2, 0), rule), "{}", op.name());
    }
    // An exit with two ways needs an instruction with two outcomes.
    let exit = Exit::Either {
        inst: inst(arithmetic::INC, &[0], &[], &[]),
        yes: to(1, &[]),
        no: to(1, &[]),
    };
    let found = alone(vec![
        block(&[0], vec![], exit),
        block(&[], vec![], Exit::Return(vec![])),
    ]);
    let rule = Rule::Misplaced(arithmetic::INC);
    assert_eq!(found, one(at(0, 0, Spot::Exit), rule));
}

#[test]
fn registers_and_code_are_read_and_written_in_a_block() {
    let c4 = [Immediate::Register(Register(4))];
    let body = vec![
        inst(control::PUSHCTR, &[], &[0], &c4),
        inst(control::POPCTR, &[0], &[], &c4),
        inst(cell::PUSHCONT, &[], &[1], &[call(0)]),
    ];
    let found = alone(vec![block(&[], body, Exit::Return(values(&[1])))]);
    assert_eq!(found, []);
}

#[test]
fn returns_and_the_handler_are_told_by_blocks_and_not_by_registers() {
    for register in [0, 1, 2, 3, 4, 5, 7].map(Register) {
        let immediate = [Immediate::Register(register)];
        let body = vec![
            inst(control::PUSHCTR, &[], &[0], &immediate),
            inst(control::POPCTR, &[0], &[], &immediate),
        ];
        let found = alone(vec![block(&[], body, Exit::Return(vec![]))]);
        let rule = Rule::HiddenRegister(register);
        let both = [at_inst(0, 0), at_inst(0, 1)].map(|place| Fault { place, rule });
        let expected = if register.0 < 3 { &both[..] } else { &[] };
        assert_eq!(found, expected, "{register:?}");
    }
}

#[test]
fn a_count_on_the_stack_is_a_number_that_is_known() {
    let hash = |count: i64, args: &[u32]| {
        let body = vec![
            inst(arithmetic::PUSHINT_4, &[], &[2], &[number(count)]),
            inst(crypto::HASHEXT, args, &[3], &[number(0)]),
        ];
        alone(vec![block(&[0, 1], body, Exit::Return(values(&[3])))])
    };
    assert_eq!(hash(2, &[0, 1, 2]), []);
    let wrong = one(at_inst(0, 1), Rule::UnknownCount(crypto::HASHEXT));
    assert_eq!(hash(1, &[0, 1, 2]), wrong, "another number");
    assert_eq!(hash(2, &[2, 0, 1]), wrong, "nobody knows v1");
    assert_eq!(hash(-1, &[2]), wrong);
}

#[test]
fn a_call_fits_the_function_it_names() {
    let mut by_code = right();
    by_code.functions[0].blocks[0].body[1].op = control::CALLREF;
    assert!(by_code.verify().is_ok());

    for op in [control::CALLDICT, control::CALLREF] {
        let after = |change: fn(&mut Draft)| {
            after(|draft| {
                draft.functions[0].blocks[0].body[1].op = op;
                change(draft);
            })
        };
        let found = after(|draft| draft.functions[1].blocks[0].params.push(Value(2)));
        let rule = Rule::WrongArgs {
            op,
            wants: 3,
            gets: 2,
        };
        assert_eq!(found, one(at_inst(0, 1), rule));

        let found = after(|draft| {
            draft.functions[1].blocks[0].exit = Exit::Return(values(&[1, 0, 0]));
        });
        let rule = Rule::WrongResults {
            op,
            gives: 3,
            named: 2,
        };
        assert_eq!(found, one(at_inst(0, 1), rule));

        let found = after(|draft| {
            draft.functions[1].blocks[0].exit = Exit::ReturnAlt(values(&[1, 0]));
        });
        let rule = Rule::NotCallable(FunctionId(1));
        assert_eq!(found, one(at_inst(0, 1), rule));

        let found =
            after(|draft| draft.functions[0].blocks[0].body[1].immediates = vec![number(5)]);
        let rule = Rule::WrongImmediate { op, index: 0 };
        assert_eq!(found, one(at_inst(0, 1), rule));
    }
}

#[test]
fn the_end_is_out_of_reach_only_after_a_call_that_never_comes_back() {
    let place = at(0, 3, Spot::Exit);
    let found = after(|draft| draft.functions[2].blocks[0].exit = Exit::Return(vec![]));
    assert_eq!(found, one(place, Rule::ComesBack));
    let found = after(|draft| draft.functions[0].blocks[3].body.clear());
    assert_eq!(found, one(place, Rule::ComesBack));
}

#[test]
fn what_is_not_understood_is_not_wrong() {
    let found = after(|draft| {
        draft.coverage = Coverage::Partial;
        draft.functions[0].blocks[2].exit = Exit::Unknown {
            reason: Reason::UnknownJump,
            values: values(&[7]),
        };
    });
    assert_eq!(found, []);
}

#[test]
fn a_block_that_nothing_leads_to_is_not_wrong() {
    // What v7 is there nobody can tell, but v99 is made nowhere.
    let lost = |value| {
        after(move |draft| {
            let blocks = &mut draft.functions[0].blocks;
            blocks.push(block(&[], vec![], Exit::Return(values(&[value]))));
        })
    };
    assert_eq!(lost(7), []);
    let rule = Rule::NeverMade(Value(99));
    assert_eq!(lost(99), one(at(0, 4, Spot::Exit), rule));
}

#[test]
fn all_faults_are_told_in_the_order_of_the_text() {
    let mut draft = right();
    draft.functions[2].blocks[0].exit = throw(5000);
    draft.functions[0].blocks[2].body[0].args = vec![];
    draft.functions[0].blocks[0].handler = Some(to(9, &[0]));
    draft.cells[1].data.refs = vec![CellId(1)];
    let rejected = draft.verify().expect_err("much is wrong");
    let text = "\
cell1: the cell leads to itself or to one that does
f0 b0, handler: there is no block b9
f0 b2, instruction 0: inc takes values: 1, gets: 0
f2 b0, exit: no instruction throws 5000";
    assert_eq!(rejected.to_string(), text);
}

/// Two ways of telling where a value is known must agree. The slow one closes a
/// point and looks whether the block is still reached.
#[test]
fn what_every_way_goes_through_is_what_cannot_be_gone_around() {
    let mut dice = Dice(1);
    for _ in 0..2000 {
        let blocks = dice.blocks();
        let flow = Flow::new(&blocks);
        let all = || (0..blocks.len()).map(BlockId);
        for block in all() {
            let is_reached = reached(&blocks, None).contains(&block);
            assert_eq!(flow.is_reached(block), is_reached);
            assert_eq!(flow.order().contains(&block), is_reached);
            for first in all() {
                let is_sure = |is_end| {
                    is_reached && !reached(&blocks, Some((first, is_end))).contains(&block)
                };
                let place = format!("{blocks:?} {first:?} {block:?}");
                assert_eq!(flow.dominates(first, block), is_sure(false), "{place}");
                assert_eq!(flow.passes(first, block), is_sure(true), "{place}");
            }
        }
    }
}

/// The blocks that start if no run may pass the start or the end of one.
fn reached(blocks: &[Block], closed: Option<(BlockId, bool)>) -> Vec<BlockId> {
    let mut found = vec![];
    let mut left = vec![BlockId(0)];
    while let Some(id) = left.pop() {
        if found.contains(&id) || closed == Some((id, false)) {
            continue;
        }
        found.push(id);
        let block = blocks.get(id.0).expect("the blocks lead to each other");
        left.extend(block.handler.iter().map(|target| target.block));
        if closed == Some((id, true)) {
            continue;
        }
        if let Exit::Jump(target) = &block.exit {
            left.push(target.block);
        }
        if let Exit::Branch { yes, no, .. } = &block.exit {
            left.extend([yes.block, no.block]);
        }
    }
    found
}

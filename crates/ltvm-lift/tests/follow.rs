//! The way of a run over the IR.
//!
//! Every run here is one of the official machine. It was asked to log the place
//! of each command, and the program stands above in the language of the TON
//! assembler. The number is the first bit of a command in its cell.

use std::{fs, path::PathBuf};

use ltvm::{BlockId, FunctionId, InstId, Module, Place, Spot, print};
use ltvm_asm::{Origin, disassemble, disassemble_with_origins};
use ltvm_cell::{Hash, Tree, read};
use ltvm_lift::{Map, RouteEnd, Step, lift, lift_with_map};

// IF:<{ INC }>ELSE<{ DEC }> 5 INT ADD
const FORK: &str = "b5ee9c7241010101000900000e91a491a5e275a0d2b2315c";
// NEWC 5 INT NEWDICT 8 INT DICTUSETB  8 INT DICTUGET  100 THROWIFNOT SBITS
const FIND: &str = "b5ee9c7241010101001000001cc8756d78f44378f40ef2e064d7493f0197b6";
// The same search, and then  NULLSWAPIFNOT NIP ISNULL
const DROPPED: &str = "b5ee9c7241010101000f00001ac8756d78f44378f40e6fa1316e8b4ca262";
// The same search, and then  NULLSWAPIFNOT DROP SBITS INC
const UNSEEN: &str = "b5ee9c7241010101001100001ec8756d78f44378f40e6fa130d749a424ab42d6";
// <{ 100 THROWIF 1 INT }>CONT <{ NIP }>CONT TRY INC
const THROWN: &str = "b5ee9c7241010101000c00001494f2d064719131f2ffa4bb7e6825";
// main: 9 INT b CALLDICT INC     b: SUB
const CALL: &str =
    "b5ee9c7241010401001d000114ff00f4a413f4bcf2c80b010202d2020300091e7c0069200003286057cb459f";
// main: <{ b CALLDICT INC }>CONT <{ NIP }>CONT TRY DEC     b: DUP DEC SWAP 101 THROWIF
const CAUGHT: &str = "b5ee9c72410104010027000114ff00f4a413f4bcf2c80b010202d20203001324fc0069244c7cbfe960000d0829407cb419604b52083c";
// DROP <b x{a4} s, b> <s PUSHSLICE BLESS 5 INT SWAP EXECUTE DEC
const VALUE: &str = "b5ee9c7241010101000c000014308b1a48ed1e7501d8a531051d55";

// main: <{ INC }>c CALLREF MUL <{ INC }>c CALLREF
const SHARED: &str =
    "b5ee9c7241010301001a000114ff00f4a413f4bcf2c80b01020cd3db3ca8db3c02020002a44320bc12";
// main: <{ s CALLREF s CALLREF }>CONT <{ NIP }>CONT TRY DEC     s: DUP 101 THROWIF
const SHARED_THROWS: &str = "b5ee9c72410103010023000114ff00f4a413f4bcf2c80b010218d38f04db3cdb3c9131f2ffa50202000820f2d0657598b840";

/// A step in the first cell, in another one, or an error.
enum Told {
    Bit(usize),
    In(usize, usize),
    Error,
}

use Told::{Bit, Error, In};

struct Program {
    module: Module,
    map: Map,
    /// The hashes of the cells in the order of the bag.
    cells: Vec<Hash>,
}

impl Program {
    fn new(hex: &str) -> Self {
        let bytes = (0..hex.len()).step_by(2).map(|at| {
            let byte = hex.get(at..at + 2).expect("bytes are whole");
            u8::from_str_radix(byte, 16).expect("two digits make a byte")
        });
        let bytes: Vec<u8> = bytes.collect();
        Self::of(read(&bytes).expect("the bag is whole"))
    }

    fn of(tree: Tree) -> Self {
        let cells = tree.clone().into_cells().hashes().into_values().collect();
        let (code, origins) = disassemble_with_origins(tree);
        let (draft, map) = lift_with_map(&code, &origins);
        let module = draft.verify().unwrap_or_else(|faults| panic!("{faults}"));
        Self { module, map, cells }
    }

    fn origin(&self, cell: usize, bit: usize) -> Origin {
        let cell = *self.cells.get(cell).expect("there is such a cell");
        Origin { cell, bit }
    }

    /// The way of a run: for each block how many instructions were run, and which
    /// way out was taken. Then how far it is known.
    fn route(&self, run: &[Told]) -> String {
        let steps = run.iter().map(|told| match told {
            Bit(bit) => Step::Command(self.origin(0, *bit)),
            In(cell, bit) => Step::Command(self.origin(*cell, *bit)),
            Error => Step::Error,
        });
        let steps: Vec<Step> = steps.collect();
        let route = self.map.follow(&self.module, &steps);
        let visits = route.visits.iter().map(|visit| {
            let (FunctionId(function), BlockId(block)) = (visit.function, visit.block);
            let way = visit.way.map_or(String::new(), |way| format!(" way {way}"));
            format!("f{function} b{block}: {}{way}", visit.insts)
        });
        let end = match route.end {
            RouteEnd::Whole => "whole".to_owned(),
            RouteEnd::Several { step } => format!("several from {step}"),
            RouteEnd::Lost { step } => format!("lost at {step}"),
        };
        visits.chain([end]).collect::<Vec<_>>().join(", ")
    }

    fn places(&self, cell: usize, bit: usize) -> Vec<Place> {
        self.map.places(self.origin(cell, bit))
    }
}

/// The steps of a run that stays in one cell.
fn bits(bits: &[usize]) -> Vec<Told> {
    bits.iter().copied().map(Bit).collect()
}

fn at(function: usize, block: usize, spot: Spot) -> Place {
    Place::Block(FunctionId(function), BlockId(block), spot)
}

fn inst(function: usize, block: usize, inst: usize) -> Place {
    at(function, block, Spot::Inst(InstId(inst)))
}

#[test]
fn a_fork_is_told_by_the_commands_after_it() {
    let program = Program::new(FORK);
    let yes = "f0 b0: 0 way 0, f0 b1: 1 way 0, f0 b3: 2, whole";
    assert_eq!(program.route(&bits(&[0, 16, 32, 8, 40, 48])), yes);
    let no = "f0 b0: 0 way 1, f0 b2: 1 way 0, f0 b3: 2, whole";
    assert_eq!(program.route(&bits(&[0, 16, 32, 24, 40, 48])), no);
}

#[test]
fn a_way_through_a_block_of_which_nothing_is_left_is_still_told() {
    // IF:<{ SWAP }>ELSE<{ NOP }> SUB
    let program = Program::new("b5ee9c7241010101000800000c91019100e2a1ab5d508c");
    let swapped = "f0 b0: 0 way 0, f0 b1: 1, whole";
    assert_eq!(program.route(&bits(&[0, 16, 32, 8, 40])), swapped);
    let kept = "f0 b0: 0 way 1, f0 b1: 1, whole";
    assert_eq!(program.route(&bits(&[0, 16, 32, 24, 40])), kept);
}

#[test]
fn every_turn_of_a_loop_is_a_visit() {
    // WHILE:<{ DUP 0 GTINT }>DO<{ DEC }> INC
    let program = Program::new("b5ee9c7241010101000a0000109320c20091a5e8a4fb089694");
    let run = bits(&[0, 32, 48, 8, 16, 40, 8, 16, 40, 8, 16, 56]);
    let turn = "f0 b1: 1 way 0, f0 b2: 1 way 0";
    let expected = format!("f0 b0: 0 way 0, {turn}, {turn}, f0 b1: 1 way 1, f0 b3: 1, whole");
    assert_eq!(program.route(&run), expected);
}

#[test]
fn a_counted_loop_turns_as_often_as_its_code_is_run() {
    // REPEAT:<{ INC }> DEC
    let program = Program::new("b5ee9c7241010101000600000891a4e4a58de5fc3f");
    let expected = "f0 b0: 0 way 0, f0 b2: 1 way 0, f0 b2: 1 way 1, f0 b1: 1, whole";
    assert_eq!(program.route(&bits(&[0, 16, 8, 8, 24])), expected);
}

#[test]
fn a_search_that_fails_is_told_from_one_that_does_not() {
    let program = Program::new(FIND);
    let search = [0, 8, 16, 24, 32, 48, 56, 72];
    let found = program.route(&bits(&[&search[..], &[96]].concat()));
    assert_eq!(found, "f0 b0: 6 way 0, f0 b1: 3, whole");
    // The run ends with code 100, and the throw is not run to its end.
    assert_eq!(
        program.route(&bits(&search)),
        "f0 b0: 6 way 1, f0 b2: 0, whole"
    );
}

#[test]
fn a_null_that_is_read_ends_the_way_that_brought_it() {
    let program = Program::new(UNSEEN);
    let search = [0, 8, 16, 24, 32, 48, 56, 72, 88, 96];
    let found = program.route(&bits(&[&search[..], &[112]].concat()));
    assert_eq!(found, "f0 b0: 6 way 0, f0 b1: 2 way 0, f0 b3: 0, whole");
}

#[test]
fn two_ways_with_the_same_commands_are_not_told_apart() {
    let program = Program::new(DROPPED);
    let run = bits(&[0, 8, 16, 24, 32, 48, 56, 72, 88, 96]);
    let route = program.route(&run);
    assert!(route.ends_with("several from 7"), "{route}");
}

#[test]
fn two_ways_that_meet_again_leave_a_doubt() {
    // The search, and then  NULLSWAPIFNOT NIP ISNULL IF:<{ 1 INT }>ELSE<{ 2 INT }> INC
    let program =
        Program::new("b5ee9c72410101010015000026c8756d78f44378f40e6fa1316e91719172e2a490eb4953");
    let search = [0, 8, 16, 24, 32, 48, 56, 72, 88, 96];
    let route = program.route(&bits(&[&search[..], &[104, 120, 136, 128, 144]].concat()));
    assert!(route.ends_with("f0 b5: 1, several from 7"), "{route}");
}

#[test]
fn blocks_that_were_joined_are_one_visit() {
    // INC <{ DEC }>CONT EXECUTE INC
    let program = Program::new("b5ee9c7241010101000700000aa491a5d8a47b4b46ec");
    assert_eq!(program.route(&bits(&[0, 8, 24, 16, 32])), "f0 b0: 3, whole");
    assert_eq!(program.route(&bits(&[0, 8, 24, 16])), "f0 b0: 1, whole");
    assert_eq!(program.places(0, 16), [inst(0, 0, 1)]);
}

#[test]
fn a_call_goes_through_the_code_that_finds_the_method_and_back() {
    let program = Program::new(CALL);
    let find = || [Bit(0), Bit(16), Bit(40)];
    let mut run: Vec<Told> = find().into();
    run.extend([In(2, 2), In(2, 10)]);
    run.extend(find());
    run.extend([In(3, 2), In(2, 26)]);
    // The block of the entry sets the codepage, and that is an instruction.
    assert_eq!(program.route(&run), "f0 b0: 1, f1 b0: 3, f2 b0: 1, whole");
    // The gas can be over before the method comes back.
    run.pop();
    assert_eq!(program.route(&run), "f0 b0: 1, f1 b0: 1, f2 b0: 0, whole");
}

#[test]
fn a_call_whose_number_was_pushed_before_is_one_instruction() {
    // main: 9 INT 70000 INT c3 PUSH EXECUTE INC     70000: SUB
    let program = Program::new(
        "b5ee9c72410104010024000114ff00f4a413f4bcf2c80b0102016202030014d07982011170ed43d8a40007a022e143891b7b3d",
    );
    let find = || [Bit(0), Bit(16), Bit(40)];
    let mut run: Vec<Told> = find().into();
    run.extend([In(2, 8), In(2, 16), In(2, 48), In(2, 64)]);
    run.extend(find());
    run.extend([In(3, 23), In(2, 72)]);
    assert_eq!(program.route(&run), "f0 b0: 1, f1 b0: 3, f2 b0: 1, whole");
}

#[test]
fn shared_code_is_entered_without_a_search_and_left_again() {
    let program = Program::new(SHARED);
    let mut run: Vec<Told> = [Bit(0), Bit(16), Bit(40)].into();
    run.extend([In(1, 8), In(2, 0), In(1, 24), In(1, 32), In(2, 0)]);
    let expected = "f0 b0: 1, f1 b0: 3, f2 b0: 1, f2 b0: 1, whole";
    assert_eq!(program.route(&run), expected);

    let program = Program::new(SHARED_THROWS);
    let mut run: Vec<Told> = [Bit(0), Bit(16), Bit(40)].into();
    run.extend([In(1, 8), In(1, 56), In(1, 72), In(1, 24)]);
    run.extend([In(2, 0), In(2, 8), In(1, 64), In(1, 88)]);
    let route = program.route(&run);
    assert!(route.ends_with("whole"), "{route}");
}

#[test]
fn what_a_command_throws_goes_to_the_handler_though_nobody_tells_it() {
    let program = Program::new(THROWN);
    let thrown = "f0 b0: 0 way 0, f0 b1: 0 way 1, f0 b3: 1, whole";
    assert_eq!(program.route(&bits(&[0, 40, 56, 8, 48, 72])), thrown);
    let not_thrown = "f0 b0: 0 way 0, f0 b1: 2 way 0, f0 b2: 1, whole";
    assert_eq!(program.route(&bits(&[0, 40, 56, 8, 32, 72])), not_thrown);
    // Without an error nothing leads there.
    let route = program.route(&bits(&[0, 40, 56, 8, 32, 48]));
    assert!(route.ends_with("lost at 5"), "{route}");
}

#[test]
fn an_error_goes_to_the_handler() {
    // <{ CTOS SBITS }>CONT <{ NIP }>CONT TRY INC
    let program = Program::new("b5ee9c7241010101000b00001293d0d7499131f2ffa44e94eb27");
    let run = [Bit(0), Bit(32), Bit(48), Bit(8), Error, Bit(40), Bit(64)];
    let expected = "f0 b0: 0 way 0, f0 b1: 0 way 1, f0 b3: 1, whole";
    assert_eq!(program.route(&run), expected);
}

#[test]
fn an_error_leaves_the_functions_that_do_not_catch_it() {
    let program = Program::new(CAUGHT);
    let find = || [Bit(0), Bit(16), Bit(40)];
    let mut run: Vec<Told> = find().into();
    run.extend([In(2, 2), In(2, 34), In(2, 50), In(2, 10)]);
    run.extend(find());
    run.extend([In(3, 2), In(3, 10), In(3, 18), In(3, 26)]);
    run.extend([In(2, 42), In(2, 66)]);
    let expected = "f0 b0: 1, f1 b0: 0 way 0, f1 b1: 0 way 1, f2 b0: 1, f1 b3: 1, whole";
    assert_eq!(program.route(&run), expected);
}

#[test]
fn an_error_that_nobody_catches_ends_the_run() {
    // INC DUP 100 THROWIF INC
    let thrown = Program::new("b5ee9c7241010101000800000ca420f2d064a41f0a6832");
    assert_eq!(thrown.route(&bits(&[0, 8, 16])), "f0 b0: 1, whole");
    // INC CTOS SBITS
    let failed = Program::new("b5ee9c72410101010006000008a4d0d749fda45db5");
    assert_eq!(failed.route(&[Bit(0), Bit(8), Error]), "f0 b0: 1, whole");
}

#[test]
fn a_run_can_end_anywhere_if_the_gas_is_over() {
    // INC AGAIN:<{ INC }>
    let program = Program::new("b5ee9c72410101010006000008a491a4ea168cdced");
    let expected = "f0 b0: 1 way 0, f0 b1: 1 way 0, f0 b1: 1 way 0, f0 b1: 0, whole";
    assert_eq!(program.route(&bits(&[0, 8, 24, 16, 16, 16])), expected);
}

#[test]
fn code_that_is_not_in_the_module_is_gone_past_if_the_run_comes_back() {
    let program = Program::new(VALUE);
    let run = bits(&[0, 8, 32, 48, 56, 64, 20, 72]);
    assert_eq!(program.route(&run), "f0 b0: 3, f1 b0: 1, whole");
    // The same, but the code never comes back.
    let run = bits(&[0, 8, 32, 48, 56, 64, 20]);
    assert_eq!(program.route(&run), "f0 b0: 3, lost at 6");
}

#[test]
fn a_run_is_lost_where_the_code_is_not_understood() {
    // INC c0 PUSHCTR DROP DEC, and then bits that are no instruction
    let program = Program::new("b5ee9c7241010101000a000010a4ed4030a5ed46a4af1e6472");
    let run = [Bit(0), Bit(8), Bit(24), Bit(32), Bit(40), Error];
    assert_eq!(program.route(&run), "f0 b0: 2, lost at 4");
}

#[test]
fn a_run_of_other_code_is_lost_at_once() {
    let program = Program::new(FORK);
    let other = Program::new(FIND).origin(0, 0);
    let route = program.map.follow(&program.module, &[Step::Command(other)]);
    assert_eq!(route.end, RouteEnd::Lost { step: 0 });
    // A command that does not come after the one before it.
    assert_eq!(program.route(&bits(&[0, 32])), "f0 b0: 0, lost at 1");
}

#[test]
fn no_run_is_at_the_start_of_the_entry() {
    let program = Program::new(FORK);
    assert_eq!(program.route(&[]), "f0 b0: 0, whole");
}

#[test]
fn a_command_has_a_place_even_if_it_is_no_instruction() {
    let program = Program::new(FORK);
    // pushcont, ifelse, inc, pushint
    assert_eq!(program.places(0, 0), [at(0, 0, Spot::Exit)]);
    assert_eq!(program.places(0, 32), [at(0, 0, Spot::Exit)]);
    assert_eq!(program.places(0, 8), [inst(0, 1, 0)]);
    assert_eq!(program.places(0, 40), [inst(0, 3, 0)]);
    assert_eq!(program.places(0, 4), []);
    // swap, which has left a block empty
    let program = Program::new("b5ee9c7241010101000800000c91019100e2a1ab5d508c");
    assert_eq!(program.places(0, 8), [at(0, 1, Spot::Params)]);
}

#[test]
fn code_that_goes_on_in_two_ways_has_two_places() {
    let program = Program::new(FIND);
    // throwifnot, sbits
    assert_eq!(program.places(0, 72), [inst(0, 1, 0), inst(0, 2, 0)]);
    assert_eq!(program.places(0, 96).len(), 2);
}

#[test]
fn the_draft_is_the_same_with_a_map_and_every_command_in_it_has_a_place() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contracts");
    let mut count = 0;
    for file in fs::read_dir(folder).expect("the contracts are there") {
        let path = file.expect("a file").path();
        let tree = read(&fs::read(&path).expect("a file")).expect("the bag is whole");
        let plain = lift(&disassemble(tree.clone()));
        let program = Program::of(tree);
        assert_eq!(print(program.module.draft()), print(&plain));
        assert_eq!(program.module.draft(), &plain, "{}", path.display());
        count += 1;
    }
    assert_eq!(count, 11);
}

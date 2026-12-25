//! What commands do to the names on the stack.

use ltvm::{Block, Coverage, Exit, Function, Module, Value, print};
use ltvm_asm::{Effect, all, disassemble};
use ltvm_cell::read;
use ltvm_lift::lift;

/// The bytecode, how many values it takes, and what is on the stack after it.
/// The values are numbered from the deepest one. It was seen on the TON machine.
const SHUFFLES: [(&str, u32, &[u32]); 42] = [
    ("22", 3, &[0, 1, 2, 0]),              // push
    ("5602", 3, &[0, 1, 2, 0]),            // push_long
    ("20", 1, &[0, 0]),                    // dup
    ("21", 2, &[0, 1, 0]),                 // over
    ("5c", 2, &[0, 1, 0, 1]),              // 2dup
    ("5d", 4, &[0, 1, 2, 3, 0, 1]),        // 2over
    ("66", 2, &[1, 0, 1]),                 // tuck
    ("5312", 3, &[0, 1, 2, 1, 0]),         // push2
    ("547123", 4, &[0, 1, 2, 3, 2, 1, 0]), // push3
    ("5f32", 3, &[0, 1, 2, 0, 1, 2]),      // blkpush
    ("30", 1, &[]),                        // drop
    ("31", 2, &[1]),                       // nip
    ("5b", 2, &[]),                        // 2drop
    ("32", 3, &[2, 1]),                    // pop
    ("5702", 3, &[2, 1]),                  // pop_long
    ("5f03", 3, &[]),                      // blkdrop
    ("6c12", 3, &[1, 2]),                  // blkdrop2
    ("01", 2, &[1, 0]),                    // swap
    ("02", 3, &[2, 1, 0]),                 // xchg_0i
    ("1102", 3, &[2, 1, 0]),               // xchg_0i_long
    ("12", 3, &[1, 0, 2]),                 // xchg_1i
    ("1012", 3, &[1, 0, 2]),               // xchg_ij
    ("5012", 3, &[2, 1, 0]),               // xchg2
    ("4213", 4, &[3, 1, 2, 0]),            // xchg3
    ("540134", 5, &[4, 2, 3, 1, 0]),       // xchg3_alt
    ("5112", 3, &[0, 2, 1, 0]),            // xcpu
    ("5213", 3, &[2, 1, 1, 0]),            // puxc
    ("541214", 5, &[0, 1, 3, 4, 2, 0]),    // xc2pu
    ("542341", 5, &[0, 3, 2, 1, 4, 0]),    // xcpuxc
    ("543401", 5, &[4, 1, 2, 3, 0, 0, 3]), // xcpu2
    ("544124", 4, &[2, 1, 3, 2, 0]),       // puxc2
    ("545432", 5, &[0, 1, 4, 3, 0, 2, 3]), // puxcpu
    ("546125", 4, &[3, 1, 2, 2, 2, 0]),    // pu2xc
    ("58", 3, &[1, 2, 0]),                 // rot
    ("59", 3, &[2, 0, 1]),                 // rotrev
    ("5a", 4, &[2, 3, 0, 1]),              // 2swap
    ("5512", 5, &[2, 3, 4, 0, 1]),         // blkswap
    ("5e12", 5, &[2, 1, 0, 3, 4]),         // reverse
    ("00", 0, &[]),                        // nop
    ("fe00", 0, &[]),                      // dumpstk
    ("fe21", 0, &[]),                      // dump
    ("fe14", 0, &[]),                      // strdump
];

/// The only block of a contract of one cell.
fn block(hex: &str) -> Block {
    let code: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("two digits make a byte"))
        .collect();
    let length = u8::try_from(code.len()).expect("short code");
    let mut bag = vec![0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, length + 2, 0];
    bag.extend([0, 2 * length]);
    bag.extend(code);
    let tree = read(&bag).expect("the bag is whole");
    let functions = lift(&disassemble(tree)).functions;
    let mut blocks = functions.into_iter().flat_map(|function| function.blocks);
    blocks.next().expect("a function has a block")
}

#[test]
fn names_move_as_values_do_on_the_machine() {
    for (hex, params, left) in SHUFFLES {
        let expected = Block {
            params: (0..params).map(Value).collect(),
            body: vec![],
            exit: Exit::Return(left.iter().copied().map(Value).collect()),
            handler: None,
        };
        assert_eq!(block(hex), expected, "{hex}");
    }
}

#[test]
fn every_rearrangement_is_tried() {
    let described = all().filter(|op| matches!(op.effect(), Effect::Moves(_)));
    assert_eq!(described.count(), SHUFFLES.len());
}

#[test]
fn moves_of_several_commands_add_up() {
    // swap, dup, rot, nip
    let block = block("01205831");
    assert_eq!(block.params, [Value(0), Value(1)]);
    assert_eq!(block.exit, Exit::Return(vec![Value(0), Value(1)]));
}

#[test]
fn a_command_that_stops_the_lifting_leaves_the_stack_whole() {
    // swap, depth
    let Exit::Unknown { values, .. } = block("0168").exit else {
        panic!("the depth is not described");
    };
    assert_eq!(values, [Value(1), Value(0)]);
}

fn text(hex: &str) -> String {
    print(&Module {
        functions: vec![Function {
            method: None,
            blocks: vec![block(hex)],
        }],
        cells: vec![],
        coverage: Coverage::Full,
    })
}

#[test]
fn a_command_takes_names_and_gives_new_ones() {
    // push2 s0 s1, leq, throwifnot 100, sub
    let withdraw = "\
fn f0 {
b0(v0, v1):
    v2 = leq v1, v0
    throwifnot v2, 100
    v3 = sub v0, v1
    return v3
}
";
    assert_eq!(text("5301bbf2e064a1"), withdraw);
}

#[test]
fn parameters_are_named_first_however_late_they_are_taken() {
    // sub, leq
    let late = "\
fn f0 {
b0(v0, v1, v2):
    v3 = sub v1, v2
    v4 = leq v0, v3
    return v4
}
";
    assert_eq!(text("a1bb"), late);
}

#[test]
fn a_register_with_data_is_read_and_written() {
    // pushctr c4, popctr c5
    let copied = "\
fn f0 {
b0():
    v0 = pushctr c4
    popctr v0, c5
    return
}
";
    assert_eq!(text("ed44ed55"), copied);
}

#[test]
fn lifting_stops_where_a_register_with_code_is_written() {
    for register in 0..=2 {
        // popctr, inc
        let stopped = "\
fn f0 {
b0():
    v0 = pushnull
    unknown jump with v0
}
";
        assert_eq!(text(&format!("6ded5{register}a4")), stopped);
    }
}

#[test]
fn a_value_can_be_put_where_the_methods_are_found() {
    // pushnull, popctr c3, inc
    let lost = "\
fn f0 {
b0(v0):
    v1 = pushnull
    popctr v1, c3
    v2 = inc v0
    return v2
}
";
    assert_eq!(text("6ded53a4"), lost);
}

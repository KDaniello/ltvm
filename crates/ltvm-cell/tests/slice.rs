use ltvm_cell::{Slice, Span, Tree, read};

/// The table entry of `withdraw` in a contract of two functions: 23 bits of
/// its key and then its code, which starts inside a byte. 79 bits in all.
const ENTRY: [u8; 23] = [
    0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, 12, 0, 0, 19, 0xA0, 0x00, 0x0E, 0xA6, 0x03, 0x77, 0xE5,
    0xC0, 0xC9, 0x43,
];

/// Two empty cells; the first refers to the second twice.
const TWICE: [u8; 17] = [
    0xB5, 0xEE, 0x9C, 0x72, 1, 1, 2, 1, 0, 6, 0, 2, 0, 1, 1, 0, 0,
];

fn tree(bytes: &[u8]) -> Tree {
    read(bytes).expect("the bag is whole")
}

fn root(tree: &Tree) -> Slice<'_> {
    Slice::new(tree.cell(tree.root()))
}

#[test]
fn code_is_read_from_the_middle_of_a_byte() {
    let tree = tree(&ENTRY);
    let mut slice = root(&tree);
    assert_eq!(slice.bits_left(), 79);
    slice.take(23).unwrap();
    assert_eq!(slice.take(8), Some(0x53));
    assert_eq!((slice.take(4), slice.take(4)), (Some(0), Some(1)));
    assert_eq!(slice.take(8), Some(0xBB));
    assert_eq!((slice.take(13), slice.take(11)), (Some(0x1E5C), Some(100)));
    assert_eq!(slice.take(8), Some(0xA1));
    assert_eq!((slice.bits_left(), slice.take(1)), (0, None));
}

#[test]
fn peeking_takes_nothing() {
    let tree = tree(&ENTRY);
    let slice = root(&tree);
    assert_eq!(slice.peek(8), Some(0xA0));
    assert_eq!(slice.peek(8), Some(0xA0));
    assert_eq!(slice.bits_left(), 79);
}

#[test]
fn a_failed_taking_moves_nothing() {
    let tree = tree(&ENTRY);
    let mut slice = root(&tree);
    slice.take(64).unwrap();
    assert_eq!(slice.take(16), None);
    assert_eq!(slice.bits_left(), 15);
    assert_eq!(slice.take(15), Some(0x64A1));
}

#[test]
fn a_copy_goes_its_own_way() {
    let tree = tree(&ENTRY);
    let mut slice = root(&tree);
    let copy = slice;
    slice.take(8).unwrap();
    assert_eq!((slice.bits_left(), copy.bits_left()), (71, 79));
}

#[test]
fn references_are_taken_in_order_and_apart_from_the_bits() {
    let tree = tree(&TWICE);
    let mut slice = root(&tree);
    assert_eq!((slice.bits_left(), slice.refs_left()), (0, 2));
    let (first, second) = (slice.take_ref(), slice.take_ref());
    assert!(first.is_some() && first == second);
    assert_eq!((slice.refs_left(), slice.take_ref()), (0, None));
}

#[test]
fn a_part_ends_before_its_cell_does() {
    let tree = tree(&ENTRY);
    let mut slice = root(&tree);
    slice.take(23).unwrap();
    let mut part = slice.take_slice(16, 0).unwrap();
    assert_eq!(part.bits(), Span { start: 23, end: 39 });
    assert_eq!((part.take(8), part.take(8)), (Some(0x53), Some(0x01)));
    // The cell goes on, but the part does not.
    assert_eq!(
        (part.take(1), part.take_slice(1, 0).is_none()),
        (None, true)
    );
    assert_eq!(slice.take(8), Some(0xBB));
}

#[test]
fn a_part_has_only_the_references_given_to_it() {
    let tree = tree(&TWICE);
    let mut slice = root(&tree);
    let mut part = slice.take_slice(0, 1).unwrap();
    assert!(part.take_ref().is_some() && part.take_ref().is_none());
    assert_eq!(slice.refs(), Span { start: 1, end: 2 });
}

#[test]
fn a_part_that_does_not_fit_moves_nothing() {
    let tree = tree(&TWICE);
    let mut slice = root(&tree);
    for (bits, refs) in [(1, 0), (0, 3), (1, 1)] {
        assert!(slice.take_slice(bits, refs).is_none());
        assert_eq!((slice.bits_left(), slice.refs_left()), (0, 2));
    }
}

#[test]
fn nothing_can_be_asked_for() {
    let tree = tree(&TWICE);
    assert_eq!(root(&tree).peek(0), Some(0));
}

#[test]
#[should_panic(expected = "no more than 64 bits")]
fn more_than_a_number_holds_is_our_own_mistake() {
    let tree = tree(&ENTRY);
    root(&tree).take(65);
}

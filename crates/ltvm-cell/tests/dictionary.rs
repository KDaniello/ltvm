use ltvm_cell::{Entry, Limit, Span, Tree, read, read_dictionary};

const MANY: Limit = Limit(1000);

/// Dictionaries made by the TON tools. Every value takes 32 bits.
const DICTIONARIES: [Sample; 4] = [
    (
        1,
        "b5ee9c72010103010013000201200102000932e4738de000092c3047f7a0",
        &[(0, 3_415_330_359), (1, 2_965_446_622)],
    ),
    (
        2,
        "b5ee9c7201010501001f000201200102000945f2dd97f8020120030400091e053a28a0000937949c4020",
        &[(0, 1_596_840_319), (2, 2_014_636_194), (3, 3_729_944_832)],
    ),
    (
        19,
        "b5ee9c720101050100260002012001020201200304000fa53e14201bf974c0000ea3206104334e7c000ea2e36a05739885",
        &[
            (73_825, 70_471_292),
            (189_290, 91_461_765),
            (425_000, 1_077_408_489),
        ],
    ),
    (
        64,
        "b5ee9c7201010501003700020120010202012003040019bf9521d0623d2f06a9896becc90019bef30d8c10985dca5d422279a20019be42216844001e700925c176d2",
        &[
            (4_378_452_132_204_343_959, 1_351_130_728),
            (5_802_987_148_928_326_658, 1_232_100_788),
            (14_596_421_689_972_065_108, 3_300_259_428),
        ],
    ),
];

/// The length of a key, the bag, and the entries: keys and values.
type Sample = (usize, &'static str, &'static [(u64, u64)]);

fn tree(hex: &str) -> Tree {
    let digits: Vec<u32> = hex.chars().filter_map(|sign| sign.to_digit(16)).collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| pair.iter().fold(0, |byte, digit| byte * 16 + digit))
        .map(|byte| u8::try_from(byte).expect("two digits make a byte"))
        .collect();
    read(&bytes).expect("the bag is whole")
}

fn key_and_value(entry: &Entry<'_>) -> (u64, u64) {
    let mut value = entry.value;
    (entry.key, value.take(32).expect("a value takes 32 bits"))
}

fn assert_unread(tree: &Tree, key_bits: usize, what: &str) {
    let dictionary = read_dictionary(tree, tree.root(), key_bits, MANY);
    assert_eq!(
        (dictionary.entries.len(), dictionary.unread),
        (0, vec![tree.root()]),
        "{what}"
    );
}

#[test]
fn dictionaries_of_ton_are_read_in_the_order_of_keys() {
    for (key_bits, hex, expected) in DICTIONARIES {
        let tree = tree(hex);
        let dictionary = read_dictionary(&tree, tree.root(), key_bits, MANY);
        let found: Vec<(u64, u64)> = dictionary.entries.iter().map(key_and_value).collect();
        assert_eq!(found, expected, "keys of {key_bits} bits");
        assert_eq!(dictionary.unread, []);
    }
}

#[test]
fn a_value_starts_right_after_the_label() {
    let (key_bits, hex, _) = DICTIONARIES[0];
    let tree = tree(hex);
    for entry in read_dictionary(&tree, tree.root(), key_bits, MANY).entries {
        assert_eq!(entry.value.bits(), Span { start: 2, end: 34 });
        assert_eq!(tree.cell(entry.cell).bits(), 34);
    }
}

#[test]
fn what_is_over_the_limit_is_named_unread() {
    let (key_bits, hex, entries) = DICTIONARIES[1];
    let tree = tree(hex);
    for limit in 0..=entries.len() {
        let dictionary = read_dictionary(&tree, tree.root(), key_bits, Limit(limit));
        assert_eq!(dictionary.entries.len(), limit);
        assert_eq!(dictionary.unread.is_empty(), limit == entries.len());
    }
}

#[test]
fn a_broken_branch_does_not_spoil_the_other() {
    // A key of one bit: the cell for a zero is empty, the one for a one is whole.
    let tree = tree("b5ee9c72 01 01 03 01 00 0b 00 0202 00 0102 0000 0004 00a1");
    let dictionary = read_dictionary(&tree, tree.root(), 1, MANY);
    let keys: Vec<u64> = dictionary.entries.iter().map(|entry| entry.key).collect();
    assert_eq!(keys, [1]);
    assert_eq!(dictionary.unread, &tree.cell(tree.root()).refs()[..1]);
}

#[test]
fn cells_that_hold_no_dictionary_are_named_unread() {
    for (what, key_bits, cell) in [
        ("nothing at all", 2, "02 0000"),
        ("a short label longer than the key", 2, "03 0002 70"),
        ("a long label longer than the key", 2, "03 0002 b0"),
        ("a repeated bit longer than the key", 2, "03 0002 d8"),
        ("a label cut before its bits", 2, "03 0001 a8"),
        ("a fork without references", 1, "03 0002 00"),
        ("a key that does not fit into a number", 65, "03 0002 d2"),
    ] {
        let tree = tree(&format!(
            "b5ee9c72 01 01 01 01 00 {} 00 {}",
            &cell[..2],
            &cell[2..]
        ));
        assert_unread(&tree, key_bits, what);
    }
}

#[test]
fn an_exotic_cell_is_no_dictionary() {
    let tree = tree(&format!(
        "b5ee9c72 01 01 01 01 00 23 00 0842 02{}",
        "00".repeat(32)
    ));
    assert_unread(&tree, 1, "a library cell");
}

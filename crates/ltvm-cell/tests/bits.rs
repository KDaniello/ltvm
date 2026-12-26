use ltvm_cell::{Bits, Slice, read};

fn bits(bytes: &[u8], count: usize) -> Bits {
    Bits::new(bytes.to_vec(), count).expect("there are enough bits")
}

#[test]
fn bits_are_written_as_ton_writes_them() {
    for (bytes, count, text) in [
        (&[][..], 0, "x{}"),
        (&[0xAB], 8, "x{AB}"),
        (&[0xA0], 4, "x{A}"),
        (&[0xAC], 6, "x{AE_}"),
        (&[0x80], 1, "x{C_}"),
        (&[0x00], 3, "x{1_}"),
        (&[0x01, 0x02, 0x30], 20, "x{01023}"),
        (&[0x01, 0x02, 0x38], 21, "x{01023C_}"),
    ] {
        assert_eq!(bits(bytes, count).to_string(), text);
    }
}

#[test]
fn what_lies_after_the_last_bit_does_not_count() {
    assert_eq!(bits(&[0xFF, 0xFF], 5), bits(&[0xF8], 5));
    assert_eq!(bits(&[0xFF, 0xFF], 0), Bits::default());
}

#[test]
fn there_are_no_more_bits_than_bytes_hold() {
    assert_eq!(Bits::new(vec![0xFF], 9), None);
    assert_eq!(Bits::new(vec![], 1), None);
}

#[test]
fn a_slice_is_copied_from_the_middle_of_a_byte() {
    // One cell of two bytes, 5AF0.
    let bag = [
        0xB5, 0xEE, 0x9C, 0x72, 1, 1, 1, 1, 0, 4, 0, 0, 4, 0x5A, 0xF0,
    ];
    let tree = read(&bag).expect("the bag is whole");
    let mut slice = Slice::new(tree.cell(tree.root()));
    assert_eq!(slice.to_bits(), bits(&[0x5A, 0xF0], 16));
    slice.take(4).expect("the cell has 16 bits");
    let part = slice.take_slice(9, 0).expect("12 bits are left");
    assert_eq!(part.to_bits(), bits(&[0xAF, 0x00], 9));
}

#[test]
fn bits_are_read_back_as_they_were_written() {
    let bytes = [0x00, 0x80, 0xFF, 0x01, 0x00];
    for count in 0..=40 {
        let bits = bits(&bytes, count);
        assert_eq!(Bits::parse(&bits.to_string()), Some(bits));
    }
    // The one that fills up can be the last of many zeros.
    assert_eq!(Bits::parse("x{A800_}"), Some(bits(&[0xA0], 4)));
    assert_eq!(Bits::parse("x{8_}"), Some(Bits::default()));
    assert_eq!(Bits::parse("x{ab}"), Bits::parse("x{AB}"));
}

#[test]
fn what_is_not_written_as_ton_does_is_not_read() {
    for text in [
        "", "x", "x{", "x}", "{A}", "x{A", "xA}", "X{A}", "x{G}", "x{_}", "x{0_}", "x{A__}",
        "x{_A}", "x{A} ", " x{A}", "x{A B}",
    ] {
        assert_eq!(Bits::parse(text), None, "{text:?}");
    }
}

use ltvm_asm::Int;

/// A one and then so many zeros in binary.
fn power_of_two(zeros: u32) -> Int {
    let words = (0..zeros / 64).fold(Int::from(1), |number, _| number.append(0, 64));
    words.append(0, zeros % 64)
}

#[test]
fn a_short_number_comes_back_and_prints_as_in_rust() {
    for number in [0, 1, -1, 100, -5, i64::MAX, i64::MIN] {
        let int = Int::from(number);
        assert_eq!(int.to_i64(), Some(number));
        assert_eq!(
            format!("{int} {int:>6} {int:06} {int:+} {int:?}"),
            format!("{number} {number:>6} {number:06} {number:+} {number:?}")
        );
        assert_eq!(int.is_negative(), number < 0);
    }
}

#[test]
fn a_long_number_prints_whole_and_is_not_short() {
    let over_i64 = power_of_two(63);
    assert_eq!(over_i64.to_string(), "9223372036854775808");
    let greatest_of_the_machine =
        (0..4).fold(Int::from(0), |number, _| number.append(u64::MAX, 64));
    let least_of_the_machine = (0..4).fold(Int::from(-1), |number, _| number.append(0, 64));
    for (number, text) in [
        (
            greatest_of_the_machine,
            "115792089237316195423570985008687907853269984665640564039457584007913129639935",
        ),
        (
            least_of_the_machine,
            "-115792089237316195423570985008687907853269984665640564039457584007913129639936",
        ),
    ] {
        assert_eq!(number.to_string(), text);
        assert_eq!(number.to_i64(), None);
    }
    assert_eq!(over_i64.to_i64(), None);
}

#[test]
fn zeros_inside_a_long_number_are_kept() {
    // 10^19 + 7: printing takes 19 digits at once, and here they are 0…07.
    let number = Int::from(0).append(10_000_000_000_000_000_007, 64);
    assert_eq!(number.to_string(), "10000000000000000007");
}

#[test]
fn a_number_is_the_same_whatever_pieces_it_came_in() {
    let whole = Int::from(-1).append(0xFB, 8);
    let pieces = Int::from(-1).append(0xF, 4).append(0, 0).append(0xB, 4);
    assert_eq!((whole, pieces), (Int::from(-5), Int::from(-5)));
    let crossing = Int::from(1).append(u64::MAX, 64).append(0, 1);
    assert_eq!(crossing.to_string(), "73786976294838206462");
}

#[test]
fn a_number_fills_all_its_room() {
    // One bit of the 320 is the sign.
    let greatest = power_of_two(318);
    assert!(!greatest.is_negative() && greatest.to_string().starts_with("5339"));
    let least = (0..4).fold(Int::from(i64::MIN), |number, _| number.append(0, 64));
    assert!(least.is_negative() && least.to_string().starts_with("-10679"));
}

#[test]
#[should_panic(expected = "no more than 320 bits")]
fn a_number_that_changes_its_sign_is_our_own_mistake() {
    assert_eq!(power_of_two(318).append(0, 1), Int::from(0));
}

#[test]
#[should_panic(expected = "no more than 320 bits")]
fn a_number_that_loses_its_top_is_our_own_mistake() {
    assert_eq!(power_of_two(318).append(0, 2), Int::from(0));
}

#[test]
#[should_panic(expected = "a piece fits its length")]
fn a_piece_longer_than_stated_is_our_own_mistake() {
    assert_eq!(Int::from(0).append(0b100, 2), Int::from(0));
}

#[test]
fn numbers_stand_in_their_order() {
    let long = power_of_two(200);
    let below_all = Int::from(-1).append(0, 60).append(0, 60);
    let sorted = [
        below_all,
        Int::from(i64::MIN),
        Int::from(-2),
        Int::from(-1),
        Int::from(0),
        Int::from(1),
        Int::from(i64::MAX),
        power_of_two(63),
        long,
        long.append(1, 1),
    ];
    assert!(sorted.is_sorted());
    assert!(sorted.iter().rev().is_sorted_by(|one, other| one > other));
}

use ltvm_asm::Type;

const KINDS: [Type; 7] = [
    Type::INT,
    Type::CELL,
    Type::SLICE,
    Type::BUILDER,
    Type::TUPLE,
    Type::CONT,
    Type::NULL,
];

#[test]
fn the_kinds_have_nothing_in_common_and_make_up_all() {
    for (place, one) in KINDS.iter().enumerate() {
        assert!(one.is_one());
        for other in KINDS.iter().skip(place + 1) {
            assert_eq!(one.and(*other), Type::NEVER);
            assert!(!one.or(*other).is_one());
        }
    }
    let all = KINDS.into_iter().fold(Type::NEVER, Type::or);
    assert_eq!(all, Type::ANY);
}

#[test]
fn several_kinds_and_none_are_not_one() {
    assert!(!Type::NEVER.is_one());
    assert!(!Type::ANY.is_one());
    assert!(!Type::DICT.is_one());
}

#[test]
fn a_type_is_read_as_its_kinds() {
    let text = |kind: Type| kind.to_string();
    assert_eq!(text(Type::INT), "int");
    assert_eq!(text(Type::DICT), "cell or null");
    assert_eq!(
        text(Type::NULL.or(Type::INT).or(Type::CONT)),
        "int or cont or null"
    );
    assert_eq!(text(Type::ANY), "any");
    assert_eq!(text(Type::NEVER), "never");
}

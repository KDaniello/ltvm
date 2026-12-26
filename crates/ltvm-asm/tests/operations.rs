use ltvm_asm::{Effect, Op, Type, all, cell, context, control, dictionary, stack, tuple};

fn pairs() -> impl Iterator<Item = (Op, Op)> {
    all()
        .enumerate()
        .flat_map(|(index, one)| all().skip(index + 1).map(move |other| (one, other)))
}

#[test]
fn no_two_instructions_share_a_name() {
    for (one, other) in pairs() {
        assert_ne!(one.name(), other.name());
    }
}

#[test]
fn a_limited_operand_narrows_the_codes() {
    assert_eq!(control::THROWIFNOT.codes(), 0xF2_E000..=0xF2_E7FF);
    assert_eq!(context::SETCP.codes(), 0xFF_0000..=0xFF_EFFF);
    assert_eq!(stack::PUSH.codes(), 0x22_0000..=0x2F_FFFF);
    assert_eq!(dictionary::DICTPUSHCONST.codes(), 0xF4_A400..=0xF4_A7FF);
}

#[test]
fn every_instruction_of_the_machine_is_here() {
    assert_eq!(all().count(), 919);
}

#[test]
fn an_effect_is_not_told_where_it_is_more_than_the_table_can_say() {
    for op in [
        // It depends on numbers that only the running contract knows.
        control::POPCTRX,
        // They write the code in a register into a value.
        control::PUSHCTRX,
        control::THENRET,
        tuple::EXPLODEVAR,
        // It depends on how deep the stack is.
        stack::DEPTH,
    ] {
        assert_eq!(op.effect(), Effect::Undescribed, "{}", op.name());
    }
}

#[test]
fn a_quiet_instruction_tells_both_outcomes() {
    let either = |takes, yes, no| Effect::Either { takes, yes, no };
    let load = either(&[Type::SLICE], &[Type::INT, Type::SLICE], &[Type::SLICE]);
    assert_eq!(cell::LDUQ.effect(), load);
    let find = either(&[Type::INT, Type::DICT, Type::INT], &[Type::SLICE], &[]);
    assert_eq!(dictionary::DICTUGET.effect(), find);
}

#[test]
fn effects_are_told_for_most_instructions() {
    let count = |is_such: fn(Effect) -> bool| all().filter(|op| is_such(op.effect())).count();
    assert_eq!(count(|effect| matches!(effect, Effect::Fixed { .. })), 592);
    assert_eq!(count(|effect| matches!(effect, Effect::Either { .. })), 125);
    assert_eq!(count(|effect| matches!(effect, Effect::Control(_))), 76);
    assert_eq!(count(|effect| matches!(effect, Effect::Moves(_))), 42);
    assert_eq!(count(|effect| matches!(effect, Effect::Gathered { .. })), 5);
    assert_eq!(count(|effect| effect == Effect::Undescribed), 68);
}

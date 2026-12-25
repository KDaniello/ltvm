use ltvm_asm::{Effect, Op, all, cell, context, control, debug, dictionary, stack, tuple};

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
        tuple::TUPLEVAR,
        // They look at the stack and take nothing.
        debug::DUMPSTK,
        debug::STRDUMP,
        // It depends on how deep the stack is.
        stack::DEPTH,
    ] {
        assert_eq!(op.effect(), Effect::Undescribed, "{}", op.name());
    }
}

#[test]
fn a_quiet_instruction_tells_both_outcomes() {
    let either = |takes, yes, no| Effect::Either { takes, yes, no };
    assert_eq!(cell::LDUQ.effect(), either(1, 2, 1));
    assert_eq!(cell::STSTDADDRQ.effect(), either(2, 2, 1));
    assert_eq!(dictionary::DICTUGET.effect(), either(3, 1, 0));
}

#[test]
fn effects_are_told_for_most_instructions() {
    let count = |is_such: fn(Effect) -> bool| all().filter(|op| is_such(op.effect())).count();
    assert_eq!(count(|effect| matches!(effect, Effect::Fixed { .. })), 592);
    assert_eq!(count(|effect| matches!(effect, Effect::Either { .. })), 125);
    assert_eq!(count(|effect| matches!(effect, Effect::Control(_))), 75);
    assert_eq!(count(|effect| matches!(effect, Effect::Moves(_))), 39);
    assert_eq!(count(|effect| effect == Effect::Undescribed), 77);
}

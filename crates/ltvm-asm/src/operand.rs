//! What an operand becomes in the bytecode, and whether it has a place there.
//!
//! The layout of an instruction tells how many bits each operand has. Writing
//! one either fills them or finds that it does not fit. Asking whether it fits
//! is the same writing into nowhere, so the two never disagree.

use crate::{
    code::{Data, Operand, Register},
    int::Int,
    layout::{Field, LONG_LENGTH_BITS, Layout, REGISTER_BITS, Run, TEXT_LENGTH_BITS, long_bits},
};

/// The machine has registers `c0` to `c5` and `c7`.
const REGISTERS: [u8; 7] = [0, 1, 2, 3, 4, 5, 7];

/// The first operand that does not fit, or the number of the first one that is
/// missing or too many.
pub(crate) fn find_misfit(layout: &[Layout], operands: &[Operand]) -> Option<usize> {
    let mut before = None;
    for (index, (layout, operand)) in layout.iter().zip(operands).enumerate() {
        let is_deeper =
            !matches!(layout, Layout::Deeper(_)) || before < Some(operand_place(operand));
        before = Some(operand_place(operand));
        if !is_deeper || !fits(*layout, operand) {
            return Some(index);
        }
    }
    let common = layout.len().min(operands.len());
    (layout.len() != operands.len()).then_some(common)
}

/// Code that an instruction carries is taken of any length: there is a form that
/// refers to a cell instead.
fn fits(layout: Layout, operand: &Operand) -> bool {
    match (layout, operand) {
        (Layout::Cell, Operand::Cell(_) | Operand::Methods)
        | (Layout::CodeRef | Layout::Code(_), Operand::Code(_)) => true,
        (_, _) => write_operand(&mut Data::default(), layout, operand).is_some(),
    }
}

/// Writes an operand that holds all it needs. None if it has no place there.
pub(crate) fn write_operand(data: &mut Data, layout: Layout, operand: &Operand) -> Option<()> {
    match (layout, operand) {
        (Layout::Number(field), Operand::Number(number)) => {
            write_field(data, field, number.to_i64()?)
        }
        (Layout::Long, Operand::Number(number)) => write_long(data, *number),
        (Layout::Stack(field) | Layout::Deeper(field), Operand::Stack(place)) => {
            write_field(data, field, i64::from(*place))
        }
        (Layout::Register, Operand::Register(Register(number))) => {
            let number = REGISTERS.contains(number).then_some(*number)?;
            data.bits
                .append(u64::from(number), usize::from(REGISTER_BITS));
            Some(())
        }
        (Layout::Data(run), Operand::Slice(own)) => write_run(data, run, own),
        (Layout::Text, Operand::Slice(own)) => write_text(data, own),
        (_, _) => None,
    }
}

fn operand_place(operand: &Operand) -> i16 {
    match operand {
        Operand::Stack(place) => *place,
        Operand::Number(_)
        | Operand::Register(_)
        | Operand::Cell(_)
        | Operand::Methods
        | Operand::Slice(_)
        | Operand::Code(_) => 0,
    }
}

fn write_field(data: &mut Data, field: Field, meaning: i64) -> Option<()> {
    let written = field.written(meaning)?;
    data.bits
        .append(u64::from(written), usize::from(field.bits));
    Some(())
}

/// The shortest length that has room for the number and its sign.
fn write_long(data: &mut Data, number: Int) -> Option<()> {
    let needed = number.bits();
    let length = (0..=30).find(|length| u32::from(long_bits(*length)) >= needed)?;
    let bits = u32::from(long_bits(length));
    data.bits
        .append(u64::from(length), usize::from(LONG_LENGTH_BITS));
    for (piece, count) in number.pieces(bits) {
        data.bits.append(piece, count);
    }
    Some(())
}

/// Counts of references and bytes, then the bits themselves. If the length
/// leaves bits over the whole bytes, a one marks the end of the data.
pub(crate) fn write_run(data: &mut Data, run: Run, own: &Data) -> Option<()> {
    let extra = usize::from(run.extra);
    let marked = own.bits.count() + usize::from(extra > 0);
    let bytes = marked.saturating_sub(extra).div_ceil(8);
    let whole = bytes * 8 + extra;
    if extra == 0 && whole != own.bits.count() {
        return None;
    }
    let refs = i64::try_from(own.refs.len()).ok()?;
    match run.refs {
        Some(field) => write_field(data, field, refs)?,
        None if refs == 0 => {}
        None => return None,
    }
    let length = u64::try_from(bytes).ok()?;
    if length.checked_shr(u32::from(run.length_bits)) != Some(0) {
        return None;
    }
    data.bits.append(length, usize::from(run.length_bits));
    data.bits.extend(&own.bits);
    if extra > 0 {
        data.bits.append(1, 1);
        for _ in marked..whole {
            data.bits.append(0, 1);
        }
    }
    data.refs.extend(&own.refs);
    Some(())
}

fn write_text(data: &mut Data, own: &Data) -> Option<()> {
    let length = own.bits.count() / 8;
    let is_whole = own.bits.count().is_multiple_of(8) && own.refs.is_empty();
    let written = u64::try_from(length.checked_sub(1)?).ok()?;
    if !is_whole || written >> TEXT_LENGTH_BITS != 0 {
        return None;
    }
    data.bits.append(written, usize::from(TEXT_LENGTH_BITS));
    data.bits.extend(&own.bits);
    Some(())
}

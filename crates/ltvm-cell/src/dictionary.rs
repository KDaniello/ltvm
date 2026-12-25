//! Dictionaries: keys of one length and a value for each, kept in cells.
//!
//! A dictionary is a tree that is walked along the bits of a key. Each cell
//! opens with a label, the bits that all keys below have in common. If the
//! key is not over, two references follow: the left one for a zero, the
//! right one for a one. If it is over, the rest of the cell is the value.
//!
//! ```text
//! 60                      all keys open with 00, and then
//! ├─ a zero:  d0f891…     the rest of the key is zeros, a value follows
//! └─ a one:   a0000e…     the rest of the key is 0…0111, a value follows
//! ```
//!
//! The layout is `Hashmap` in the TON documentation. An empty dictionary has
//! no cell at all, so its root is not a thing to be read.
//!
//! The machine looks for one key and never sees the branches aside from its
//! way. A broken branch therefore does not spoil the others, and here it does
//! not either: its cell is named in [`Dictionary::unread`].

use alloc::{vec, vec::Vec};

use crate::{
    bits::Bits,
    cells::Builder,
    error::Error,
    kind::Kind,
    slice::Slice,
    tree::{CellId, Tree},
};

const KEY_BITS_MAX: usize = 64;

/// What could be read, and where it could not.
#[derive(Clone, Debug)]
pub struct Dictionary<'a> {
    /// In the order of keys.
    pub entries: Vec<Entry<'a>>,
    /// Cells that hold no part of a dictionary, or that were left when the
    /// limit was reached. Empty if the dictionary is read whole.
    pub unread: Vec<CellId>,
}

/// A key and the place of its value.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub key: u64,
    /// The cell that holds the value. The value starts after a label.
    pub cell: CellId,
    pub value: Slice<'a>,
}

/// A key and its value, to be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub key: u64,
    pub bits: Bits,
    pub refs: Vec<CellId>,
}

/// How many ways from the root to follow to the end, whether it is an entry
/// or a broken cell. A few shared cells can stand for billions of ways.
#[derive(Clone, Copy, Debug)]
pub struct Limit(pub usize);

/// Some bits of a key, the highest first.
#[derive(Clone, Copy)]
struct Label {
    bits: u64,
    length: usize,
}

/// A cell to visit, and what is known of the key on the way to it.
#[derive(Clone, Copy)]
struct Step {
    cell: CellId,
    /// The bits that led here.
    before: Label,
    /// How many bits of the key are still to be found, here and below.
    bits_ahead: usize,
}

/// What a cell of a dictionary turned out to be.
enum Node<'a> {
    Leaf(Entry<'a>),
    /// The way for a zero, the way for a one.
    Fork(Step, Step),
}

impl Label {
    /// Both one after another. Together they are never longer than a key.
    fn then(self, next: Self) -> Self {
        let room = u32::try_from(next.length).expect("a label is not longer than a key");
        Self {
            bits: self.bits.unbounded_shl(room) | next.bits,
            length: self.length + next.length,
        }
    }
}

/// Reads a dictionary with keys of this length. Keys longer than 64 bits are
/// not supported: the whole dictionary is then unread.
#[must_use]
pub fn read_dictionary(
    tree: &Tree,
    root: CellId,
    key_bits: usize,
    Limit(limit): Limit,
) -> Dictionary<'_> {
    let mut entries = Vec::new();
    let mut unread = Vec::new();
    let mut steps = vec![Step {
        cell: root,
        before: Label { bits: 0, length: 0 },
        bits_ahead: key_bits,
    }];
    while let Some(step) = steps.pop() {
        if key_bits > KEY_BITS_MAX || entries.len() + unread.len() == limit {
            unread.push(step.cell);
            unread.extend(steps.iter().map(|step| step.cell));
            break;
        }
        match read_node(tree, step) {
            Some(Node::Leaf(entry)) => entries.push(entry),
            // The last one in is the first one out: zeros go before ones.
            Some(Node::Fork(zero, one)) => steps.extend([one, zero]),
            None => unread.push(step.cell),
        }
    }
    unread.sort_unstable();
    unread.dedup();
    Dictionary { entries, unread }
}

fn read_node(tree: &Tree, step: Step) -> Option<Node<'_>> {
    let cell = tree.cell(step.cell);
    if cell.kind() != Kind::Ordinary {
        return None;
    }
    let mut slice = Slice::new(cell);
    let label = read_label(&mut slice, step.bits_ahead)?;
    let key = step.before.then(label);
    let bits_ahead = step.bits_ahead - label.length;
    if bits_ahead == 0 {
        return Some(Node::Leaf(Entry {
            key: key.bits,
            cell: step.cell,
            value: slice,
        }));
    }
    let mut way = |bits| {
        Some(Step {
            cell: slice.take_ref()?,
            before: key.then(Label { bits, length: 1 }),
            bits_ahead: bits_ahead - 1,
        })
    };
    Some(Node::Fork(way(0)?, way(1)?))
}

/// A label of no more than `max` bits, written in one of three ways:
///
/// ```text
/// 0   110    00                    short: two ones for a length of 2, bits
/// 10  10000  0000000000000111      long: a length of 16, bits
/// 11  0  10000                     the same bit, here a zero, 16 times
/// ```
fn read_label(slice: &mut Slice<'_>, max: usize) -> Option<Label> {
    let is_short = slice.take(1)? == 0;
    if is_short {
        let mut length = 0;
        while slice.take(1)? == 1 {
            length += 1;
        }
        return read_bits(slice, length, max);
    }
    let is_long = slice.take(1)? == 0;
    if is_long {
        let length = read_length(slice, max)?;
        return read_bits(slice, length, max);
    }
    let bit = slice.take(1)?;
    let length = read_length(slice, max)?;
    let bits = (0..length).fold(0, |bits, _| bits << 1 | bit);
    Some(Label { bits, length })
}

fn read_bits(slice: &mut Slice<'_>, length: usize, max: usize) -> Option<Label> {
    if length > max {
        return None;
    }
    let bits = slice.take(length)?;
    Some(Label { bits, length })
}

/// A length takes as many bits as the greatest possible one needs.
fn read_length(slice: &mut Slice<'_>, max: usize) -> Option<usize> {
    let number = slice.take(usize::try_from(max.bit_width()).ok()?)?;
    usize::try_from(number).ok().filter(|length| *length <= max)
}

/// Builds a dictionary with keys of this length, no more than 64 bits. The
/// lines come in the order of keys, and no key comes twice. None if there are
/// no lines: such a dictionary has no cell.
pub fn write_dictionary(
    builder: &mut Builder,
    lines: &[Line],
    key_bits: usize,
) -> Result<Option<CellId>, Error> {
    assert!(key_bits <= KEY_BITS_MAX, "a key has no more than 64 bits");
    if lines.is_empty() {
        return Ok(None);
    }
    write_node(builder, lines, key_bits).map(Some)
}

/// One cell and all below it. Every step down takes a bit of the key, so there
/// are no more than 64 of them.
fn write_node(builder: &mut Builder, lines: &[Line], bits_ahead: usize) -> Result<CellId, Error> {
    let [first, ..] = lines else {
        unreachable!("a cell stands for a line at least");
    };
    let last = lines.last().unwrap_or(first);
    let differ = usize::try_from((first.key ^ last.key).bit_width()).expect("64 bits are few");
    let length = bits_ahead - differ.min(bits_ahead);
    let below = bits_ahead - length;
    let label = Label {
        bits: low_bits(first.key.unbounded_shr(shift(below)), length),
        length,
    };
    let mut bits = Bits::default();
    write_label(&mut bits, label, bits_ahead);
    if below == 0 {
        assert!(lines.len() == 1, "no key comes twice");
        bits.extend(&first.bits);
        return builder.add(Kind::Ordinary, &bits, &first.refs);
    }
    let half = lines.partition_point(|line| line.key >> (below - 1) & 1 == 0);
    let (zeros, ones) = lines.split_at(half);
    let zeros = write_node(builder, zeros, below - 1)?;
    let ones = write_node(builder, ones, below - 1)?;
    builder.add(Kind::Ordinary, &bits, &[zeros, ones])
}

/// Picks the way that takes the fewest bits, as the machine does.
fn write_label(bits: &mut Bits, label: Label, max: usize) {
    let Label {
        bits: own,
        length: count,
    } = label;
    let length_bits = usize::try_from(max.bit_width()).expect("a length is short");
    let length = u64::try_from(count).expect("a length is short");
    let is_same = own == 0 || own == low_bits(u64::MAX, count);
    if is_same && count > 1 && length_bits < 2 * count - 1 {
        bits.append(0b110 | own & 1, 3);
        bits.append(length, length_bits);
    } else if length_bits < count {
        bits.append(0b10, 2);
        bits.append(length, length_bits);
        bits.append(own, count);
    } else {
        bits.append(0, 1);
        bits.append(low_bits(u64::MAX, count) << 1, count + 1);
        bits.append(own, count);
    }
}

fn low_bits(number: u64, count: usize) -> u64 {
    number & u64::MAX.checked_shr(64 - shift(count)).unwrap_or(0)
}

fn shift(count: usize) -> u32 {
    u32::try_from(count).expect("no more than 64")
}

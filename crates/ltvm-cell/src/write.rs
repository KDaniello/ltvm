//! A tree of cells to bytes: the way back from [`read`](crate::read).
//!
//! The bag is the plainest one the format allows: one root, no index and no
//! checksum. Its numbers are as short as they can be.

use alloc::vec::Vec;

use crate::tree::{Cell, Tree};

const MARK: [u8; 4] = [0xB5, 0xEE, 0x9C, 0x72];
const IS_EXOTIC: usize = 0x08;
const LEVEL: usize = 0x20;

/// Writes the tree as a bag of cells.
#[must_use]
pub fn write(tree: &Tree) -> Vec<u8> {
    let count = tree.cells().len();
    let number_bytes = length_of(count);
    let mut cells = Vec::new();
    for cell in tree.cells() {
        write_cell(&mut cells, cell, number_bytes);
    }
    let offset_bytes = length_of(cells.len());
    let mut bag = MARK.to_vec();
    push(&mut bag, number_bytes, 1);
    push(&mut bag, offset_bytes, 1);
    push(&mut bag, count, number_bytes);
    let (roots, absent) = (1, 0);
    push(&mut bag, roots, number_bytes);
    push(&mut bag, absent, number_bytes);
    push(&mut bag, cells.len(), offset_bytes);
    push(&mut bag, tree.root().0, number_bytes);
    bag.extend(cells);
    bag
}

fn write_cell(bytes: &mut Vec<u8>, cell: &Cell, number_bytes: usize) {
    let exotic = if cell.kind().is_exotic() {
        IS_EXOTIC
    } else {
        0
    };
    let level = usize::from(cell.level_mask) * LEVEL;
    push(bytes, cell.refs().len() + exotic + level, 1);
    // Whole bytes are counted twice, and one that is not full once.
    push(bytes, cell.bits() / 8 + cell.bits().div_ceil(8), 1);
    bytes.extend(cell.data());
    let last_bits = cell.bits() % 8;
    if last_bits != 0
        && let Some(last) = bytes.last_mut()
    {
        *last |= 1 << (7 - last_bits);
    }
    for id in cell.refs() {
        push(bytes, id.0, number_bytes);
    }
}

/// How many bytes a number takes, one at least.
fn length_of(number: usize) -> usize {
    let zeros = number
        .to_be_bytes()
        .iter()
        .take_while(|byte| **byte == 0)
        .count();
    (size_of::<usize>() - zeros).max(1)
}

fn push(bytes: &mut Vec<u8>, number: usize, length: usize) {
    let number = number.to_be_bytes();
    bytes.extend(number.iter().skip(number.len() - length));
}

//! Bytes to cells.
//!
//! TON stores a tree of cells as one run of bytes, a bag of cells:
//!
//! ```text
//! b5ee9c72                    mark of a bag
//! 01 01                       modes and sizes of the numbers below
//! 02 01 00 17                 cells, roots, absent cells, bytes in all cells
//! 00                          the number of the root
//! 01 14 ff00…c80b 01          cell 0: 1 reference, 10 bytes, refers to cell 1
//! 00 10 d353…64a1             cell 1: no references, 8 bytes
//! ```
//!
//! A bag may also carry an index of the cells and a checksum. Both are
//! checked. The layout is `serialized_boc` in the TON documentation:
//! <https://docs.ton.org/foundations/serialization/boc>
//!
//! Damaged bytes give an [`Error`] and are never repaired. If the bag has no
//! checksum, a changed bit inside the data of a cell cannot be noticed: the
//! result is another valid cell. A checksum helps against chance alone, since
//! anyone can count it again. Only the hash of the code tells who is who.
//!
//! The bytes may be hostile. Cells are read in a loop, not by recursion, and
//! memory is asked for as the cells are read, never by the numbers in the
//! header.
//!
//! Not supported, each with an error of its own: several roots, absent cells
//! and hashes stored beside a cell. A bag of an older format, with another
//! mark, is not taken for a bag. The hash that a Merkle cell states for the
//! cell below it is not compared.

use alloc::{vec, vec::Vec};
use core::cmp::Ordering;

use crate::{
    cells::{CELL_REFS_MAX, DEPTH_MAX},
    error::Error,
    kind::Kind,
    tree::{Cell, CellId, Tree},
};

const MARK: u64 = 0xB5EE_9C72;
const CHECKSUM_BYTES: usize = 4;
/// The divisor of CRC-32C, 1EDC6F41, with its bits in reverse order.
const CASTAGNOLI: u32 = 0x82F6_3B78;

// The byte after the mark.
const HAS_INDEX: u8 = 0x80;
const HAS_CHECKSUM: u8 = 0x40;
const HAS_CACHE_BITS: u8 = 0x20;
const UNUSED: u8 = 0x18;
const NUMBER_BYTES: u8 = 0x07;

// The first of the two bytes before a cell, `d1` in the documentation.
const HAS_HASHES: u8 = 0x10;
const IS_EXOTIC: u8 = 0x08;
const REF_COUNT: u8 = 0x07;
const LEVEL_SHIFT: u32 = 5;

type Result<T> = core::result::Result<T, Error>;

/// The numbers that open a bag, checked against the format.
struct Header {
    modes: Modes,
    cell_count: usize,
    cells_bytes: usize,
    root: usize,
}

/// What else the bag carries, and how long its numbers are.
struct Modes {
    index: Index,
    has_checksum: bool,
    /// The length of a count of cells and of a reference.
    number_bytes: usize,
    /// The length of a place among the bytes of the cells.
    offset_bytes: usize,
}

#[derive(Clone, Copy)]
enum Index {
    Absent,
    Plain,
    /// Each entry is doubled, and its lowest bit tells whether the cell is
    /// used more than once and so is worth keeping in a cache.
    WithCacheBits,
}

/// A place in the bytes: how many are read and which are left.
struct Cursor<'a> {
    place: usize,
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    /// If there are not enough bytes, none are taken.
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let Some((taken, rest)) = self.rest.split_at_checked(length) else {
            return Err(self.end_of_bytes(length));
        };
        self.place += length;
        self.rest = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8> {
        let Some((byte, rest)) = self.rest.split_first() else {
            return Err(self.end_of_bytes(1));
        };
        self.place += 1;
        self.rest = rest;
        Ok(*byte)
    }

    fn end_of_bytes(&self, length: usize) -> Error {
        Error::EndOfBytes {
            present: self.place + self.rest.len(),
            required: self.place.saturating_add(length),
        }
    }

    /// A number of up to 8 bytes, the highest byte first.
    fn number_u64(&mut self, length: usize) -> Result<u64> {
        let bytes = self.take(length)?;
        Ok(bytes
            .iter()
            .fold(0, |number, byte| number << 8 | u64::from(*byte)))
    }

    /// The same, for counts and places in memory.
    fn number(&mut self, length: usize) -> Result<usize> {
        usize::try_from(self.number_u64(length)?).map_err(|_| Error::UnknownHeader)
    }
}

/// Reads a bag with one root. The hash of the code is not checked: whoever
/// knows the right one has to compare it.
pub fn read(bytes: &[u8]) -> Result<Tree> {
    let mut cursor = Cursor {
        place: 0,
        rest: bytes,
    };
    let header = read_header(&mut cursor)?;
    check_size(&cursor, &header)?;
    check_checksum(&header, bytes)?;
    let index = read_index(&mut cursor, &header)?;
    let (cells, ends) = read_cells(&mut cursor, &header)?;
    check_tree(&cells)?;
    check_index(&header, &index, &ends, &cells)?;
    Ok(Tree::new(cells, CellId(header.root)))
}

/// Its numbers have no fixed length, so the lengths are read first.
fn read_header(cursor: &mut Cursor<'_>) -> Result<Header> {
    if cursor.number_u64(4) != Ok(MARK) {
        return Err(Error::NotABag);
    }
    let modes = read_modes(cursor)?;
    let cell_count = cursor.number(modes.number_bytes)?;
    let root_count = cursor.number(modes.number_bytes)?;
    let absent_count = cursor.number(modes.number_bytes)?;
    let cells_bytes = cursor.number(modes.offset_bytes)?;
    if root_count != 1 {
        return Err(Error::RootCount { count: root_count });
    }
    if absent_count != 0 {
        return Err(Error::AbsentCells {
            count: absent_count,
        });
    }
    let root = cursor.number(modes.number_bytes)?;
    if root >= cell_count {
        return Err(Error::NoSuchRoot { root });
    }
    Ok(Header {
        modes,
        cell_count,
        cells_bytes,
        root,
    })
}

/// A byte of flags with a length in its lowest bits, then another length.
fn read_modes(cursor: &mut Cursor<'_>) -> Result<Modes> {
    let flags = cursor.byte()?;
    let index = match (flags & HAS_INDEX != 0, flags & HAS_CACHE_BITS != 0) {
        (false, false) => Index::Absent,
        (true, false) => Index::Plain,
        (true, true) => Index::WithCacheBits,
        (false, true) => return Err(Error::UnknownHeader),
    };
    let has_checksum = flags & HAS_CHECKSUM != 0;
    let number_bytes = usize::from(flags & NUMBER_BYTES);
    let offset_bytes = usize::from(cursor.byte()?);
    let lengths_fit = (1..=4).contains(&number_bytes) && (1..=8).contains(&offset_bytes);
    if flags & UNUSED != 0 || !lengths_fit {
        return Err(Error::UnknownHeader);
    }
    Ok(Modes {
        index,
        has_checksum,
        number_bytes,
        offset_bytes,
    })
}

/// The header tells how long the whole bag is, so a cut one is refused before
/// its cells are read. Called when the header has just been read.
fn check_size(cursor: &Cursor<'_>, header: &Header) -> Result<()> {
    let header_bytes = cursor.place;
    let entry_bytes = match header.modes.index {
        Index::Absent => 0,
        Index::Plain | Index::WithCacheBits => header.modes.offset_bytes,
    };
    let checksum_bytes = if header.modes.has_checksum {
        CHECKSUM_BYTES
    } else {
        0
    };
    let index_bytes = header
        .cell_count
        .checked_mul(entry_bytes)
        .ok_or(Error::UnknownHeader)?;
    let required = [index_bytes, header.cells_bytes, checksum_bytes]
        .into_iter()
        .try_fold(header_bytes, usize::checked_add)
        .ok_or(Error::UnknownHeader)?;
    let present = cursor.place + cursor.rest.len();
    match present.cmp(&required) {
        Ordering::Less => Err(Error::EndOfBytes { present, required }),
        Ordering::Equal => Ok(()),
        Ordering::Greater => Err(Error::ExtraBytes {
            count: present - required,
        }),
    }
}

/// Comes before the cells: damage is then called damage, and not a strange
/// reference or a wrong length.
fn check_checksum(header: &Header, bytes: &[u8]) -> Result<()> {
    if !header.modes.has_checksum {
        return Ok(());
    }
    let (covered, last_bytes) = bytes
        .split_last_chunk::<CHECKSUM_BYTES>()
        .expect("the size of the bag is checked");
    let stated = u32::from_le_bytes(*last_bytes);
    let found = crc32c(covered);
    if stated != found {
        return Err(Error::WrongChecksum { stated, found });
    }
    Ok(())
}

/// CRC-32C, the checksum TON writes at the end of a bag.
fn crc32c(bytes: &[u8]) -> u32 {
    let mut state = u32::MAX;
    for byte in bytes {
        state ^= u32::from(*byte);
        for _ in 0..8 {
            let lowest_bit = state & 1;
            state >>= 1;
            if lowest_bit == 1 {
                state ^= CASTAGNOLI;
            }
        }
    }
    !state
}

/// One entry for each cell, as it is written. Empty if there is no index.
fn read_index(cursor: &mut Cursor<'_>, header: &Header) -> Result<Vec<usize>> {
    match header.modes.index {
        Index::Absent => Ok(Vec::new()),
        Index::Plain | Index::WithCacheBits => (0..header.cell_count)
            .map(|_| cursor.number(header.modes.offset_bytes))
            .collect(),
    }
}

/// The cells, and where each of them ends in fact.
fn read_cells(cursor: &mut Cursor<'_>, header: &Header) -> Result<(Vec<Cell>, Vec<usize>)> {
    let start = cursor.place;
    let mut cells = Vec::new();
    let mut ends = Vec::new();
    for number in 0..header.cell_count {
        cells.push(read_cell(cursor, header, number)?);
        ends.push(cursor.place - start);
    }
    let (stated, found) = (header.cells_bytes, cursor.place - start);
    if stated != found {
        return Err(Error::WrongSize { stated, found });
    }
    Ok((cells, ends))
}

/// Two bytes about the cell, its data, then the numbers of the cells it
/// refers to. Its own number is known only from its place in the bag.
fn read_cell(cursor: &mut Cursor<'_>, header: &Header, cell: usize) -> Result<Cell> {
    let d1 = cursor.byte()?;
    let d2 = cursor.byte()?;
    let ref_count = usize::from(d1 & REF_COUNT);
    if ref_count > CELL_REFS_MAX {
        return Err(Error::TooManyRefs { cell });
    }
    if d1 & HAS_HASHES != 0 {
        return Err(Error::StoredHashes { cell });
    }
    let last_byte_is_full = d2 % 2 == 0;
    let mut data = cursor.take(usize::from(d2.div_ceil(2)))?.to_vec();
    let mut bits = data.len() * 8;
    if !last_byte_is_full {
        bits -= cut_padding(&mut data).ok_or(Error::WrongPadding { cell })?;
    }
    let kind = if d1 & IS_EXOTIC == 0 {
        Kind::Ordinary
    } else {
        Kind::of_exotic(&data, bits, ref_count).ok_or(Error::WrongExotic { cell })?
    };
    let refs = (0..ref_count)
        .map(|_| cursor.number(header.modes.number_bytes).map(CellId))
        .collect::<Result<_>>()?;
    Ok(Cell {
        kind,
        level_mask: d1 >> LEVEL_SHIFT,
        data,
        bits,
        refs,
    })
}

/// If the last byte is not full, its data is followed by a one and then by
/// zeros. Clears that one and tells how many bits were not data. A byte with
/// no data at all should not have been written, so it is refused.
fn cut_padding(data: &mut [u8]) -> Option<usize> {
    let last = data.last_mut()?;
    let marker = (0..7).find(|place| *last >> place & 1 == 1)?;
    *last ^= 1 << marker;
    Some(marker + 1)
}

/// Every reference leads to a later cell, no chain of them is too long, and
/// every level follows from the cells below. Goes from the last cell to the
/// first, so the cells below are always done.
fn check_tree(cells: &[Cell]) -> Result<()> {
    let mut depths = vec![0; cells.len()];
    for (number, cell) in cells.iter().enumerate().rev() {
        let mut depth = 0;
        let mut below = 0;
        for CellId(target) in &cell.refs {
            let Some(child) = cells.get(*target).filter(|_| *target > number) else {
                return Err(Error::WrongRef {
                    cell: number,
                    target: *target,
                });
            };
            let child_depth = depths.get(*target).expect("every cell has a depth");
            depth = depth.max(child_depth + 1);
            below |= child.level_mask;
        }
        if depth > DEPTH_MAX {
            return Err(Error::TooDeep { cell: number });
        }
        if cell.level_mask != cell.kind.level_mask(&cell.data, below) {
            return Err(Error::WrongLevel { cell: number });
        }
        *depths.get_mut(number).expect("every cell has a depth") = depth;
    }
    Ok(())
}

/// Builds the index anew and compares. A bag without an index gives an empty
/// one, and there is nothing to compare.
fn check_index(header: &Header, index: &[usize], ends: &[usize], cells: &[Cell]) -> Result<()> {
    let found = ends
        .iter()
        .zip(count_uses(cells, header.root))
        .map(|(end, uses)| match header.modes.index {
            Index::Absent | Index::Plain => *end,
            Index::WithCacheBits => end * 2 + usize::from(uses > 1),
        });
    let mut pairs = index.iter().zip(found);
    match pairs.position(|(stated, found)| *stated != found) {
        Some(cell) => Err(Error::WrongIndex { cell }),
        None => Ok(()),
    }
}

/// How many times each cell is referred to. Being the root counts as one.
fn count_uses(cells: &[Cell], root: usize) -> Vec<usize> {
    let mut uses = vec![0; cells.len()];
    let refs = cells.iter().flat_map(|cell| &cell.refs);
    for CellId(target) in refs.chain([&CellId(root)]) {
        *uses.get_mut(*target).expect("the references are checked") += 1;
    }
    uses
}

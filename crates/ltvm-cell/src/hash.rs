//! The hash of a cell, by which the network knows it.
//!
//! It covers the bits of the cell and the hashes of the cells it refers to, so
//! two trees have the same hash only if they are the same:
//!
//! ```text
//! SHA-256 of   refs and kind, size    two bytes
//!              bits                   whole bytes, with the mark of the end
//!              depths of the refs     two bytes each
//!              hashes of the refs     32 bytes each
//! ```
//!
//! A cell in which a part of a tree is cut out has several hashes. None of them
//! is told here: such a cell is never run.

use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::fmt;

use crate::{
    cells::Cells,
    kind::Kind,
    tree::{Cell, CellId},
};

const IS_EXOTIC: u8 = 0x08;

/// The first 32 bits of the fractional parts of the square roots of the first
/// eight primes.
const START: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The same of the cube roots of the first 64 primes, one for each round.
const ROUNDS: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// 32 bytes that stand for a cell and all below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hash(pub [u8; 32]);

/// What a cell adds to the hash of the one above it.
#[derive(Clone, Copy)]
struct Summary {
    hash: Hash,
    depth: u16,
}

impl fmt::Display for Hash {
    /// As the log of the machine shows it.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(out, "{byte:02X}"))
    }
}

/// The hash of every cell that has only one.
pub(crate) fn find_hashes(cells: &Cells) -> BTreeMap<CellId, Hash> {
    let mut known: BTreeMap<CellId, Option<Summary>> = BTreeMap::new();
    let mut left: Vec<CellId> = (0..cells.all().len()).map(CellId).collect();
    while let Some(id) = left.pop() {
        if known.contains_key(&id) {
            continue;
        }
        let cell = cells.cell(id);
        let below = cell.refs().iter().map(|id| known.get(id).copied());
        if let Some(below) = below.collect::<Option<Vec<_>>>() {
            let below: Option<Vec<Summary>> = below.into_iter().collect();
            known.insert(id, below.and_then(|below| summary(cell, &below)));
        } else {
            // It is met again when all below it is known.
            left.push(id);
            left.extend(cell.refs().iter().filter(|id| !known.contains_key(id)));
        }
    }
    let known = known.into_iter();
    known
        .filter_map(|(id, summary)| Some((id, summary?.hash)))
        .collect()
}

/// None for a cell that has several hashes.
fn summary(cell: &Cell, below: &[Summary]) -> Option<Summary> {
    let exotic = match cell.kind() {
        Kind::Ordinary => 0,
        Kind::Library => IS_EXOTIC,
        Kind::PrunedBranch | Kind::MerkleProof | Kind::MerkleUpdate => return None,
    };
    let byte = |count: usize| u8::try_from(count).expect("a cell is small");
    // Whole bytes are counted twice, and one that is not full once.
    let size = cell.bits() / 8 + cell.bits().div_ceil(8);
    let mut bytes = vec![byte(cell.refs().len()) | exotic, byte(size)];
    bytes.extend(cell.data());
    let last_bits = cell.bits() % 8;
    if last_bits != 0
        && let Some(last) = bytes.last_mut()
    {
        *last |= 1 << (7 - last_bits);
    }
    bytes.extend(below.iter().flat_map(|below| below.depth.to_be_bytes()));
    bytes.extend(below.iter().flat_map(|below| below.hash.0));
    let depth = below.iter().map(|below| below.depth + 1).max();
    Some(Summary {
        hash: sha256(&bytes),
        depth: depth.unwrap_or(0),
    })
}

fn sha256(message: &[u8]) -> Hash {
    let bits = u64::try_from(message.len() * 8).expect("a message is short");
    let mut bytes = message.to_vec();
    bytes.push(0x80);
    bytes.resize((bytes.len() + 8).next_multiple_of(64) - 8, 0);
    bytes.extend(bits.to_be_bytes());
    let (blocks, _) = bytes.as_chunks();
    let state = blocks.iter().fold(START, mix);
    let mut hash = [0; 32];
    let words = state.iter().flat_map(|word| word.to_be_bytes());
    for (own, byte) in hash.iter_mut().zip(words) {
        *own = byte;
    }
    Hash(hash)
}

/// Mixes 64 bytes into the state, as FIPS 180-4 tells in 6.2.2.
fn mix(state: [u32; 8], block: &[u8; 64]) -> [u32; 8] {
    // The words for this round and for the 15 after it.
    let mut words = [0; 16];
    let (parts, _) = block.as_chunks();
    for (word, bytes) in words.iter_mut().zip(parts) {
        *word = u32::from_be_bytes(*bytes);
    }
    let mut mixed = state;
    for round in ROUNDS {
        let [
            word,
            second,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            tenth,
            _,
            _,
            _,
            _,
            last_but_one,
            _,
        ] = words;
        mixed = turn(mixed, word.wrapping_add(round));
        let low = second.rotate_right(7) ^ second.rotate_right(18) ^ (second >> 3);
        let high =
            last_but_one.rotate_right(17) ^ last_but_one.rotate_right(19) ^ (last_but_one >> 10);
        words.rotate_left(1);
        let [.., next] = &mut words;
        *next = word
            .wrapping_add(low)
            .wrapping_add(tenth)
            .wrapping_add(high);
    }
    for (own, before) in mixed.iter_mut().zip(state) {
        *own = own.wrapping_add(before);
    }
    mixed
}

#[expect(
    clippy::many_single_char_names,
    reason = "the names of the standard, so that the two can be compared"
)]
fn turn([a, b, c, d, e, f, g, h]: [u32; 8], word: u32) -> [u32; 8] {
    let high = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
    let chosen = (e & f) ^ (!e & g);
    let first = h.wrapping_add(high).wrapping_add(chosen).wrapping_add(word);
    let low = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
    let most = (a & b) ^ (a & c) ^ (b & c);
    let second = low.wrapping_add(most);
    [
        first.wrapping_add(second),
        a,
        b,
        c,
        d.wrapping_add(first),
        e,
        f,
        g,
    ]
}

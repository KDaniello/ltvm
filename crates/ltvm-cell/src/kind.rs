//! Kinds of cells.
//!
//! An ordinary cell holds data. An exotic one mostly holds hashes that stand
//! for cells kept elsewhere, and its first byte tells which kind it is:
//!
//! | Byte | Kind          | Data after the byte                | References |
//! |------|---------------|------------------------------------|------------|
//! | 1    | pruned branch | mask, up to 3 hashes and depths    | 0          |
//! | 2    | library       | the hash of a cell in a library    | 0          |
//! | 3    | Merkle proof  | the hash and depth of a cell       | 1          |
//! | 4    | Merkle update | the hashes and depths of two cells | 2          |
//!
//! A part may be cut out for up to three proofs, one inside another. The
//! level mask of a cell has a bit for each of the three and tells for which
//! of them something is cut out here or below. The level is the number of the
//! highest bit set. The mask is not chosen but follows from the cells below,
//! so it can be checked. A tree with nothing cut out has zero everywhere.

const HASH_BYTES: usize = 32;
const DEPTH_BYTES: usize = 2;
const LEVELS: u8 = 3;

/// What the bits of a cell mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Ordinary,
    /// Stands for a part of a tree that was cut out.
    PrunedBranch,
    /// Stands for a cell that the network keeps once for all contracts.
    Library,
    /// Names the hash of a tree whose parts may be cut out below.
    MerkleProof,
    /// The same for two trees: before a change and after it.
    MerkleUpdate,
}

impl Kind {
    #[must_use]
    pub fn is_exotic(self) -> bool {
        self != Self::Ordinary
    }

    /// The kind of an exotic cell, if its data has the shape of that kind.
    /// The hashes themselves are not checked.
    pub(crate) fn of_exotic(data: &[u8], bits: usize, ref_count: usize) -> Option<Self> {
        if bits != data.len() * 8 {
            return None;
        }
        let (kind, length, refs) = match data.first()? {
            1 => (Self::PrunedBranch, pruned_length(*data.get(1)?)?, 0),
            2 => (Self::Library, 1 + HASH_BYTES, 0),
            3 => (Self::MerkleProof, 1 + HASH_BYTES + DEPTH_BYTES, 1),
            4 => (Self::MerkleUpdate, 1 + 2 * (HASH_BYTES + DEPTH_BYTES), 2),
            _ => return None,
        };
        (data.len() == length && ref_count == refs).then_some(kind)
    }

    /// The level mask of a cell of this kind. `below` joins the masks of the
    /// cells it refers to.
    pub(crate) fn level_mask(self, data: &[u8], below: u8) -> u8 {
        match self {
            Self::Ordinary => below,
            Self::Library => 0,
            Self::PrunedBranch => *data.get(1).expect("the shape of the cell is checked"),
            Self::MerkleProof | Self::MerkleUpdate => below >> 1,
        }
    }
}

/// How many bytes a pruned branch takes: its kind, its mask, then a hash and
/// a depth for each level in the mask. A branch without levels is impossible.
fn pruned_length(level_mask: u8) -> Option<usize> {
    if level_mask == 0 || level_mask >> LEVELS != 0 {
        return None;
    }
    let hashes = (0..LEVELS).filter(|bit| level_mask >> bit & 1 == 1).count();
    Some(2 + hashes * (HASH_BYTES + DEPTH_BYTES))
}

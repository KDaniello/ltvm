//! A place in a list for every value of a function.
//!
//! A value is mostly asked for by its name, and names are numbers. They follow each
//! other almost without gaps when a contract was lifted, so a list with a place for
//! each number is found faster than any tree. Whoever writes a module by hand can name
//! a value `v2000000000`, and then the list has only places for those that are there.

use alloc::vec::Vec;

use crate::block::{Block, Value};

/// So many times more places than values are not too many.
const GAPS_MAX: usize = 8;
/// A few places are never too many.
const FEW: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Places {
    /// How long the list must be.
    count: usize,
    /// The values in the order of their places. None if the place is the name.
    sorted: Option<Vec<Value>>,
}

impl Places {
    /// For all values that are made in these blocks.
    pub(crate) fn new(blocks: &[Block]) -> Self {
        let made = blocks.iter().flat_map(Block::makes);
        let (made, last) = made.fold((0, None), |(made, last), value| {
            (made + 1, last.max(Some(value)))
        });
        let count = last.map_or(0, |last| named(last) + 1);
        if count <= made * GAPS_MAX + FEW {
            let sorted = None;
            return Self { count, sorted };
        }
        let mut sorted: Vec<Value> = blocks.iter().flat_map(Block::makes).collect();
        sorted.sort_unstable();
        sorted.dedup();
        Self {
            count: sorted.len(),
            sorted: Some(sorted),
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// None if no block makes it, but not each time.
    pub(crate) fn of(&self, value: Value) -> Option<usize> {
        match &self.sorted {
            None => Some(named(value)).filter(|place| *place < self.count),
            Some(sorted) => sorted.binary_search(&value).ok(),
        }
    }
}

fn named(value: Value) -> usize {
    usize::try_from(value.0).expect("a name takes 32 bits")
}

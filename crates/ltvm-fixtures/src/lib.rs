//! What the tests of several crates start from. Only tests may use it.
//!
//! | What it gives       | Where it is from                                    |
//! |---------------------|-----------------------------------------------------|
//! | [`contracts`]       | `fixtures/contracts`, a few with their source known |
//! | [`mainnet`]         | `fixtures/mainnet.tsv`, those that run in the network |
//! | [`module`]          | a text in the test itself                           |
//! | [`look_at_spoiled`] | contracts with something wrong in them              |

#![forbid(unsafe_code)]

mod contract;
mod spoil;

pub use contract::{Contract, contracts, for_each, mainnet, module};
pub use spoil::{Dice, look_at_spoiled, spoil};

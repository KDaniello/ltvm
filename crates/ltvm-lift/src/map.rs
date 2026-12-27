//! What every command of a contract has become in the IR, and back.
//!
//! One command can stand in several places. After a search in a dictionary the
//! same code goes on twice, once for a key that is there and once for one that
//! is not, and a call of a method goes through the code of the entry. So a place
//! in the bytecode does not tell by itself where a run was. The whole way of it
//! does, and [`Map::follow`] finds it.

use alloc::vec::Vec;

use ltvm::{BlockId, Draft, FunctionId, InstId, Module, Place, Spot};
use ltvm_asm::{BodyId, Origin, Origins};

use crate::{
    follow::{Step, follow},
    leg::{Leg, LegId, Passed},
    route::Route,
};

/// The commands behind a draft. It is good for the module that is made of that
/// very draft, and for no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    functions: Vec<Traced>,
    /// The commands that every call of a method goes through before it.
    dispatcher: Vec<Option<Origin>>,
    origins: Origins,
}

/// One function.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Traced {
    legs: Vec<Leg>,
    /// How many instructions each of its blocks has.
    sizes: Vec<usize>,
}

impl Map {
    pub(crate) fn new(
        draft: &Draft,
        legs: Vec<Vec<Leg>>,
        dispatcher: &[(BodyId, usize)],
        origins: &Origins,
    ) -> Self {
        let sizes = draft.functions.iter().map(|function| {
            let blocks = function.blocks.iter();
            blocks.map(|block| block.body.len()).collect()
        });
        let functions = legs.into_iter().zip(sizes);
        let dispatcher = dispatcher.iter();
        Self {
            functions: functions
                .map(|(legs, sizes)| Traced { legs, sizes })
                .collect(),
            dispatcher: dispatcher
                .map(|(body, command)| origins.of(*body, *command))
                .collect(),
            origins: origins.clone(),
        }
    }

    /// Everything that the command at this place has become. One that is no
    /// instruction, such as an exchange on the stack, stands before the next one,
    /// or at the start of the block it leads to. Looks through the whole contract.
    #[must_use]
    pub fn places(&self, origin: Origin) -> Vec<Place> {
        let mut places = Vec::new();
        for (function, traced) in self.functions.iter().enumerate() {
            for leg in &traced.legs {
                let here = leg.commands.iter();
                for passed in here.filter(|passed| self.origin(passed) == Some(origin)) {
                    if let Some((block, spot)) = traced.place(leg, passed) {
                        let place = Place::Block(FunctionId(function), block, spot);
                        if !places.contains(&place) {
                            places.push(place);
                        }
                    }
                }
            }
        }
        places
    }

    /// The way of a run over the module, by what the machine has told of it. The
    /// run starts at the entry.
    #[must_use]
    pub fn follow(&self, module: &Module, run: &[Step]) -> Route {
        follow(self, module, run)
    }

    pub(crate) fn leg(&self, function: FunctionId, leg: LegId) -> Option<&Leg> {
        self.functions.get(function.0)?.legs.get(leg.0)
    }

    pub(crate) fn origin(&self, passed: &Passed) -> Option<Origin> {
        self.origins.of(passed.body, passed.command?)
    }

    pub(crate) fn dispatcher(&self) -> &[Option<Origin>] {
        &self.dispatcher
    }

    /// Whether the command is one of the contract.
    pub(crate) fn knows(&self, origin: Origin) -> bool {
        let legs = self.functions.iter().flat_map(|traced| &traced.legs);
        let mut commands = legs.flat_map(|leg| &leg.commands);
        commands.any(|passed| self.origin(passed) == Some(origin))
    }
}

impl Traced {
    fn place(&self, leg: &Leg, passed: &Passed) -> Option<(BlockId, Spot)> {
        if let Some(home) = leg.home {
            let inst = home.insts + passed.insts;
            let size = self.sizes.get(home.block.0)?;
            let spot = if inst < *size {
                Spot::Inst(InstId(inst))
            } else {
                Spot::Exit
            };
            return Some((home.block, spot));
        }
        // Nothing is left of the leg, and it only leads on. Such legs can stand
        // in a circle.
        let mut leg = leg;
        for _ in &self.legs {
            leg = self.legs.get(leg.ways.first()?.0)?;
            if let Some(home) = leg.home {
                return Some((home.block, Spot::Params));
            }
        }
        None
    }
}

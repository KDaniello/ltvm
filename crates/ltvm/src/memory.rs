//! What the machine keeps besides the stack, as far as it is known at one place:
//! the storage in `c4` and the global variables in `c7`.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    vec::Vec,
};

use crate::term::{Inputs, Pool, Term, TermId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Memory {
    pub(crate) storage: TermId,
    pub(crate) globals: Globals,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Globals {
    /// The context is that of the run, and these variables are written. The
    /// others hold null.
    Kept(Rc<BTreeMap<i64, TermId>>),
    /// Anything can be in `c7`.
    Lost,
}

/// How values that come by several ways are put together.
#[derive(Clone, Copy)]
pub(crate) enum Meeting {
    /// Each way comes there once.
    Ways,
    /// Some way comes back, and brings what was made of the value itself.
    Loop,
}

impl Memory {
    /// After code that is not known.
    pub(crate) fn lost(pool: &mut Pool) -> Self {
        Self {
            storage: pool.mix(Inputs::UNKNOWN),
            globals: Globals::Lost,
        }
    }

    pub(crate) fn join(pool: &mut Pool, all: &[&Self], meeting: Meeting) -> Self {
        let globals: Vec<&Globals> = all.iter().map(|one| &one.globals).collect();
        Self {
            storage: meet(pool, all.iter().map(|one| one.storage), meeting),
            globals: Globals::join(pool, &globals, meeting),
        }
    }
}

impl Globals {
    pub(crate) fn read(&self, pool: &mut Pool, index: i64) -> TermId {
        match self {
            Self::Kept(known) => match known.get(&index) {
                Some(term) => *term,
                None => pool.add(Term::Null),
            },
            Self::Lost => pool.mix(Inputs::UNKNOWN),
        }
    }

    pub(crate) fn write(&mut self, index: i64, term: TermId) {
        if let Self::Kept(known) = self
            && known.get(&index) != Some(&term)
        {
            Rc::make_mut(known).insert(index, term);
        }
    }

    pub(crate) fn join(pool: &mut Pool, all: &[&Self], meeting: Meeting) -> Self {
        let mut kept = Vec::new();
        for one in all {
            match one {
                Self::Kept(known) => kept.push(known),
                Self::Lost => return Self::Lost,
            }
        }
        let Some((first, others)) = kept.split_first() else {
            return Self::Lost;
        };
        if others.iter().all(|other| other == first) {
            return Self::Kept(Rc::clone(first));
        }
        let indexes: BTreeSet<i64> = kept
            .iter()
            .flat_map(|known| known.keys().copied())
            .collect();
        let null = pool.add(Term::Null);
        let joined = indexes.into_iter().map(|index| {
            let terms = kept.iter().map(|known| known.get(&index).copied());
            let terms = terms.map(|term| term.unwrap_or(null));
            (index, meet(pool, terms, meeting))
        });
        Self::Kept(Rc::new(joined.collect()))
    }
}

/// What a value is that comes by several ways. In a loop the value would be made
/// of itself without end, so if it changes there, its formula is dropped at once.
pub(crate) fn meet(
    pool: &mut Pool,
    terms: impl Iterator<Item = TermId> + Clone,
    meeting: Meeting,
) -> TermId {
    let known = terms.filter(|term| *term != Pool::NEVER);
    let Some(first) = known.clone().next() else {
        return Pool::NEVER;
    };
    if known.clone().all(|term| term == first) {
        return first;
    }
    match meeting {
        Meeting::Loop => {
            let inputs = known.map(|term| pool.inputs(term));
            let inputs = inputs.fold(Inputs::NOTHING, Inputs::or);
            pool.mix(inputs)
        }
        Meeting::Ways => {
            let mut known: Vec<TermId> = known.collect();
            known.sort_unstable();
            known.dedup();
            pool.one_of(&known)
        }
    }
}

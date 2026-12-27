//! What has to be so for a run to come to some place.
//!
//! Conditions are kept in order and each once, so that two sets can be compared
//! and what is in both can be found. One condition can tell more than itself: if
//! `a & b` is not zero, then neither is `a`, nor `b`.

use alloc::{rc::Rc, vec, vec::Vec};

use ltvm_asm::{Int, arithmetic};

use crate::{
    inst::Immediate,
    term::{Pool, Term, TermId},
};

/// A number that is zero, or that is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Condition {
    pub term: TermId,
    pub is_zero: bool,
}

/// What is known at one place. Most places know the same as the one before them,
/// and share it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known(Rc<[Condition]>);

impl Known {
    pub(crate) fn nothing() -> Self {
        Self(Rc::from([]))
    }

    /// With one condition more, and all that follows from it. None if it can
    /// never be so.
    pub(crate) fn with(&self, pool: &Pool, condition: Condition) -> Option<Self> {
        let mut new = implied(pool, condition);
        for own in &new {
            if let Term::Number(number) = pool.term(own.term)
                && (*number == Int::from(0)) != own.is_zero
            {
                return None;
            }
        }
        new.retain(|own| {
            let is_number = matches!(pool.term(own.term), Term::Number(_));
            !is_number && self.0.binary_search(own).is_err()
        });
        if new.is_empty() {
            return Some(self.clone());
        }
        new.extend(self.0.iter());
        new.sort_unstable();
        Some(Self(new.into()))
    }

    /// What holds on every one of several ways.
    pub(crate) fn common<'a>(mut ways: impl Iterator<Item = &'a Self> + Clone) -> Self {
        let Some(first) = ways.next() else {
            return Self::nothing();
        };
        if ways.clone().all(|other| Rc::ptr_eq(&other.0, &first.0)) {
            return first.clone();
        }
        let is_common = |own: &&Condition| {
            let mut others = ways.clone();
            others.all(|other| other.0.binary_search(own).is_ok())
        };
        Self(first.0.iter().filter(is_common).copied().collect())
    }

    pub(crate) fn list(&self) -> &[Condition] {
        &self.0
    }
}

/// The condition itself and those that hold if it does. Each of these is true
/// of any numbers, not only of `0` and `-1`.
fn implied(pool: &Pool, condition: Condition) -> Vec<Condition> {
    let mut all = Vec::new();
    let mut left = vec![condition];
    while let Some(condition) = left.pop() {
        if all.contains(&condition) {
            continue;
        }
        all.push(condition);
        let Term::Result {
            op,
            immediates,
            args,
            ..
        } = pool.term(condition.term)
        else {
            continue;
        };
        let is_zero = condition.is_zero;
        let with_zero = immediates.as_slice() == [Immediate::Number(Int::from(0))];
        let below = if *op == arithmetic::AND && !is_zero || *op == arithmetic::OR && is_zero {
            Some(is_zero)
        } else if *op == arithmetic::EQINT && with_zero {
            Some(!is_zero)
        } else if *op == arithmetic::NEQINT && with_zero {
            Some(is_zero)
        } else if *op == arithmetic::NOT && is_zero {
            Some(false)
        } else {
            None
        };
        if let Some(is_zero) = below {
            left.extend(args.iter().map(|term| Condition {
                term: *term,
                is_zero,
            }));
        }
    }
    all
}

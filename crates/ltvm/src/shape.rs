//! What is known of one value while the types are being found.
//!
//! A tuple is worth a look inside: contracts keep their storage in one, and all
//! that comes out of it would be unknown otherwise. One level is followed. What
//! lies in a tuple that itself lies in a tuple can be anything.

use alloc::{vec, vec::Vec};

use ltvm_asm::{Op, Type, context, tuple};

/// Of what kind a value can be, and what it holds if it is a tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    kind: Type,
    fields: Fields,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Fields {
    /// No tuple has come here yet.
    Nothing,
    /// Every tuple that comes here has so many fields, and they are of these
    /// kinds.
    Known(Vec<Type>),
    Any,
}

impl Shape {
    pub(crate) const NEVER: Self = Self {
        kind: Type::NEVER,
        fields: Fields::Nothing,
    };

    /// A value of which only the kind is known.
    pub(crate) fn new(kind: Type) -> Self {
        let has_tuple = kind.and(Type::TUPLE) != Type::NEVER;
        let fields = if has_tuple {
            Fields::Any
        } else {
            Fields::Nothing
        };
        Self { kind, fields }
    }

    pub(crate) fn kind(&self) -> Type {
        self.kind
    }

    /// Adds all that the other one can be. Tells whether that is anything new.
    pub(crate) fn join(&mut self, other: &Self) -> bool {
        let kind = self.kind.or(other.kind);
        let is_new = kind != self.kind;
        self.kind = kind;
        let fields = match (&mut self.fields, &other.fields) {
            (_, Fields::Nothing) | (Fields::Any, _) => return is_new,
            (Fields::Known(own), Fields::Known(others)) if own.len() == others.len() => {
                let mut is_new = is_new;
                for (own, other) in own.iter_mut().zip(others) {
                    is_new |= own.or(*other) != *own;
                    *own = own.or(*other);
                }
                return is_new;
            }
            (Fields::Known(_), Fields::Known(_)) | (_, Fields::Any) => Fields::Any,
            (Fields::Nothing, Fields::Known(_)) => other.fields.clone(),
        };
        self.fields = fields;
        true
    }

    fn tuple(fields: Vec<Type>) -> Self {
        Self {
            kind: Type::TUPLE,
            fields: Fields::Known(fields),
        }
    }

    fn fields(&self) -> Option<&[Type]> {
        match &self.fields {
            Fields::Known(fields) => Some(fields),
            Fields::Nothing | Fields::Any => None,
        }
    }
}

/// What an instruction gives that puts a tuple together or takes one apart.
/// `index` is the number of the field, if the instruction works with one. None if
/// the table tells as much.
pub(crate) fn tuple_results(
    op: Op,
    args: impl Fn() -> Vec<Shape>,
    index: Option<usize>,
    results: usize,
) -> Option<Vec<Shape>> {
    if [context::BALANCE, context::INCOMINGVALUE].contains(&op) {
        return Some(vec![Shape::tuple(vec![Type::INT, Type::DICT])]);
    }
    if op == tuple::TUPLE {
        let kinds = args().iter().map(Shape::kind).collect();
        return Some(vec![Shape::tuple(kinds)]);
    }
    if [tuple::SETINDEX, tuple::SETINDEXVAR, tuple::TPUSH].contains(&op) {
        let args = args();
        let (first, rest) = args.split_first()?;
        let (mut fields, kind) = (first.fields()?.to_vec(), rest.first()?.kind());
        if op == tuple::TPUSH {
            fields.push(kind);
        } else {
            *fields.get_mut(index?)? = kind;
        }
        return Some(vec![Shape::tuple(fields)]);
    }
    let reads = [
        tuple::UNTUPLE,
        tuple::UNPACKFIRST,
        tuple::INDEX,
        tuple::INDEXVAR,
        tuple::LAST,
    ];
    if !reads.contains(&op) {
        return None;
    }
    let args = args();
    let fields = args.first()?.fields()?;
    let taken = if [tuple::UNTUPLE, tuple::UNPACKFIRST].contains(&op) {
        fields.get(..results)?.to_vec()
    } else if op == tuple::LAST {
        vec![*fields.last()?]
    } else {
        vec![*fields.get(index?)?]
    };
    Some(taken.into_iter().map(Shape::new).collect())
}

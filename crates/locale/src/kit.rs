//! What a crate's sentences are made of, for the module its build script writes ([`sentences!`](crate::sentences)): each
//! is a [`Phrase`], which no reader has read yet.

use std::ops::Deref;

pub use design::sentence::{Line, Number, Pack, Written};

use crate::{Phrase, Text};

pub type Words = Phrase;
pub type Sentence = Phrase;

/// What stands in a sentence's `{name}`: a text, a sentence of the app's own, said to whoever reads the whole, or what
/// was [`Said`] already.
pub trait Shown {
    fn held(&self) -> Held;
}

impl<T: std::fmt::Display> Shown for T {
    fn held(&self) -> Held {
        Held::Text(self.to_string().into())
    }
}

impl Shown for &Phrase {
    fn held(&self) -> Held {
        Held::Phrase((*self).clone())
    }
}

impl Shown for &&Phrase {
    fn held(&self) -> Held {
        Held::Phrase((**self).clone())
    }
}

impl Shown for Said<'_> {
    fn held(&self) -> Held {
        Held::Said(self.0.clone())
    }
}

/// [`crate::Words`] in a sentence. Printed they are a text like any, which does not tell whether a network worded it.
pub struct Said<'a>(&'a crate::Words);

/// A value where `phrase!` gives it to a sentence, told apart by its type alone: the compiler takes `given` here, which
/// answers [`Said`] for [`crate::Words`], before the one of [`Plain`], which answers any other value as it is.
pub struct Value<'a, T: ?Sized>(Plain<'a, T>);

pub struct Plain<'a, T: ?Sized>(&'a T);

impl<'a, T: ?Sized> Value<'a, T> {
    pub const fn of(value: &'a T) -> Self {
        Self(Plain(value))
    }
}

impl<'a> Value<'a, crate::Words> {
    pub const fn given(&self) -> Said<'a> {
        Said(self.0.0)
    }
}

impl<'a> Value<'_, &'a crate::Words> {
    pub const fn given(&self) -> Said<'a> {
        Said(self.0.0)
    }
}

impl<'a, T: ?Sized> Deref for Value<'a, T> {
    type Target = Plain<'a, T>;

    fn deref(&self) -> &Plain<'a, T> {
        &self.0
    }
}

impl<'a, T: ?Sized> Plain<'a, T> {
    pub const fn given(&self) -> &'a T {
        self.0
    }
}

/// A value as a sentence is given it.
pub enum Given<'a> {
    Shown(&'a dyn Shown),
    Number(u64),
}

/// A value as a [`Phrase`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    Text(Text),
    Phrase(Phrase),
    Said(crate::Words),
    Number(u64),
}

pub fn said_with(line: Line, values: &[(&'static str, Given)]) -> Phrase {
    let held = |(name, given): &(&'static str, Given)| match given {
        Given::Shown(shown) => (*name, shown.held()),
        Given::Number(number) => (*name, Held::Number(*number)),
    };
    Phrase::with(line, values.iter().map(held).collect())
}

//! What a crate's sentences are made of, for the module its build script writes ([`sentences!`](crate::sentences)): each
//! is a [`Phrase`], which no reader has read yet.

pub use design::sentence::{Line, Number, Pack, Written};

use crate::{Phrase, Text};

pub type Words = Phrase;
pub type Sentence = Phrase;

/// What stands in a sentence's `{name}`: a text, or a sentence of the app's own, said to whoever reads the whole.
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
    Number(u64),
}

pub fn said_with(line: Line, values: &[(&'static str, Given)]) -> Phrase {
    let held = |(name, given): &(&'static str, Given)| match given {
        Given::Shown(shown) => (*name, shown.held()),
        Given::Number(number) => (*name, Held::Number(*number)),
    };
    Phrase::with(line, values.iter().map(held).collect())
}

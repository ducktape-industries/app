//! What is said before its reader is known: a sentence and its values, kept until it is drawn.

use std::collections::BTreeMap;

use design::sentence::{Given, Line};
use serde::{Deserialize, Serialize};

use crate::kit::Held;
use crate::{BRINGS, Text, Tongue, Words};

/// The app's words where no reader is at hand: a constant, a state, a kept notice, a refusal on its way to a window.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Phrase(Says);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Says {
    AsIs(Text),
    Sentence(Line, Vec<(&'static str, Held)>),
    Joined(Vec<Phrase>, &'static str),
    /// What was said in each language the app brought when it was put on the disk, by the language's tag.
    Kept(BTreeMap<String, String>),
}

impl Default for Phrase {
    fn default() -> Self {
        Self::as_is("")
    }
}

impl Phrase {
    pub const fn of(line: Line) -> Self {
        Self(Says::Sentence(line, Vec::new()))
    }

    pub(crate) fn with(line: Line, held: Vec<(&'static str, Held)>) -> Self {
        Self(Says::Sentence(line, held))
    }

    /// Text that is no word of the app's, the same for every reader.
    pub fn as_is(text: impl Into<Text>) -> Self {
        Self(Says::AsIs(text.into()))
    }

    /// Sentences that each stand whole, one after another.
    pub fn joined(said: impl IntoIterator<Item = Phrase>, between: &'static str) -> Self {
        Self(Says::Joined(said.into_iter().collect(), between))
    }

    pub fn is_empty(&self) -> bool {
        self.0 == Says::AsIs(Text::default())
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What it says to the reader `tongue` is for.
    pub fn said(&self, tongue: Tongue) -> Words {
        Words::said(match &self.0 {
            Says::AsIs(text) => text.clone(),
            Says::Sentence(line, held) => sentence(*line, held, tongue),
            Says::Joined(said, between) => {
                Words::joined(said.iter().map(|said| said.said(tongue)), between).into()
            }
            Says::Kept(said) => {
                let said = [tongue, Tongue::ENGLISH].map(|tongue| said.get(tongue.language()));
                said.into_iter()
                    .flatten()
                    .next()
                    .cloned()
                    .unwrap_or_default()
                    .into()
            }
        })
    }

    /// What it says in a log.
    pub fn english(&self) -> Words {
        self.said(Tongue::ENGLISH)
    }
}

fn sentence(line: Line, held: &[(&'static str, Held)], tongue: Tongue) -> Text {
    let said = |held: &Held| match held {
        Held::Text(text) => Some(text.clone()),
        Held::Phrase(phrase) => Some(phrase.said(tongue).into()),
        Held::Number(_) => None,
    };
    let said: Vec<Option<Text>> = held.iter().map(|(_, held)| said(held)).collect();
    let given = held
        .iter()
        .zip(&said)
        .filter_map(|((name, held), said)| match (held, said) {
            (Held::Number(number), _) => Some((*name, Given::Number(*number))),
            (_, Some(said)) => Some((*name, Given::Shown(said))),
            _ => None,
        });
    tongue.line(line, &given.collect::<Vec<_>>())
}

/// One value for each language the app brings, for a card or a list made of many sentences; a network words none of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InEach<T>([T; BRINGS.len()]);

impl<T> InEach<T> {
    pub fn made(make: impl Fn(Tongue) -> T) -> Self {
        Self(BRINGS.map(|tag| make(Tongue::brought(tag))))
    }

    pub fn said(&self, tongue: Tongue) -> &T {
        let at = BRINGS.iter().position(|tag| *tag == tongue.language());
        &self.0[at.unwrap_or_default()]
    }

    pub fn change(&mut self, change: impl Fn(Tongue, &mut T)) {
        for (tag, value) in BRINGS.into_iter().zip(&mut self.0) {
            change(Tongue::brought(tag), value);
        }
    }
}

impl Serialize for Phrase {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let said = BRINGS.map(|tag| (tag, self.said(Tongue::brought(tag))));
        serializer.collect_map(said)
    }
}

impl<'de> Deserialize<'de> for Phrase {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let said = BTreeMap::<String, String>::deserialize(deserializer)?;
        let mut texts = said.values();
        let first = texts.next().cloned().unwrap_or_default();
        Ok(match texts.all(|text| *text == first) {
            true => Self::as_is(first),
            false => Self(Says::Kept(said)),
        })
    }
}

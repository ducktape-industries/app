//! What is said before its reader is known: a sentence and its values, or a text a view's manifest shows, kept until it
//! is drawn.

use std::collections::BTreeMap;
use std::sync::Arc;

use design::sentence::{Given, Line};
use serde::{Deserialize, Serialize};

use crate::kit::Held;
use crate::{BRINGS, Text, Tongue, Words, speaks};

/// The app's words where no reader is at hand: a constant, a state, a kept notice, a refusal on its way to a window.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Phrase(Says);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Says {
    AsIs(Text),
    Sentence(Line, Vec<(&'static str, Held)>),
    Joined(Vec<Phrase>, &'static str),
    Shown(Text, Arc<InPack>),
    Alike(Vec<Phrase>),
    /// What was said in each language the app brought when it was put on the disk, by the language's tag.
    Kept(BTreeMap<String, String>),
}

/// A text of a view's manifest in the pack that has it: `chain` is the view's network, `of` and `name` are what a network
/// knows the pack and the sentence by, and `lines` what the view itself brings, by each language's tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InPack {
    pub chain: String,
    pub of: String,
    pub name: String,
    pub lines: Vec<(String, String)>,
}

impl InPack {
    pub(crate) fn line(&self, language: &str) -> Option<&str> {
        let (_, line) = (self.lines.iter()).find(|(tag, _)| speaks(tag, language))?;
        Some(line)
    }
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

    /// What a view's manifest shows, `english` for who asks by it, and in each language as `pack` has it. A manifest
    /// that says it in no other gives none.
    pub fn shown(english: impl Into<Text>, pack: Option<InPack>) -> Self {
        let english = english.into();
        match pack {
            Some(pack) => Self(Says::Shown(english, Arc::new(pack))),
            None => Self::as_is(english),
        }
    }

    pub fn alike(said: impl IntoIterator<Item = Phrase>) -> Self {
        Self(Says::Alike(said.into_iter().collect()))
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
        let (said, own) = (Words::said(self.text(tongue)), tongue.asking());
        match tongue == own {
            true => said,
            false => said.beside(&self.text(own)),
        }
    }

    fn text(&self, tongue: Tongue) -> Text {
        match &self.0 {
            Says::AsIs(text) => text.clone(),
            Says::Sentence(line, held) => sentence(*line, held, tongue),
            Says::Joined(said, between) => {
                let said: Vec<Text> = said.iter().map(|said| said.text(tongue)).collect();
                said.join(between).into()
            }
            Says::Shown(english, pack) => {
                (tongue.shown(pack, english)).unwrap_or_else(|| english.clone())
            }
            Says::Alike(said) => {
                let says_other_than =
                    |own: Tongue| (said.iter()).find(move |one| one.text(tongue) != one.text(own));
                let first = says_other_than(tongue.asking())
                    .or_else(|| says_other_than(Tongue::ENGLISH))
                    .or(said.first());
                first.map(|one| one.text(tongue)).unwrap_or_default()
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
        }
    }

    /// Each text it can be read as, whatever language its reader has: in those the app brings, and for a text a view's
    /// manifest shows in those the view brings as well.
    pub fn in_any_language(&self) -> Vec<Text> {
        let read = BRINGS.into_iter();
        let read = read.map(|tag| self.text(Tongue::brought(tag)));
        let brought = match &self.0 {
            Says::Shown(_, pack) => pack.lines.as_slice(),
            _ => &[],
        };
        let brought = brought.iter().map(|(_, line)| line.clone().into());
        read.chain(brought).collect()
    }

    /// What it says in a log, and what a view's name, its group and what it makes are known and asked for by.
    pub fn english(&self) -> Words {
        self.said(Tongue::ENGLISH)
    }

    /// What it says to the reader `tongue` is for, where that is not its English.
    pub fn translated(&self, tongue: Tongue) -> Option<Words> {
        Some(self.said(tongue)).filter(|said| *said != self.english().as_str())
    }
}

/// What stands in a sentence no network may word is said in none's words either, a program's name in a question the person
/// answers among them, and said already or not.
fn sentence(line: Line, held: &[(&'static str, Held)], tongue: Tongue) -> Text {
    let own = tongue.asking();
    let within = if line.is_open { tongue } else { own };
    let said = |held: &Held| match held {
        Held::Text(text) => Some(text.clone()),
        Held::Phrase(phrase) => Some(phrase.text(within)),
        Held::Said(words) if within == own => Some(words.own().to_owned().into()),
        Held::Said(words) => Some(words.clone().into()),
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
/// What holds one is as large with one language as with ten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InEach<T>(Box<[T]>);

impl<T: Default> Default for InEach<T> {
    fn default() -> Self {
        Self::made(|_| T::default())
    }
}

impl<T> InEach<T> {
    pub fn made(make: impl Fn(Tongue) -> T) -> Self {
        let each = BRINGS.into_iter().map(|tag| make(Tongue::brought(tag)));
        Self(each.collect())
    }

    pub fn said(&self, tongue: Tongue) -> &T {
        let at = BRINGS.iter().position(|tag| *tag == tongue.language());
        &self.0[at.unwrap_or_default()]
    }

    pub fn change(&mut self, change: impl Fn(Tongue, &mut T)) {
        for (tag, value) in BRINGS.into_iter().zip(self.0.iter_mut()) {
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

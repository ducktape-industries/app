//! What is said before its reader is known: kept in every language until it is drawn.

use crate::{Text, Tongue, Words};
use serde::{Deserialize, Serialize};

/// One value for each language the app speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Both<T> {
    english: T,
    korean: T,
}

/// The app's words where no reader is at hand: a state, a kept notice, a refusal on its way to a window.
pub type Phrase = Both<Words>;

impl<T> Both<T> {
    pub const fn new(english: T, korean: T) -> Self {
        Self { english, korean }
    }

    pub fn each(make: impl Fn(Tongue) -> T) -> Self {
        Self::new(make(Tongue::English), make(Tongue::Korean))
    }

    pub fn change(&mut self, change: impl Fn(Tongue, &mut T)) {
        change(Tongue::English, &mut self.english);
        change(Tongue::Korean, &mut self.korean);
    }

    pub fn of(&self, tongue: Tongue) -> &T {
        match tongue {
            Tongue::English => &self.english,
            Tongue::Korean => &self.korean,
        }
    }
}

impl Both<&'static str> {
    pub fn said(self, tongue: Tongue) -> Words {
        tongue.says(self.english, self.korean)
    }
}

impl From<Both<&'static str>> for Phrase {
    fn from(both: Both<&'static str>) -> Self {
        phrase(both.english, both.korean)
    }
}

impl Phrase {
    /// Text that is no word of the app's, the same for every reader.
    pub fn as_is(text: impl Into<Text>) -> Self {
        let words = Words::as_is(text);
        Self::new(words.clone(), words)
    }

    pub fn is_empty(&self) -> bool {
        self.english.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

pub fn phrase(english: impl Into<Text>, korean: impl Into<Text>) -> Phrase {
    Phrase::new(Words::said(english.into()), Words::said(korean.into()))
}

#[derive(Serialize, Deserialize)]
struct Kept {
    en: String,
    ko: String,
}

impl Serialize for Phrase {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let kept = Kept {
            en: self.english.to_string(),
            ko: self.korean.to_string(),
        };
        kept.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Phrase {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let kept = Kept::deserialize(deserializer)?;
        Ok(phrase(kept.en, kept.ko))
    }
}

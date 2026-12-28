//! The language the app says its words in, for the reader it is on the screen of.

use std::sync::{PoisonError, RwLock};

use design::sentence::{Line, Value};

use crate::{InPack, Text, network};

include!(concat!(env!("OUT_DIR"), "/brings.rs"));

/// A reader's language, and the network's words for it where the app brings none. Equal to another only where every
/// sentence says the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tongue {
    language: &'static str,
    put: Option<u64>,
}

impl Default for Tongue {
    fn default() -> Self {
        Self::ENGLISH
    }
}

/// Whether words written in `tag` are for who wants `wanted`, two tags matched as a view matches its reader's
/// (`view_wire::locale::pick`): by their first part.
pub fn speaks(tag: &str, wanted: &str) -> bool {
    let [tag, wanted] = [tag, wanted].map(|tag| tag.split(['-', '_']).next().unwrap_or_default());
    tag.eq_ignore_ascii_case(wanted)
}

impl Tongue {
    pub const ENGLISH: Self = Self {
        language: BRINGS[0],
        put: None,
    };

    pub(crate) const fn put(language: &'static str, revision: u64) -> Self {
        Self {
            language,
            put: Some(revision),
        }
    }

    /// `tag` in the app's own words, or English where it brings none for it.
    pub fn brought(tag: &str) -> Self {
        Self::found(tag).unwrap_or(Self::ENGLISH)
    }

    fn found(tag: &str) -> Option<Self> {
        let language = BRINGS.into_iter().find(|brought| speaks(brought, tag))?;
        Some(Self {
            language,
            put: None,
        })
    }

    /// The same language in the app's own words alone, English where it brings none: what asks a person's yes is said in
    /// it, down to its Close and the names of its rows, so no network words any of it.
    pub fn asking(self) -> Self {
        Self::brought(self.language)
    }

    /// `english`, or `korean` to who reads it: what a screen on its way out of the app still says in place, until it goes
    /// (`bare::IN_PLACE`).
    pub fn says(self, english: impl Into<Text>, korean: impl Into<Text>) -> crate::Words {
        crate::Words::said(match self.language {
            "ko" => korean.into(),
            _ => english.into(),
        })
    }

    pub const fn language(self) -> &'static str {
        self.language
    }

    /// The first of a reader's languages (tags, most wanted first) that the app brings or a network has put its words
    /// in, else English.
    pub fn among<T: AsRef<str>>(wanted: impl IntoIterator<Item = T>) -> Self {
        let spoken = |tag: T| {
            let brought = Self::found(tag.as_ref());
            brought.or_else(|| network::tongue(tag.as_ref()))
        };
        wanted.into_iter().find_map(spoken).unwrap_or_default()
    }

    /// Those of a reader's languages that come before any the app brings: what it would say a network's words in.
    pub fn wanted(languages: &[String]) -> &[String] {
        let end = (languages.iter()).position(|tag| Self::found(tag).is_some());
        &languages[..end.unwrap_or(languages.len())]
    }

    pub(crate) fn line(self, line: Line, values: &[Value]) -> Text {
        let put = self.put.and_then(|_| network::said(line, values));
        put.map_or_else(|| line.brought(self.language, values), Text::from)
    }

    /// `english` of a view's manifest in this language, where the network or the view has it.
    pub(crate) fn shown(self, pack: &InPack, english: &str) -> Option<Text> {
        let put = self.put.and_then(|_| network::shown(pack, english));
        let brought = || pack.line(self.language).map(str::to_owned);
        put.or_else(brought).map(Text::from)
    }
}

/// The language the app speaks, for words said where no window is at hand: English until it is told.
pub struct Spoken(RwLock<Tongue>);

impl Default for Spoken {
    fn default() -> Self {
        Self::new()
    }
}

impl Spoken {
    pub const fn new() -> Self {
        Self(RwLock::new(Tongue::ENGLISH))
    }

    pub fn tell(&self, tongue: Tongue) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = tongue;
    }

    pub fn now(&self) -> Tongue {
        *self.0.read().unwrap_or_else(PoisonError::into_inner)
    }
}

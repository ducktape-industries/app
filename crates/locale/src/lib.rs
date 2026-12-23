//! The app's own words in every language it speaks. A label, a notice or a sheet takes [`Words`] or a
//! [`Phrase`], and neither is made from a bare string: whoever writes one gives each language, or says with
//! `as_is` that the text is no word of the app's (a name, a number, an answer someone else wrote).

mod phrase;
#[cfg(feature = "ui")]
mod reader;
mod told;
mod words;

pub use phrase::{Both, Phrase, phrase};
#[cfg(feature = "ui")]
pub use reader::{Languages, languages};
pub use told::{Told, told};
pub use words::Words;

/// A text as a language's words are given.
pub type Text = std::borrow::Cow<'static, str>;

/// A language the app speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tongue {
    #[default]
    English,
    Korean,
}

impl Tongue {
    pub fn tag(self) -> &'static str {
        match self {
            Tongue::English => "en",
            Tongue::Korean => "ko",
        }
    }

    /// The first of a reader's languages (tags, most wanted first) the app speaks, matched as a view
    /// matches it (`view_wire::locale::pick`).
    pub fn among<T: AsRef<str>>(wanted: impl IntoIterator<Item = T>) -> Self {
        let spoken = |tag: T| {
            let language = tag.as_ref().split(['-', '_']).next()?;
            [Tongue::English, Tongue::Korean]
                .into_iter()
                .find(|tongue| tongue.tag().eq_ignore_ascii_case(language))
        };
        wanted.into_iter().find_map(spoken).unwrap_or_default()
    }

    pub fn says(self, english: impl Into<Text>, korean: impl Into<Text>) -> Words {
        Words::said(match self {
            Tongue::English => english.into(),
            Tongue::Korean => korean.into(),
        })
    }
}

#[cfg(test)]
mod bare;

#[cfg(test)]
mod tests {
    use super::Tongue;

    #[test]
    fn the_app_picks_the_language_its_views_do() {
        let readers: [&[&str]; 8] = [
            &[],
            &["fr"],
            &["fr-FR", "ko-KR", "en"],
            &["en_US", "ko"],
            &["KO"],
            &["ko-Kore-KR", "en-GB"],
            &["", "ko"],
            &["kok", "en", "ko"],
        ];
        for wanted in readers {
            let tags: Vec<String> = wanted.iter().map(|tag| (*tag).to_owned()).collect();
            let view = view_wire::locale::pick(&tags, "en", &["ko"]);
            assert_eq!(Tongue::among(wanted).tag(), view, "{wanted:?}");
        }
    }
}

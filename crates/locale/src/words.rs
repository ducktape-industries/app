//! Words in the reader's language, ready to be drawn, named or read out.

use crate::Text;

/// What the app shows a reader, in that reader's language. Two are the same only where they are without a network's
/// words too, so what is asked of what is read, like whether a text says it again, is asked of the text.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Words {
    text: Text,
    /// The same without a network's words, where it reads otherwise.
    own: Option<Box<str>>,
}

impl Words {
    pub(crate) fn said(text: Text) -> Self {
        Self { text, own: None }
    }

    pub(crate) fn beside(self, own: &str) -> Self {
        let own = (*own != self.text).then(|| own.into());
        Self { own, ..self }
    }

    /// What it says without a network's words, which is all a sentence no network may word says of it.
    pub(crate) fn own(&self) -> &str {
        self.own.as_deref().unwrap_or(&self.text)
    }

    /// Text that is no word of the app's: a name, a number, an answer someone else wrote.
    pub fn as_is(text: impl Into<Text>) -> Self {
        Self::said(text.into())
    }

    pub fn joined(said: impl IntoIterator<Item = Words>, between: &str) -> Self {
        let said: Vec<Words> = said.into_iter().collect();
        let each =
            |read: fn(&Words) -> &str| said.iter().map(read).collect::<Vec<_>>().join(between);
        Self::said(each(Words::as_str).into()).beside(&each(Words::own))
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl std::ops::Deref for Words {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<str> for Words {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.text)
    }
}

impl serde::Serialize for Words {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl From<Words> for Text {
    fn from(words: Words) -> Self {
        words.text
    }
}

impl From<Words> for String {
    fn from(words: Words) -> Self {
        words.text.into_owned()
    }
}

impl PartialEq<str> for Words {
    fn eq(&self, text: &str) -> bool {
        self.text == text
    }
}

impl PartialEq<&str> for Words {
    fn eq(&self, text: &&str) -> bool {
        self.text == *text
    }
}

impl PartialEq<Words> for &str {
    fn eq(&self, words: &Words) -> bool {
        words.text == *self
    }
}

#[cfg(feature = "ui")]
mod ui {
    use super::Words;
    use gpui_kit::{IntoElement, SharedString};

    impl From<Words> for SharedString {
        fn from(words: Words) -> Self {
            match words.text {
                std::borrow::Cow::Borrowed(text) => SharedString::new_static(text),
                std::borrow::Cow::Owned(text) => SharedString::from(text),
            }
        }
    }

    impl IntoElement for Words {
        type Element = SharedString;

        fn into_element(self) -> SharedString {
            self.into()
        }
    }
}

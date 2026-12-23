//! Words in the reader's language, ready to be drawn, named or read out.

use crate::Text;

/// What the app shows a reader, in that reader's language.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Words(Text);

impl Words {
    pub(crate) fn said(text: Text) -> Self {
        Self(text)
    }

    /// Text that is no word of the app's: a name, a number, an answer someone else wrote.
    pub fn as_is(text: impl Into<Text>) -> Self {
        Self(text.into())
    }

    pub fn joined(said: impl IntoIterator<Item = Words>, between: &str) -> Self {
        let said: Vec<Words> = said.into_iter().collect();
        Self(said.join(between).into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for Words {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Words {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Words {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.0)
    }
}

impl serde::Serialize for Words {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl From<Words> for Text {
    fn from(words: Words) -> Self {
        words.0
    }
}

impl From<Words> for String {
    fn from(words: Words) -> Self {
        words.0.into_owned()
    }
}

impl PartialEq<str> for Words {
    fn eq(&self, text: &str) -> bool {
        self.0 == text
    }
}

impl PartialEq<&str> for Words {
    fn eq(&self, text: &&str) -> bool {
        self.0 == *text
    }
}

impl PartialEq<Words> for &str {
    fn eq(&self, words: &Words) -> bool {
        words.0 == *self
    }
}

#[cfg(feature = "ui")]
mod ui {
    use super::Words;
    use gpui_kit::{IntoElement, SharedString};

    impl From<Words> for SharedString {
        fn from(words: Words) -> Self {
            match words.0 {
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

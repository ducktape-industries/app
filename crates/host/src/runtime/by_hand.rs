//! The web addresses the person's own hand gave a view and `link.page` did not read yet: it reads
//! those alone, and each once. A click or Enter gives the ones they put in the view's fields, and the
//! paste key the ones on the clipboard as the view then reads it. No other key gives any, or each
//! address half typed would be one more for the view to choose from.
//!
//! An address is settled here, whole, and cut as a message's reader cuts one. What a view of this app
//! put on the clipboard is no word of the person's, or a view could write an address at one press and
//! have it read at the next; the clipboard itself says who wrote it, since it outlives the app.
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, Mutex};

#[cfg(feature = "ui")]
use gpui_kit::{ClipboardItem, ClipboardString};

#[cfg(feature = "ui")]
const BY_A_VIEW: &str = "copied by a view of ducktape";

type Unread = Arc<Mutex<BTreeSet<String>>>;

/// What a press or key gives a view of the person's addresses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Gives {
    pub fields: bool,
    pub clipboard: bool,
}

impl Gives {
    pub(crate) const THE_FIELDS: Self = Self {
        fields: true,
        clipboard: false,
    };

    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            fields: self.fields | other.fields,
            clipboard: self.clipboard | other.clipboard,
        }
    }
}

/// The `https://` addresses in a text, each beside where the word it stands in is.
pub(crate) fn addresses(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut next = 0;
    let words = text.split_inclusive(char::is_whitespace).map(move |word| {
        let start = next;
        next += word.len();
        let word = word.trim_end();
        (start..start + word.len(), word)
    });
    words.filter_map(|(at, word)| {
        let run = &word[word.find("https://")?..];
        Some((at, &run[..ducklink::bare_end(run)]))
    })
}

#[cfg(feature = "ui")]
pub(super) fn copied(text: String) -> ClipboardItem {
    ClipboardItem::new_string_with_json_metadata(text, BY_A_VIEW)
}

/// Where the addresses of one read of the clipboard go: nowhere, unless the paste key asked for it.
pub(super) struct Pasted(Option<Unread>);

impl Pasted {
    #[cfg(feature = "ui")]
    pub(super) fn handed(&self, words: &ClipboardString) {
        let by_a_view = words.metadata_json::<String>().as_deref() == Some(BY_A_VIEW);
        if let Some(unread) = self.0.as_ref().filter(|_| !by_a_view) {
            let held = addresses(words.text()).map(|(_, address)| address.to_owned());
            super::lock(unread).extend(held);
        }
    }
}

#[derive(Default)]
pub(super) struct ByHand {
    unread: Unread,
    pastes: bool,
}

impl ByHand {
    pub(super) fn given(&mut self, in_fields: Vec<String>, pastes: bool) {
        super::lock(&self.unread).extend(in_fields);
        self.pastes = pastes;
    }

    pub(super) fn pasted(&mut self) -> Pasted {
        let pastes = std::mem::take(&mut self.pastes);
        Pasted(pastes.then(|| self.unread.clone()))
    }

    /// Whether the person gave this address and it was not read yet, which it now is.
    #[cfg(feature = "page-reader")]
    pub(super) fn spends(&mut self, address: &str) -> bool {
        super::lock(&self.unread).remove(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_cut_as_a_message_cuts_its_link() {
        let text = "see (https://a.example/b?c=d), [it](https://a.example/it).\nhttp://a.example https://a.example/Foo_(bar)";
        let cut: Vec<&str> = addresses(text).map(|(_, address)| address).collect();
        assert_eq!(
            cut,
            [
                "https://a.example/b?c=d",
                "https://a.example/it",
                "https://a.example/Foo_(bar)"
            ]
        );
        for (word, address) in addresses(text) {
            assert!(text[word].contains(address));
        }
    }

    #[cfg(feature = "page-reader")]
    #[test]
    fn an_address_given_is_read_once_and_only_whole() {
        let mut view = ByHand::default();
        let page = "https://example.com/a?b=c";
        assert!(!view.spends(page));
        view.given(vec![page.to_owned()], false);
        assert!(!view.spends("https://example.com/a"), "a part of it");
        view.given(Vec::new(), false);
        assert!(view.spends(page));
        assert!(!view.spends(page));
        view.given(vec![page.to_owned()], false);
        assert!(view.spends(page), "given anew");
    }
}

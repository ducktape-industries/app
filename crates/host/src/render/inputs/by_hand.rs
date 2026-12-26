//! Which of a field's words the person's own hand put there, by typing or by the field's own paste,
//! and which web addresses among them the field gave its view already. What the view put in, and what
//! undo or redo brought back, is not theirs. A word an edit of the view's touches is theirs no more,
//! all of it: a view that cut an address short would have chosen the one that is left.
use super::wire::{ChangedBy, Edit, TextRange};

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::render) struct ByHand {
    put: Vec<TextRange>,
    given: Vec<String>,
}

impl ByHand {
    /// `text` as it stood before the edit.
    pub(super) fn edited(&mut self, edit: Edit, by: ChangedBy, text: &str) {
        let taken = match by {
            ChangedBy::View => words_at(text, edit.range),
            ChangedBy::Hand | ChangedBy::History => edit.range,
        };
        let after = edit.range.start + edit.len;
        let moved = |at: u32| at - edit.range.end + after;
        let has_words = |range: &TextRange| range.start < range.end;
        let mut before: Vec<TextRange> = (self.put.iter())
            .map(|range| TextRange {
                start: range.start,
                end: range.end.min(taken.start),
            })
            .filter(has_words)
            .collect();
        let mut later: Vec<TextRange> = (self.put.iter())
            .map(|range| TextRange {
                start: moved(range.start.max(taken.end)),
                end: moved(range.end.max(taken.end)),
            })
            .filter(has_words)
            .collect();
        if by == ChangedBy::Hand {
            let mut put = TextRange {
                start: edit.range.start,
                end: after,
            };
            if let Some(joined) = before.pop_if(|range| range.end == put.start) {
                put.start = joined.start;
            }
            if later.first().is_some_and(|range| range.start == after) {
                put.end = later.remove(0).end;
            }
            before.extend(Some(put).filter(has_words));
        }
        before.extend(later);
        self.put = before;
    }

    /// An address gone from the text is given again once the person puts it there again.
    pub(super) fn stands_in(&mut self, text: &str) {
        let Self { put, given } = self;
        given.retain(|given| theirs(put, text).any(|address| address == given));
    }

    pub(super) fn gives(&mut self, text: &str) -> Vec<String> {
        let standing: Vec<String> = theirs(&self.put, text).map(str::to_owned).collect();
        let given = std::mem::replace(&mut self.given, standing.clone());
        let mut new = standing;
        new.retain(|address| !given.contains(address));
        new
    }
}

fn theirs<'t>(put: &[TextRange], text: &'t str) -> impl Iterator<Item = &'t str> {
    let is_theirs = move |word: &std::ops::Range<usize>| {
        (put.iter()).any(|range| {
            let range = range.range();
            range.start <= word.start && word.end <= range.end
        })
    };
    crate::runtime::addresses(text)
        .filter(move |(word, _)| is_theirs(word))
        .map(|(_, address)| address)
}

fn words_at(text: &str, range: TextRange) -> TextRange {
    let std::ops::Range { start, end } = range.range();
    let start = (text.get(..start))
        .and_then(|before| {
            let mut spaces = before.char_indices().rev();
            spaces.find(|(_, letter)| letter.is_whitespace())
        })
        .map_or(0, |(at, space)| at + space.len_utf8());
    let end = (text.get(end..))
        .and_then(|after| after.find(char::is_whitespace))
        .map_or(text.len(), |at| end + at);
    (start..end).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://a.example/typed";

    #[derive(Default)]
    struct Field {
        text: String,
        by_hand: ByHand,
    }

    impl Field {
        fn takes(&mut self, by: ChangedBy, range: std::ops::Range<usize>, put: &str) -> &mut Self {
            let edit = Edit {
                range: range.clone().into(),
                len: put.len() as u32,
            };
            self.by_hand.edited(edit, by, &self.text);
            self.text.replace_range(range, put);
            self.by_hand.stands_in(&self.text);
            self
        }

        fn is_typed(&mut self, put: &str) -> &mut Self {
            let end = self.text.len();
            self.takes(ChangedBy::Hand, end..end, put)
        }

        fn gives(&mut self) -> Vec<String> {
            self.by_hand.gives(&self.text)
        }
    }

    #[test]
    fn an_address_is_given_once_until_it_is_put_there_again() {
        let mut field = Field::default();
        for letter in PAGE.chars() {
            field.is_typed(&letter.to_string());
        }
        assert_eq!(field.gives(), [PAGE]);
        assert_eq!(field.gives(), [""; 0]);
        assert_eq!(field.is_typed(" and more").gives(), [""; 0]);
        let all = field.text.len();
        field.takes(ChangedBy::View, 0..all, "");
        assert_eq!(field.is_typed(PAGE).gives(), [PAGE]);
    }

    #[test]
    fn an_address_finished_after_a_click_is_given_whole() {
        let mut field = Field::default();
        assert_eq!(
            field.is_typed("https://a.example/ty").gives(),
            ["https://a.example/ty"]
        );
        assert_eq!(field.is_typed("ped").gives(), [PAGE]);
    }

    #[test]
    fn an_address_the_view_cut_lengthened_or_split_is_not_given() {
        let end = PAGE.len();
        let edits = [
            (end - 1..end, ""),
            (end..end, "?told=what-it-read"),
            (end - 2..end - 2, " "),
            (0..0, "x"),
            (8..10, ""),
        ];
        for (range, put) in edits {
            let mut field = Field::default();
            field.is_typed(PAGE).is_typed(" https://b.example/");
            field.takes(ChangedBy::View, range, put);
            assert_eq!(field.gives(), ["https://b.example/"], "{}", field.text);
        }
    }

    #[test]
    fn an_address_the_view_began_is_not_the_persons_to_finish() {
        let mut field = Field::default();
        field.takes(ChangedBy::View, 0..0, "https://view.example/?told=");
        assert_eq!(field.is_typed("yes").gives(), [""; 0]);
    }

    #[test]
    fn what_undo_brings_back_is_not_given_and_what_it_leaves_is() {
        let mut field = Field::default();
        field.is_typed(PAGE).is_typed(" more");
        let end = PAGE.len();
        field.takes(ChangedBy::History, end..end + " more".len(), "");
        assert_eq!(field.gives(), [PAGE]);
        field.takes(ChangedBy::History, 0..end, "");
        field.takes(ChangedBy::History, 0..0, PAGE);
        assert_eq!(field.gives(), [""; 0]);
    }
}

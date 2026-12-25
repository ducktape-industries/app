//! What somebody else writes in a field its writer has open. It is no step of the writer's history:
//! each step he made is carried over it, so his undo takes out his own words where they stand now.
use std::ops::Range;

use super::change::Change;
use super::cursor::CursorSelection;

/// Bytes of a document somebody else replaced, and how many stand in their place. Several are in
/// order, none over another, each in the coordinates of the document before any of them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TakenIn {
    pub(super) range: Range<usize>,
    pub(super) len: usize,
    /// Which side of the writer's place it stands on where both are at one offset.
    after_writer: bool,
}

/// Where a replaced range stands to the words a change of the writer's put in.
enum Stands {
    Before,
    Over,
    After,
}

impl TakenIn {
    pub(super) fn new(range: Range<usize>, len: usize) -> Self {
        Self {
            range,
            len,
            after_writer: true,
        }
    }

    fn stands_to(&self, written: &Range<usize>) -> Stands {
        let is_at_an_empty_place = written.is_empty() && self.range == *written;
        let ends_before = self.range.end <= written.start;
        let starts_after = self.range.start >= written.end;
        match (is_at_an_empty_place, ends_before, starts_after) {
            (true, ..) if self.after_writer => Stands::After,
            (_, true, _) => Stands::Before,
            (_, _, true) => Stands::After,
            _ => Stands::Over,
        }
    }
}

/// `offset` once `others` are in the text. Bytes put in right at `offset` stand after it unless
/// `goes_after` says otherwise.
fn carried(offset: usize, others: &[TakenIn], goes_after: impl Fn(&TakenIn) -> bool) -> usize {
    let (mut removed, mut added) = (0, 0);
    for other in others {
        let is_put_in_here = other.range == (offset..offset);
        let is_ahead = match is_put_in_here {
            true => goes_after(other),
            false => other.range.end <= offset,
        };
        if is_ahead {
            removed += other.range.len();
            added += other.len;
        } else if other.range.start < offset {
            return other.range.start + added + other.len - removed;
        }
    }
    offset + added - removed
}

impl CursorSelection {
    /// The same place in the writer's words once `others` are in the text. A caret keeps its side of
    /// what was put in beside it, and a selection takes in nothing put at its ends.
    pub(super) fn carry_over(&mut self, others: &[TakenIn]) {
        let is_caret = self.is_collapsed();
        let (start, end) = (self.start, self.end);
        self.start = carried(start, others, |other| !is_caret || !other.after_writer);
        self.end = carried(end, others, |other| is_caret && !other.after_writer);
    }
}

impl Change {
    /// This change, made where `others` are in the text already, and `others` as they read in the
    /// text it was made in. The words it put in come apart where others wrote inside them; those it
    /// took out stay whole, ahead of what stands inside. Nothing is left of it once others took out
    /// all it put in and it had taken out nothing itself.
    pub(super) fn carried_over(&self, others: &[TakenIn]) -> (Vec<Change>, Vec<TakenIn>) {
        let written: Range<usize> = self.new_range.into();
        let taken_out = self.old_text.len();
        let unwritten = |offset: usize| offset - written.end + written.start + taken_out;
        let mut earlier = Vec::with_capacity(others.len());
        let mut pieces = Vec::new();
        let (mut from, mut others_ahead) = (written.start, 0);
        for other in others {
            let Range { start, end } = other.range.clone();
            match other.stands_to(&written) {
                Stands::Before => earlier.push(TakenIn {
                    after_writer: other.after_writer && end < written.start,
                    ..other.clone()
                }),
                Stands::After => earlier.push(TakenIn {
                    range: unwritten(start)..unwritten(end),
                    len: other.len,
                    after_writer: other.after_writer || start == written.end,
                }),
                Stands::Over => {
                    let past = unwritten(written.end)..unwritten(end.max(written.end));
                    if start <= written.start {
                        earlier.push(TakenIn {
                            range: start..written.start,
                            len: other.len,
                            after_writer: false,
                        });
                        if !past.is_empty() {
                            earlier.push(TakenIn::new(past, 0));
                        }
                    } else {
                        pieces.push((from..start, others_ahead));
                        others_ahead = other.len;
                        earlier.push(TakenIn::new(past, other.len));
                    }
                    from = end.min(written.end);
                }
            }
        }
        pieces.push((from..written.end, others_ahead));

        let mut at = carried(written.start, &earlier, |other| !other.after_writer);
        let mut changes = Vec::with_capacity(pieces.len());
        for (index, (piece, others_ahead)) in pieces.into_iter().enumerate() {
            at += others_ahead;
            let is_first = index == 0;
            let of_the_words = piece.start - written.start..piece.end - written.start;
            let old_text = if is_first { self.old_text.as_str() } else { "" };
            let new_text = &self.new_text[of_the_words.clone()];
            if !(old_text.is_empty() && new_text.is_empty()) {
                let mut change = Change::new(
                    at..at + old_text.len(),
                    old_text,
                    at..at + new_text.len(),
                    new_text,
                );
                change.token_delta = (self.token_delta.as_ref())
                    .and_then(|delta| delta.of_a_piece(&of_the_words, is_first));
                changes.push(change);
            }
            at += new_text.len();
        }
        (changes, earlier)
    }
}

#[cfg(test)]
mod tests {
    use super::super::auto_close::AutoClosedPairs;
    use super::super::undo_manager::{EditIntent, UndoManager};
    use super::*;

    /// A text and its writer's history, as a field holds them.
    struct Text {
        text: String,
        caret: usize,
        history: UndoManager,
    }

    impl Text {
        fn new(text: &str) -> Self {
            Self {
                text: text.to_owned(),
                caret: text.len(),
                history: UndoManager::new(),
            }
        }

        fn write(&mut self, range: Range<usize>, words: &str, intent: EditIntent) {
            let before = CursorSelection::from(self.caret..self.caret);
            let old_text = self.text[range.clone()].to_owned();
            let after = range.start + words.len();
            self.text.replace_range(range.clone(), words);
            self.caret = after;
            let change = Change::new(range.clone(), &old_text, range.start..after, words);
            if self.history.record_transaction(change, intent) {
                self.history
                    .record_selections(vec![before], vec![(after..after).into()]);
            }
        }

        fn typed(&mut self, at: usize, words: &str) {
            self.caret = at;
            for letter in words.chars() {
                let at = self.caret;
                self.write(at..at, &letter.to_string(), EditIntent::Typing);
            }
        }

        fn replaced(&mut self, range: Range<usize>, words: &str) {
            self.caret = range.end;
            self.write(range, words, EditIntent::Atomic);
        }

        fn take_in(&mut self, range: Range<usize>, words: &str) {
            let others = TakenIn::new(range.clone(), words.len());
            self.text.replace_range(range, words);
            let mut caret = CursorSelection::from(self.caret..self.caret);
            caret.carry_over(std::slice::from_ref(&others));
            self.caret = caret.start;
            self.history.take_in(others);
        }

        fn undo(&mut self) -> bool {
            let Some(replay) = self.history.undo() else {
                return false;
            };
            for change in &replay.changes {
                let range: Range<usize> = change.new_range.into();
                assert_eq!(self.text[range.clone()], change.new_text);
                self.text.replace_range(range, &change.old_text);
            }
            self.caret = replay.selections.expect("a step keeps its cursors")[0].start;
            true
        }

        fn redo(&mut self) -> bool {
            let Some(replay) = self.history.redo() else {
                return false;
            };
            for change in &replay.changes {
                let range: Range<usize> = change.old_range.into();
                assert_eq!(self.text[range.clone()], change.old_text);
                self.text.replace_range(range, &change.new_text);
            }
            self.caret = replay.selections.expect("a step keeps its cursors")[0].start;
            true
        }

        /// The text with its caret drawn in.
        fn shown(&self) -> String {
            let (before, after) = self.text.split_at(self.caret);
            format!("{before}|{after}")
        }
    }

    #[test]
    fn undo_takes_out_the_writers_words_wherever_others_wrote() {
        let cases: [(&str, Range<usize>, &str, &str, &str); 12] = [
            ("before", 0..0, "1", "1ab|yz", "1abXY|yz"),
            ("before, touching", 2..2, "1", "ab1|yz", "ab1XY|yz"),
            ("after, touching", 4..4, "1", "ab|1yz", "abXY|1yz"),
            ("after", 6..6, "1", "ab|yz1", "abXY|yz1"),
            ("inside", 3..3, "1", "ab|1yz", "abX1Y|yz"),
            ("over his first letter", 2..3, "1", "ab1|yz", "ab1Y|yz"),
            ("over his last letter", 3..4, "1", "ab|1yz", "abX1|yz"),
            (
                "over his first letter and one ahead",
                1..3,
                "1",
                "a1|yz",
                "a1Y|yz",
            ),
            (
                "over his last letter and one after",
                3..5,
                "1",
                "ab|1z",
                "abX1|z",
            ),
            ("over all of it", 2..4, "1", "ab1|yz", "ab1|yz"),
            ("over all of it and more", 1..5, "1", "a1|z", "a1|z"),
            ("the whole text", 0..6, "", "|", "|"),
        ];
        for (case, range, words, undone, redone) in cases {
            let mut text = Text::new("abyz");
            text.typed(2, "XY");
            text.take_in(range, words);
            let before_undo = text.text.clone();
            let is_anything_left = text.undo();
            assert_eq!(text.shown(), undone, "{case}, undone");
            assert_eq!(text.redo(), is_anything_left, "{case}");
            assert_eq!(text.text, before_undo, "{case}, redone");
            assert_eq!(text.shown(), redone, "{case}, redone");
        }
    }

    #[test]
    fn words_the_writer_took_out_come_back_beside_what_others_wrote_there() {
        let cases: [(&str, Range<usize>, &str, &str); 7] = [
            ("before", 2..2, "1", "ab1mn|yz"),
            ("after", 4..4, "1", "abmn|1yz"),
            ("inside his words", 3..3, "1", "abmn|1yz"),
            ("over his first letter", 2..3, "1", "ab1mn|yz"),
            ("over all of them", 2..4, "1", "ab1mn|yz"),
            ("over all of them and more", 1..5, "1", "a1mn|z"),
            ("over all of them and more, taken out", 1..5, "", "amn|z"),
        ];
        for (case, range, words, undone) in cases {
            let mut text = Text::new("abmnyz");
            text.replaced(2..4, "XY");
            text.take_in(range, words);
            let before_undo = text.text.clone();
            assert!(text.undo(), "{case}");
            assert_eq!(text.shown(), undone, "{case}, undone");
            assert!(text.redo(), "{case}");
            assert_eq!(text.text, before_undo, "{case}, redone");
        }
    }

    #[test]
    fn a_step_taken_back_is_put_in_again_where_its_place_is_now() {
        let cases: [(&str, Range<usize>, &str, &str); 5] = [
            ("before", 0..0, "1", "1abXY|yz"),
            ("at its place", 2..2, "1", "abXY|1yz"),
            ("after", 3..3, "1", "abXY|y1z"),
            ("over its place", 1..3, "1", "a1XY|z"),
            ("over the whole text", 0..4, "", "XY|"),
        ];
        for (case, range, words, redone) in cases {
            let mut text = Text::new("abyz");
            text.typed(2, "XY");
            assert!(text.undo());
            text.take_in(range, words);
            let before_redo = text.text.clone();
            assert!(text.redo(), "{case}");
            assert_eq!(text.shown(), redone, "{case}");
            assert!(text.undo(), "{case}");
            assert_eq!(text.text, before_redo, "{case}, undone again");
        }
    }

    #[test]
    fn words_the_writer_deletes_again_leave_what_others_wrote_in_them() {
        let mut text = Text::new("abmnyz");
        text.replaced(2..4, "");
        assert!(text.undo());
        text.take_in(3..3, "1");
        assert_eq!(text.text, "abm1nyz");
        assert!(text.redo());
        assert_eq!(text.text, "ab1yz");
        assert!(text.undo());
        assert_eq!(text.text, "abm1nyz");
    }

    #[test]
    fn typing_goes_on_as_one_step_with_others_writing_meanwhile() {
        let mut text = Text::new("");
        text.typed(0, "ab");
        text.take_in(0..0, "1");
        text.typed(3, "cd");
        text.take_in(3..3, "2");
        text.typed(6, "e");
        assert_eq!(text.text, "1ab2cde");
        assert_eq!(text.history.undo_count(), 1);
        assert!(text.undo());
        assert_eq!(text.shown(), "1|2");
        assert!(text.redo());
        assert_eq!(text.shown(), "1ab2cde|");
        assert!(!text.redo());
    }

    #[test]
    fn a_run_of_backspaces_goes_on_as_one_step_and_brings_its_letters_back_together() {
        let mut text = Text::new("abcdef");
        text.write(5..6, "", EditIntent::Backspace);
        text.write(4..5, "", EditIntent::Backspace);
        text.take_in(1..1, "1");
        text.write(4..5, "", EditIntent::Backspace);
        assert_eq!(text.text, "a1bc");
        text.take_in(4..4, "2");
        assert_eq!(text.history.undo_count(), 1);
        assert!(text.undo());
        assert_eq!(text.text, "a1bcdef2");
        assert!(text.redo());
        assert_eq!(text.text, "a1bc2");
    }

    #[test]
    fn a_step_with_nothing_left_goes_and_the_one_before_it_is_undone_next() {
        let mut text = Text::new("");
        text.typed(0, "ab ");
        text.history.break_transaction_coalescing();
        text.typed(3, "XY");
        text.take_in(3..5, "1");
        assert_eq!(text.history.undo_count(), 1);
        text.caret = 4;
        text.typed(4, "c");
        assert!(text.undo());
        assert_eq!(text.text, "ab 1");
        assert!(text.undo());
        assert_eq!(text.text, "1");
        assert!(!text.undo());
    }

    #[test]
    fn several_cursors_words_are_one_step_each_with_its_own_words() {
        let mut text = Text::new("..");
        text.history.begin_transaction_with(EditIntent::Typing);
        text.write(2..2, "XY", EditIntent::Typing);
        text.write(1..1, "XY", EditIntent::Typing);
        text.write(0..0, "XY", EditIntent::Typing);
        text.history.commit_transaction();
        assert_eq!(text.text, "XY.XY.XY");
        text.take_in(4..4, "1");
        text.take_in(1..1, "2");
        assert_eq!(text.text, "X2Y.X1Y.XY");
        assert!(text.undo());
        assert_eq!(text.text, "2.1.");
        assert!(text.redo());
        assert_eq!(text.text, "X2Y.X1Y.XY");
    }

    #[test]
    fn an_open_bracket_is_closed_before_others_words_come_in() {
        let mut text = Text::new("ab");
        text.history.begin_transaction();
        text.write(1..1, "X", EditIntent::Typing);
        text.write(2..2, "Y", EditIntent::Typing);
        text.take_in(2..2, "1");
        assert!(!text.history.has_open_transaction());
        assert_eq!(text.text, "aX1Yb");
        assert!(text.undo());
        assert_eq!(text.text, "a1b");
    }

    #[test]
    fn pairs_closed_for_the_writer_come_back_where_they_stand() {
        let mut history = UndoManager::new();
        history.record_transaction(Change::new(0..0, "", 0..2, "()"), EditIntent::Atomic);
        let mut pairs = AutoClosedPairs::default();
        pairs.record(0..1, 1..2);
        history.record_auto_closed_pairs(AutoClosedPairs::default(), pairs);
        history.record_selections(vec![(0..0).into()], vec![(1..1).into()]);
        history.take_in(TakenIn::new(0..0, 3));
        history.undo().expect("the pair is a step");
        let replay = history.redo().expect("and comes back");
        assert_eq!(replay.changes, [Change::new(3..3, "", 3..5, "()")]);
        assert_eq!(replay.selections.unwrap()[0], (4..4).into());
        assert!(replay.auto_closed_pairs.unwrap().contains(3..4, 4..5));
    }

    /// Letters say whose they are: the text's own are small, the writer's capital, others' digits.
    #[test]
    fn whatever_others_write_undo_takes_out_the_writers_letters_and_no_other() {
        let ranges =
            |len: usize| (0..=len).flat_map(move |start| (start..=len).map(move |end| start..end));
        let letters =
            |text: &str, of: fn(&char) -> bool| text.chars().filter(of).collect::<String>();
        let mut tried = 0;
        for first in ranges(3) {
            for first_words in ["", "XY"] {
                let mut once = Text::new("abc");
                once.replaced(first.clone(), first_words);
                for second in ranges(once.text.len()) {
                    for second_words in ["", "PQ"] {
                        let written = |text: &mut Text| {
                            text.replaced(first.clone(), first_words);
                            text.replaced(second.clone(), second_words);
                        };
                        let mut twice = Text::new("abc");
                        written(&mut twice);
                        for others in ranges(twice.text.len()) {
                            for (words, undone_first) in [("", 0), ("1", 0), ("12", 1), ("1", 2)] {
                                let mut text = Text::new("abc");
                                written(&mut text);
                                let mut steps = 0;
                                while steps < undone_first && text.undo() {
                                    steps += 1;
                                }
                                let len = text.text.len();
                                let range = others.start.min(len)..others.end.min(len);
                                let taken = text.text[range.clone()].to_owned();
                                text.take_in(range, words);
                                while text.redo() {}
                                let whole = text.text.clone();
                                assert_eq!(letters(&whole, char::is_ascii_digit), words);
                                while text.undo() {}
                                let kept: String =
                                    "abc".chars().filter(|own| !taken.contains(*own)).collect();
                                let case = format!(
                                    "{first:?} {first_words:?}, {second:?} {second_words:?}, \
                                     {others:?} {words:?} after {steps} undone"
                                );
                                assert_eq!(
                                    letters(&text.text, char::is_ascii_uppercase),
                                    "",
                                    "{case}"
                                );
                                assert_eq!(
                                    letters(&text.text, char::is_ascii_digit),
                                    words,
                                    "{case}"
                                );
                                assert_eq!(
                                    letters(&text.text, char::is_ascii_lowercase),
                                    kept,
                                    "{case}"
                                );
                                while text.redo() {}
                                assert_eq!(text.text, whole, "{case}, redone");
                                tried += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(tried > 10_000, "{tried}");
    }
}

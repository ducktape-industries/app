//! A recovery phrase as a person types it from paper, each word in the numbered place it has there (12 of them, or 24 on
//! a paper from before phrases had 12): what typing or pasting in a place comes to, which place still wants its word,
//! and what is said of them all.

use bip39::Language;
use ducktape_locale::{Phrase, phrase};
use std::ops::Range;

pub const LENGTH: usize = 12;
pub const LENGTH_OF_AN_OLDER_PAPER: usize = 24;

const OFFERED_AT_MOST: usize = 3;

pub fn letters(typed: &str) -> String {
    typed.trim().to_ascii_lowercase()
}

fn begun_by(letters: &str) -> &[&'static str] {
    match letters.is_empty() {
        true => &[],
        false => Language::English.words_by_prefix(letters),
    }
}

fn is_a_word(letters: &str) -> bool {
    begun_by(letters).first() == Some(&letters)
}

pub fn completed(letters: &str) -> Option<&'static str> {
    match begun_by(letters) {
        [only] => Some(*only),
        [first, ..] => (*first == letters).then_some(*first),
        [] => None,
    }
}

fn words_in(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// What stood in a place before a change, and the part of it that was selected.
#[derive(Default)]
pub struct Before {
    pub text: String,
    pub selected: Range<usize>,
}

impl Before {
    fn put_in<'a>(&self, now: &'a str) -> &'a str {
        let left_after_it = self.text.len().saturating_sub(self.selected.end);
        let end = now.len().saturating_sub(left_after_it);
        now.get(self.selected.start..end).unwrap_or(now)
    }
}

/// What a change to a place's text comes to.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Letters,
    /// A space was typed: the place's letters are all of its word.
    Next,
    /// Words for this place and those after it, in the room of what stood there.
    Pasted(Vec<String>),
}

impl Change {
    pub fn of(before: &Before, now: &str) -> Self {
        if !now.contains(char::is_whitespace) {
            return Self::Letters;
        }
        let put_in = words_in(before.put_in(now));
        let words = match put_in.len() > 1 {
            true => put_in,
            false => words_in(now),
        };
        let spaced = now.split_whitespace().collect::<String>() == before.text;
        match spaced | words.is_empty() {
            true => Self::Next,
            false => Self::Pasted(words),
        }
    }
}

pub fn first_place_and_length(count: usize, at: usize, length: usize) -> (usize, usize) {
    let is_a_whole_paper = count == length || count == LENGTH_OF_AN_OLDER_PAPER;
    match is_a_whole_paper {
        true => (0, count),
        false => (at, length),
    }
}

/// The places of one paper: their letters, the one the keys are in, and whether every word was `asked` for since the
/// last change.
pub struct Sheet {
    pub letters: Vec<String>,
    pub keys: Option<usize>,
    pub asked: bool,
}

impl Sheet {
    pub fn problem_of(&self, nth: usize) -> Option<Phrase> {
        self.is_wrong(nth).then(|| wrong(nth + 1))
    }

    fn is_wrong(&self, nth: usize) -> bool {
        let letters = &self.letters[nth];
        let is_being_typed = self.keys == Some(nth) && !self.asked;
        let may_be_a_word = is_being_typed && !begun_by(letters).is_empty();
        !letters.is_empty() && !is_a_word(letters) && !may_be_a_word
    }

    pub fn next_without_its_word(&self, from: usize) -> Option<usize> {
        let places = self.letters.len();
        (0..places)
            .map(|on| (from + on) % places)
            .find(|nth| !is_a_word(&self.letters[*nth]))
    }

    pub fn offered(&self) -> &[&'static str] {
        let letters = self.keys.map_or("", |nth| self.letters[nth].as_str());
        match begun_by(letters) {
            [only] if *only == letters => &[],
            few if few.len() <= OFFERED_AT_MOST => few,
            _ => &[],
        }
    }

    pub fn problem(&self) -> Option<Phrase> {
        let words = self.letters.len();
        let is_missing = |nth: usize| self.asked && self.letters[nth].is_empty();
        let first = (0..words).find(|nth| is_missing(*nth) || self.is_wrong(*nth));
        match first {
            Some(nth) if is_missing(nth) => Some(missing(words)),
            Some(nth) => self.problem_of(nth),
            None => self.makes_no_key().then(|| not_together(words)),
        }
    }

    fn makes_no_key(&self) -> bool {
        let being_typed = self.keys.filter(|_| !self.asked);
        let may_go_on = being_typed.is_some_and(|nth| begun_by(&self.letters[nth]).len() > 1);
        self.next_without_its_word(0).is_none()
            && !may_go_on
            && !super::is_a_recovery_phrase(&self.phrase())
    }

    pub fn phrase(&self) -> String {
        self.letters.join(" ")
    }
}

fn wrong(number: usize) -> Phrase {
    phrase(
        format!("Check word {number} again."),
        format!("{number}번째 단어를 다시 확인해 주세요."),
    )
}

fn missing(words: usize) -> Phrase {
    phrase(
        format!("Type all {words} words."),
        format!("단어 {words}개를 모두 입력해 주세요."),
    )
}

pub fn not_together(words: usize) -> Phrase {
    phrase(
        format!(
            "These {words} words don't belong together. Compare them with your paper: one may be wrong or out of order."
        ),
        format!(
            "단어 {words}개가 서로 맞지 않습니다. 틀린 단어나 바뀐 순서가 없는지 종이와 비교해 보세요."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;

    const PAPER: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    fn sheet(words: &str, keys: Option<usize>) -> Sheet {
        let letters = words.split(' ').map(|word| match word {
            "_" => String::new(),
            word => word.to_owned(),
        });
        Sheet {
            letters: letters.collect(),
            keys,
            asked: false,
        }
    }

    fn asked(words: &str, keys: Option<usize>) -> Sheet {
        Sheet {
            asked: true,
            ..sheet(words, keys)
        }
    }

    fn said(sheet: &Sheet) -> String {
        let problem = sheet.problem();
        problem.map_or_else(String::new, |said| said.of(Tongue::English).to_string())
    }

    #[test]
    fn letters_that_begin_one_word_stand_for_it_and_a_whole_word_for_itself() {
        assert_eq!(completed("saus"), Some("sausage"));
        assert_eq!(completed("sau"), None, "sauce or sausage");
        assert_eq!(completed("act"), Some("act"), "not action nor actor");
        assert_eq!(completed("thnak"), None);
        assert_eq!(completed(""), None);
    }

    fn changed(text: &str, selected: Range<usize>, now: &str) -> Change {
        let text = text.to_owned();
        Change::of(&Before { text, selected }, now)
    }

    fn pasted(words: &[&str]) -> Change {
        Change::Pasted(words.iter().map(|&word| word.into()).collect())
    }

    #[test]
    fn a_space_goes_on_and_a_paste_is_taken_word_by_word() {
        assert_eq!(changed("lega", 4..4, "legal"), Change::Letters);
        assert_eq!(changed("legal", 5..5, "legal "), Change::Next);
        assert_eq!(changed("legal", 2..2, "le gal"), Change::Next);
        assert_eq!(changed("", 0..0, " "), Change::Next);
        assert_eq!(changed("", 0..0, "안녕 하세요"), Change::Next);
        assert_eq!(
            changed("", 0..0, "1. Legal\u{a0}2. winner"),
            pasted(&["legal", "winner"])
        );
        assert_eq!(
            changed("lega", 4..4, "legal "),
            pasted(&["legal"]),
            "a keyboard that writes the end of a word and its space at once"
        );
    }

    #[test]
    fn words_pasted_beside_letters_or_over_them_are_taken_without_them() {
        let two = pasted(&["legal", "winner"]);
        assert_eq!(changed("thnak", 5..5, "thnaklegal winner"), two);
        assert_eq!(changed("thnak", 0..0, "legal winnerthnak"), two);
        assert_eq!(changed("thnak", 2..2, "thlegal winnernak"), two);
        assert_eq!(changed("thnak", 1..4, "tlegal winnerk"), two);
        assert_eq!(changed("legal", 0..5, "legal winner"), two);
    }

    #[test]
    fn a_whole_paper_goes_in_from_its_first_word_and_a_part_from_where_it_was_pasted() {
        let goes_in = first_place_and_length;
        assert_eq!(goes_in(12, 4, 12), (0, 12));
        assert_eq!(goes_in(24, 4, 12), (0, 24));
        assert_eq!(goes_in(3, 4, 12), (4, 12));
        assert_eq!(goes_in(12, 12, 24), (12, 24), "the second half of 24");
    }

    #[test]
    fn a_word_is_wrong_once_no_word_begins_so_or_it_is_left_unfinished() {
        let typing = sheet("legal thna thn _", Some(2));
        assert!(typing.is_wrong(1), "nothing begins with thna");
        assert!(typing.is_wrong(2), "nor with thn, keys in it or not");
        let half = sheet("legal sau _ _", Some(1));
        assert!(!half.is_wrong(1));
        let left = sheet("legal sau _ _", Some(2));
        assert!(left.is_wrong(1));
        assert!(!left.is_wrong(0) && !left.is_wrong(2));
        assert_eq!(said(&left), "Check word 2 again.");
        let pressed = asked("legal sau year", Some(1));
        assert!(pressed.is_wrong(1), "unfinished where the keys still are");
    }

    #[test]
    fn the_next_place_wanted_is_the_next_without_its_word_all_the_way_round() {
        let words = sheet("legal thnak _ year", Some(3));
        assert_eq!(words.next_without_its_word(2), Some(2));
        assert_eq!(
            words.next_without_its_word(3),
            Some(1),
            "round to the wrong one"
        );
        assert_eq!(sheet("legal year", None).next_without_its_word(1), None);
    }

    #[test]
    fn a_few_words_are_offered_and_none_once_the_only_one_is_typed() {
        let offered = |letters: &str| {
            let typing = sheet(letters, Some(0));
            typing.offered().to_vec()
        };
        assert_eq!(offered("sau"), ["sauce", "sausage"]);
        assert!(offered("sa").is_empty(), "too many to choose from");
        assert!(offered("sausage").is_empty());
        assert!(offered("_").is_empty());
        assert!(sheet("sau", None).offered().is_empty(), "no keys in it");
    }

    #[test]
    fn what_is_said_is_the_first_place_to_mend_then_that_the_words_make_no_key() {
        assert_eq!(said(&asked(PAPER, None)), "");
        let gaps = "legal _ thnak";
        assert_eq!(said(&sheet(gaps, None)), "Check word 3 again.");
        assert_eq!(said(&asked(gaps, None)), "Type all 3 words.");
        assert_eq!(said(&asked("thnak _ legal", None)), "Check word 1 again.");
        let swapped = PAPER.replacen("winner thank", "thank winner", 1);
        let no_key = not_together(12).of(Tongue::English).to_string();
        assert_eq!(said(&sheet(&swapped, None)), no_key);
        let ends_in_act = PAPER.replace("yellow", "act");
        assert_eq!(said(&sheet(&ends_in_act, None)), no_key);
        let still_typed = sheet(&ends_in_act, Some(11));
        assert_eq!(said(&still_typed), "", "it may still become action");
        assert_eq!(said(&asked(&ends_in_act, Some(11))), no_key);
    }
}

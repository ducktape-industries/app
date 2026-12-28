//! What a reader of the halos' log asks for: the words a line holds, all of them, in any case, and the
//! least level it was written at; and how a line reads as text.
use crate::clock::{local_day, second_of_day};
use ducktape_host::contract::HaloLine;
use std::ops::Range;
use tracing::Level;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum Least {
    #[default]
    Any,
    Warnings,
    Errors,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) struct Asked {
    words: Vec<String>,
    pub(in crate::shell) least: Least,
}

impl Asked {
    pub(in crate::shell) fn new(typed: &str, least: Least) -> Self {
        let words = typed.split_whitespace().map(str::to_ascii_lowercase);
        Self {
            words: words.collect(),
            least,
        }
    }

    pub(in crate::shell) fn has_words(&self) -> bool {
        !self.words.is_empty()
    }

    pub(in crate::shell) fn takes(&self, line: &HaloLine) -> bool {
        let level = match self.least {
            Least::Any => true,
            Least::Warnings => line.level <= Level::WARN,
            Least::Errors => line.level <= Level::ERROR,
        };
        if !level || self.words.is_empty() {
            return level;
        }
        let said = format!("{} {}", line.target, said(line)).to_ascii_lowercase();
        self.words.iter().all(|word| said.contains(word))
    }

    /// Where the words asked for stand in `text`, in its order, none over another.
    pub(in crate::shell) fn marks(&self, text: &str) -> Vec<Range<usize>> {
        let text = text.to_ascii_lowercase();
        let mut found: Vec<Range<usize>> = (self.words.iter())
            .flat_map(|word| text.match_indices(word.as_str()))
            .map(|(at, word)| at..at + word.len())
            .collect();
        found.sort_by_key(|mark| (mark.start, std::cmp::Reverse(mark.end)));
        let mut marks: Vec<Range<usize>> = Vec::with_capacity(found.len());
        for mark in found {
            match marks.last_mut() {
                Some(last) if mark.start < last.end => last.end = last.end.max(mark.end),
                _ => marks.push(mark),
            }
        }
        marks
    }
}

pub(in crate::shell) fn fields(line: &HaloLine) -> String {
    let fields = (line.fields.iter()).map(|(name, value)| format!("{name}={value}"));
    fields.collect::<Vec<_>>().join(" ")
}

pub(in crate::shell) fn said(line: &HaloLine) -> String {
    let said = format!("{}  {}", line.message, fields(line));
    said.trim_end().to_owned()
}

pub(in crate::shell) fn written(line: &HaloLine) -> String {
    let (day, at) = (local_day(line.at), second_of_day(line.at));
    let (level, target, message) = (line.level, &line.target, &line.message);
    let written = format!("{day} {at} {level} {target}: {message} {}", fields(line));
    written.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warned() -> HaloLine {
        HaloLine {
            at: 1_790_121_600,
            level: Level::WARN,
            target: "halo::light".to_owned(),
            message: "an epoch close was not followed".to_owned(),
            fields: vec![
                ("epoch".to_owned(), "5167".to_owned()),
                ("why".to_owned(), "timed out".to_owned()),
            ],
        }
    }

    #[test]
    fn a_line_is_taken_when_it_holds_every_word_at_the_level_asked() {
        let takes = |typed, least| Asked::new(typed, least).takes(&warned());
        assert!(takes("", Least::Any));
        assert!(takes("EPOCH=5167 Close", Least::Warnings));
        assert!(takes("halo::light", Least::Any));
        assert!(!takes("epoch=5167 relay", Least::Any));
        assert!(!takes("epoch", Least::Errors));
    }

    #[test]
    fn each_word_asked_is_marked_where_it_stands_and_marks_never_cross() {
        let asked = Asked::new("epoch och=51", Least::Any);
        assert_eq!(asked.marks("An Epoch close  epoch=5167"), [3..8, 16..24]);
        assert!(Asked::default().marks("epoch").is_empty());
    }

    #[test]
    fn a_copied_line_reads_whole_with_its_day_level_and_part() {
        let (day, at) = (local_day(1_790_121_600), second_of_day(1_790_121_600));
        let warned = warned();
        assert_eq!(
            written(&warned),
            format!(
                "{day} {at} WARN halo::light: an epoch close was not followed epoch=5167 why=timed out"
            )
        );
        let bare = HaloLine {
            level: Level::INFO,
            fields: Vec::new(),
            ..warned
        };
        assert_eq!(
            written(&bare),
            format!("{day} {at} INFO halo::light: an epoch close was not followed")
        );
        assert_eq!(said(&bare), "an epoch close was not followed");
    }
}

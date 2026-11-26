//! Code drawn coloured: a rich text's own text in its `language`, or a row of a text its view opened (`code_line`),
//! coloured by capture name once its grammar's spans land (`crate::code`), plain until then or where none reads it, and
//! read again at its next draw where no node answered.
use super::*;
use crate::code::Span;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Text(u64),
    Source(u32),
}

enum Colouring {
    Reading { _task: gpui_kit::Task<()> },
    Plain,
    Whole(Arc<[Span]>),
    Rows(Vec<Vec<Span>>),
}

#[derive(Default)]
pub(super) struct Colourings {
    pub(super) reader: Option<crate::runtime::code::CodeReader>,
    by_key: HashMap<Key, Colouring>,
}

impl Colourings {
    pub(super) fn keep(&mut self, drawn: &std::collections::HashSet<Key>) {
        self.by_key.retain(|key, _| drawn.contains(key));
    }
}

impl ViewTree {
    pub fn with_code(mut self, reader: crate::runtime::code::CodeReader) -> Self {
        self.code.reader = Some(reader);
        self
    }

    pub(super) fn code_colours(
        &mut self,
        language: Option<&str>,
        line: Option<wire::CodeLine>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Vec<(Range<usize>, gpui_kit::HighlightStyle)> {
        let key = match (line, language) {
            (Some(line), _) => Key::Source(line.source),
            (None, Some(language)) => {
                let mut hasher = std::hash::DefaultHasher::new();
                (language, text).hash(&mut hasher);
                Key::Text(hasher.finish())
            }
            (None, None) => return Vec::new(),
        };
        self.owned().code.insert(key);
        let palette = crate::theme::palette(cx);
        match self.code.by_key.get(&key) {
            Some(Colouring::Whole(spans)) => coloured(spans, text, &palette),
            Some(Colouring::Rows(rows)) => (line.and_then(|line| rows.get(line.line as usize)))
                .map_or_else(Vec::new, |row| coloured(row, text, &palette)),
            Some(Colouring::Reading { .. } | Colouring::Plain) => Vec::new(),
            None => {
                self.read_code(key, language, text, cx);
                Vec::new()
            }
        }
    }

    fn read_code(&mut self, key: Key, language: Option<&str>, text: &str, cx: &mut Context<Self>) {
        let Some(reader) = self.code.reader.clone() else {
            return;
        };
        let (language, whole, lines): (Arc<str>, Arc<str>, _) = match key {
            Key::Source(handle) => {
                let Some(opened) = reader.text(handle) else {
                    return;
                };
                (opened.language, opened.text, Some(opened.lines))
            }
            Key::Text(_) => (language.unwrap_or_default().into(), text.into(), None),
        };
        let read = reader.spans(language, whole.clone());
        let task = cx.spawn(async move |tree, cx| {
            let colouring = match read.await {
                crate::code::Read::Spans(spans) => Some(match &lines {
                    Some(lines) => Colouring::Rows(by_row(&spans, lines, whole.len())),
                    None => Colouring::Whole(spans),
                }),
                crate::code::Read::Plain => Some(Colouring::Plain),
                crate::code::Read::Unreached => None,
            };
            let _ = tree.update(cx, |tree, cx| tree.code_landed(key, colouring, cx));
        });
        self.code
            .by_key
            .insert(key, Colouring::Reading { _task: task });
    }

    fn code_landed(&mut self, key: Key, colouring: Option<Colouring>, cx: &mut Context<Self>) {
        match colouring {
            Some(colouring) => {
                self.code.by_key.insert(key, colouring);
                self.touch_code(key, cx);
            }
            None => {
                self.code.by_key.remove(&key);
            }
        }
    }
}

pub(super) fn by_row(spans: &[Span], lines: &[usize], len: usize) -> Vec<Vec<Span>> {
    let mut rows = vec![Vec::new(); lines.len()];
    for span in spans {
        let first = lines
            .partition_point(|start| *start <= span.range.start)
            .saturating_sub(1);
        for (row, start) in lines.iter().enumerate().skip(first) {
            if *start >= span.range.end {
                break;
            }
            let end = lines.get(row + 1).copied().unwrap_or(len);
            let (from, to) = (span.range.start.max(*start), span.range.end.min(end));
            if from < to {
                rows[row].push(Span {
                    range: from - start..to - start,
                    capture: span.capture.clone(),
                });
            }
        }
    }
    rows
}

fn coloured(
    spans: &[Span],
    text: &str,
    palette: &design::Palette,
) -> Vec<(Range<usize>, gpui_kit::HighlightStyle)> {
    spans
        .iter()
        .filter_map(|span| {
            let range = span.range.start..span.range.end.min(text.len());
            let whole = (range.start < range.end)
                & text.is_char_boundary(range.start)
                & text.is_char_boundary(range.end);
            let style = crate::code::palette::style(&span.capture, palette)?;
            whole.then_some((range, style))
        })
        .collect()
}

pub(super) fn painted(
    runs: Vec<gpui_kit::TextRun>,
    colours: &[(Range<usize>, gpui_kit::HighlightStyle)],
) -> Vec<gpui_kit::TextRun> {
    if colours.is_empty() {
        return runs;
    }
    let mut painted = Vec::with_capacity(runs.len());
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let mut cuts: Vec<usize> = (colours.iter())
            .flat_map(|(range, _)| [range.start, range.end])
            .filter(|cut| (*cut > at) & (*cut < end))
            .chain([end])
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut from = at;
        for cut in cuts {
            let mut piece = run.clone();
            piece.len = cut - from;
            let style = (colours.iter())
                .find(|(range, _)| (range.start <= from) & (from < range.end))
                .map(|(_, style)| style);
            if let Some(style) = style {
                piece.color = style.color.unwrap_or(piece.color);
                piece.font.weight = style.font_weight.unwrap_or(piece.font.weight);
                piece.font.style = style.font_style.unwrap_or(piece.font.style);
            }
            painted.push(piece);
            from = cut;
        }
        at = end;
    }
    painted
}

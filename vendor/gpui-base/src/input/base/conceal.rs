//! The pieces a field lays out beside its text's own glyphs: markup it hides outside the
//! selection, drawn as its replacement while no end of the selection lies in the concealed span,
//! and the room a padded fill keeps at each end of its range.
use super::{InputBaseState, InputModeKind, display_map::InlineMetric, kind::InputExtras as _};
use gpui::{Context, Pixels, SharedString, TextRun, Window, px};
use std::ops::Range;

/// A span of a field's text whose hidden ranges are laid out as their replacement text while
/// no end of the selection lies in the span, its ends included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Concealed {
    span: Range<usize>,
    hidden: Vec<(Range<usize>, SharedString)>,
}

impl Concealed {
    /// A span and its hidden ranges, each with what is drawn in its place.
    pub fn new(span: Range<usize>, hidden: Vec<(Range<usize>, SharedString)>) -> Self {
        Self { span, hidden }
    }

    fn revealed_by(&self, selection: &Range<usize>) -> bool {
        let in_span = |offset: usize| (self.span.start..=self.span.end).contains(&offset);
        in_span(selection.start) | in_span(selection.end)
    }

    fn after_edit(&self, edited: &Range<usize>, inserted: usize) -> Option<Self> {
        let edits_hidden = (self.hidden.iter())
            .any(|(range, _)| (edited.start < range.end) & (edited.end > range.start));
        if edits_hidden {
            return None;
        }
        let replaced = edited.start + inserted;
        let moved = |offset: usize| offset - edited.end + replaced;
        let before_insert = |offset: usize| match offset {
            offset if offset <= edited.start => offset,
            offset if offset >= edited.end => moved(offset),
            _ => replaced,
        };
        let after_insert = |offset: usize| match offset {
            offset if offset < edited.start => offset,
            offset if offset >= edited.end => moved(offset),
            _ => replaced,
        };
        let carried = |range: &Range<usize>| after_insert(range.start)..before_insert(range.end);
        let span = carried(&self.span);
        let hidden = (self.hidden.iter())
            .map(|(range, shown)| (carried(range), shown.clone()))
            .collect();
        (span.start < span.end).then_some(Self { span, hidden })
    }
}

/// The room a padded fill lays out at one end of its range.
pub(super) struct FillGap {
    /// The range's start or end.
    pub(super) at: usize,
    pub(super) width: Pixels,
    /// Whether `at` is the range's start, which lies before the room.
    pub(super) opens: bool,
}

impl<M: InputModeKind> InputBaseState<M> {
    /// Sets the markup this field hides outside the selection, replacing what it hid before.
    pub fn set_concealed(&mut self, concealed: Vec<Concealed>, cx: &mut Context<Self>) {
        if self.concealed == concealed {
            return;
        }
        self.concealed = concealed;
        cx.notify();
    }

    pub(super) fn adjust_concealed(&mut self, edited: &Range<usize>, inserted: usize) {
        self.concealed = (self.concealed.iter())
            .filter_map(|piece| piece.after_edit(edited, inserted))
            .collect();
    }

    pub(super) fn hidden_runs(&self) -> Vec<(Range<usize>, SharedString)> {
        if !self.inline_shown() {
            return Vec::new();
        }
        let selection = self.selected_range();
        let len = self.text.len();
        let mut runs: Vec<_> = (self.concealed.iter())
            .filter(|piece| !piece.revealed_by(&selection))
            .flat_map(|piece| piece.hidden.iter().cloned())
            .filter(|(range, _)| range.end <= len)
            .collect();
        runs.sort_by_key(|(range, _)| range.start);
        runs
    }

    /// The room each padded fill lays out, in text order, a closing end before an opening one at
    /// the same offset.
    pub(super) fn fill_gaps(&self) -> Vec<FillGap> {
        if !self.inline_shown() {
            return Vec::new();
        }
        let len = self.text.len();
        let pieces: Vec<Range<usize>> = (self.token_spans().iter())
            .map(|span| span.range())
            .chain(self.hidden_runs().into_iter().map(|(range, _)| range))
            .collect();
        let mut gaps: Vec<FillGap> = (self.extras.decoration_layers().into_iter())
            .flatten()
            .filter_map(|decoration| Some((decoration.range.clone(), decoration.fill?.pad)))
            .filter(|(range, pad)| (*pad > px(0.)) & !range.is_empty() & (range.end <= len))
            .flat_map(|(range, pad)| [(range.start, pad, true), (range.end, pad, false)])
            .filter(|(at, _, _)| {
                !(pieces.iter()).any(|piece| (piece.start < *at) & (*at < piece.end))
            })
            .map(|(at, width, opens)| FillGap { at, width, opens })
            .collect();
        gaps.sort_by_key(|gap| (gap.at, gap.opens));
        gaps
    }

    /// Gives soft wrap every piece the rows are laid out around: each token as last measured,
    /// each hidden run as its replacement is drawn, and the room of each padded fill. It waits
    /// while an edit has moved tokens nothing has measured since.
    pub(super) fn sync_inline_metrics(&mut self, window: &Window, cx: &mut Context<Self>) {
        let tokens = self.tokens_visible();
        let cache = self.token_layout_cache.as_deref();
        let measured = match cache {
            Some(cache) => !tokens | (cache.revision == self.document_revision),
            None => !tokens & self.inline_visible(),
        };
        if !measured {
            return;
        }
        let mut metrics: Vec<InlineMetric> = (cache.filter(|_| tokens).into_iter())
            .flat_map(|cache| cache.metrics.iter().cloned())
            .map(InlineMetric::from)
            .collect();
        let font_size = window.text_style().font_size.to_pixels(window.rem_size());
        for (range, shown) in self.hidden_runs() {
            let runs = self.display_map.font_runs(range.start..range.start + 1);
            let width = match runs.into_iter().next().filter(|_| !shown.is_empty()) {
                Some(run) => {
                    let run = TextRun {
                        len: shown.len(),
                        ..run
                    };
                    let line = (window.text_system()).shape_line(shown, font_size, &[run], None);
                    line.width
                }
                None => px(0.),
            };
            metrics.push(InlineMetric::from((range, width)));
        }
        metrics.extend(self.fill_gaps().into_iter().map(|gap| InlineMetric {
            range: gap.at..gap.at,
            width: gap.width,
            closes: !gap.opens,
        }));
        metrics.sort_by_key(|metric| (metric.range.start, metric.range.end));
        self.display_map.set_inline_metrics(metrics.into(), cx);
    }

    pub(super) fn inline_visible(&self) -> bool {
        self.tokens_visible() | !self.hidden_runs().is_empty() | !self.fill_gaps().is_empty()
    }
}

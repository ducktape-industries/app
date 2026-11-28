//! Markup a field hides outside the selection: each concealed span, and the ranges in it laid
//! out as their replacement while no end of the selection lies in the span.
use super::{InputBaseState, InputModeKind};
use gpui::{Context, SharedString};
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

    pub(super) fn inline_visible(&self) -> bool {
        self.tokens_visible() | !self.hidden_runs().is_empty() | !self.fill_gaps().is_empty()
    }
}

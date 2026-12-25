//! The boxes laid round whole lines of a field's text: which lines each stands round, the room soft wrap
//! leaves them inside it, and the quads that draw them.
use super::{
    InputBaseState, InputModeKind, LineBox, RopeExt as _,
    display_map::{LineInset, LineLayout},
    element::RIGHT_MARGIN,
    kind::InputExtras as _,
    layout::LastLayout,
};
use gpui::{Bounds, Context, Edges, PaintQuad, Pixels, point, px, quad};
use std::ops::Range;

impl<M: InputModeKind> InputBaseState<M> {
    /// Each box and the lines it stands round, from the start of the first to the end of the last. Of two that
    /// share a line the first stands.
    fn boxed_lines(&self) -> Vec<(Range<usize>, LineBox)> {
        if !self.inline_shown() {
            return Vec::new();
        }
        let len = self.text.len();
        let row = |at: usize| self.text.offset_to_point(at).row;
        let mut boxed: Vec<(Range<usize>, LineBox)> = (self.extras.decoration_layers().into_iter())
            .flatten()
            .filter_map(|decoration| Some((&decoration.range, decoration.line_box?)))
            .filter(|(range, _)| (range.start <= range.end) & (range.end <= len))
            .map(|(range, line_box)| {
                let start = self.text.line_start_offset(row(range.start));
                let end = self.text.line_end_offset(row(range.end));
                (start..end, line_box)
            })
            .collect();
        boxed.sort_by_key(|(lines, _)| lines.start);
        boxed.dedup_by(|(lines, _), (before, _)| lines.start <= before.end);
        boxed
    }

    /// Gives soft wrap the room each box leaves its lines. What a row ends short of the field's edge anyway is
    /// part of the room at its end.
    pub(super) fn sync_line_insets(&mut self, cx: &mut Context<Self>) {
        let insets: Vec<LineInset> = (self.boxed_lines().into_iter())
            .map(|(lines, line_box)| LineInset {
                lines,
                inset: line_box.inset,
                taken: line_box.inset + (line_box.inset - RIGHT_MARGIN).max(px(0.)),
            })
            .collect();
        self.display_map.set_line_insets(insets.into(), cx);
    }

    /// Lays out `lines`, those `last_layout` shows, in from the edges of the boxes round them.
    pub(super) fn inset_lines(&self, last_layout: &LastLayout, lines: &mut [LineLayout]) {
        for (line, &start) in lines.iter_mut().zip(&last_layout.visible_line_byte_offsets) {
            line.inset = (self.display_map.line_inset(start)).map_or(px(0.), |inset| inset.inset);
        }
    }

    /// The boxes in view, each one quad. One that goes on out of view has its edge there too.
    pub(super) fn layout_line_boxes(
        &self,
        last_layout: &LastLayout,
        bounds: &Bounds<Pixels>,
    ) -> Vec<PaintQuad> {
        let shown = &last_layout.visible_line_byte_offsets;
        let widest = (last_layout.lines.iter())
            .map(|line| line.size(last_layout.line_height).width)
            .fold(last_layout.text_width, Pixels::max);
        let origin = bounds.origin + point(last_layout.text_origin_x, px(0.));
        let laid = |(lines, line_box): (Range<usize>, LineBox)| {
            let mut rows = (shown.iter().zip(last_layout.row_extents()))
                .filter(|(start, _)| (lines.start..=lines.end).contains(*start))
                .map(|(_, extent)| extent);
            let (first, height) = rows.next()?;
            let (last, last_height) = rows.last().unwrap_or((first, height));
            let beyond = |goes_on: bool| match goes_on {
                true => last_layout.line_height,
                false => line_box.outset,
            };
            let above = beyond(shown.first().is_some_and(|shown| lines.start < *shown));
            let below = beyond(last_layout.visible_range_offset.end < lines.end);
            let bounds = Bounds::from_corners(
                origin + point(px(0.), first - above),
                origin + point(widest, last + last_height + below),
            );
            Some(quad(
                bounds,
                line_box.corners,
                line_box.ground,
                Edges::all(px(1.)),
                line_box.border,
                gpui::BorderStyle::Solid,
            ))
        };
        self.boxed_lines().into_iter().filter_map(laid).collect()
    }
}

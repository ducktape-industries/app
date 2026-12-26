//! The rows of Spotlight (`wire::Node::SpotlightRow`): the view says where each stands, and the
//! shell draws it there, over all that view draws and whatever box of it cuts it off, so no row reads
//! otherwise than what it runs and each is seen where it has its place. What
//! a screen reader is told of it stays where the view put it, so the rows are read in their order.
use super::*;
use std::rc::Rc;

pub struct DrawnRow {
    /// Tells of the row and shows nothing; it lies over the row's place, out of sight too.
    pub said: AnyElement,
    pub seen: AnyElement,
    /// The one picked stands over any other laid in its place.
    pub picked: bool,
}

/// How the shell draws a row by its number: `None` for a number it has no row for.
pub type DrawsRow = Rc<dyn Fn(u64, &mut Window, &mut App) -> Option<DrawnRow>>;

#[derive(Clone)]
pub struct SpotlightRows {
    pub tall: Pixels,
    pub draws: DrawsRow,
}

impl ViewTree {
    pub fn set_spotlight_rows(&mut self, rows: Option<SpotlightRows>, cx: &mut Context<Self>) {
        self.supplies.spotlight_rows = rows;
        self.redraw_spotlight_rows(cx);
    }

    /// The shell draws the rows otherwise than it last did.
    pub fn redraw_spotlight_rows(&mut self, cx: &mut Context<Self>) {
        let placed = self.index.all(&self.tree, index::Kind::SpotlightRow);
        let paths: Vec<AuthoredPath> = placed.into_iter().map(|place| place.path).collect();
        self.touch_all(&paths, cx);
        cx.notify();
    }

    /// The rows the tree places, in the order of the document.
    pub fn spotlight_rows(&self) -> Vec<u64> {
        let mut rows = Vec::new();
        for place in self.index.all(&self.tree, index::Kind::SpotlightRow) {
            let node = self.tree.node_at(&place.at);
            if let Some(wire::Node::SpotlightRow { row, .. }) = node
                && !rows.contains(row)
            {
                rows.push(*row);
            }
        }
        rows
    }

    pub(super) fn spotlight_row(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::SpotlightRow { id, row } = node else {
            unreachable!()
        };
        let rows = self.supplies.spotlight_rows.clone();
        let drawn = rows.and_then(|rows| Some((rows.tall, (rows.draws)(*row, window, cx)?)));
        let Some((tall, DrawnRow { said, seen, picked })) = drawn else {
            return div().into_any_element();
        };
        let line = div()
            .id(native_id(id))
            .relative()
            .flex_none()
            .w_full()
            .h(tall)
            .child(said);
        let Some(portal) = self.portal.clone() else {
            return line.child(seen).into_any_element();
        };
        self.owned().placed_in_an_outer_layer = true;
        line.child(deferred::never_cut_off(seen, usize::from(picked), &portal))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{DrawnRow, Rc, SpotlightRows, ViewTree, wire};
    use crate::render::test_style;
    use gpui_kit::{AppContext as _, IntoElement as _, StyleRefinement, Styled as _, div, px, rgb};

    /// Enter goes by where a row has its place, so one that has a place is drawn there.
    #[gpui_kit::test]
    fn a_row_in_a_box_that_cuts_it_off_is_drawn_all_the_same(cx: &mut gpui_kit::TestAppContext) {
        const SEEN: u32 = 0x00ff00;
        cx.update(gpui_kit::init);
        let row = wire::Node::SpotlightRow {
            id: wire::ElementIdWire::Integer(1),
            row: 7,
        };
        let shut = StyleRefinement::default().h(px(0.)).overflow_hidden();
        let root = wire::Node::Container(wire::ContainerNode {
            id: None,
            style: test_style(shut),
            interactivity: None,
            children: vec![row],
        });
        let window = cx.open_window(gpui_kit::size(px(200.), px(200.)), |_, cx| {
            let mut tree = ViewTree::new(root);
            let rows = SpotlightRows {
                tall: px(36.),
                draws: Rc::new(|row, _, _| {
                    (row == 7).then(|| DrawnRow {
                        said: div().into_any_element(),
                        seen: div().size_full().bg(rgb(SEEN)).into_any_element(),
                        picked: false,
                    })
                }),
            };
            tree.set_spotlight_rows(Some(rows), cx);
            tree
        });
        cx.update_window(window.into(), |_, window, cx| {
            crate::render::draw_frame(window, cx);
            let mut quads = window.painted_quads().into_iter();
            let seen = quads.find(|quad| quad.background.as_solid() == Some(rgb(SEEN).into()));
            let seen = seen.expect("the row is drawn");
            assert_eq!(seen.bounds.size.height.0, 36. * window.scale_factor());
        })
        .unwrap();
    }
}

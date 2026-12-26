//! What assistive technology asks a scroller for: a node brought into view, a node put at a
//! point, the next page. Each goes to its scroller as the wheel's scroll does, meant for it alone.

use accesskit::{Action, ActionData, NodeId, ScrollHint, ScrollUnit};
use std::iter;

use super::{Window, a11y::scroller_node_id};
use crate::{
    Along as _, App, Axis, Bounds, Modifiers, Pixels, PlatformInput, Point, ScrollDelta,
    ScrollEvent, ScrollTargetId, point, px, scroll_gesture::ScrollGesture,
};

impl Window {
    /// Whether `action` asked for a scroll, which is then done.
    pub(super) fn a11y_scroll(
        &mut self,
        node: NodeId,
        action: Action,
        data: Option<&ActionData>,
        cx: &mut App,
    ) -> bool {
        match (action, data) {
            (Action::ScrollIntoView, _) => {
                self.bring_into_view(node, cx);
                if let Some(ActionData::ScrollHint(hint)) = data {
                    self.scroll_to_edge(node, *hint, cx);
                }
            }
            (Action::ScrollToPoint, Some(ActionData::ScrollToPoint(to))) => {
                let to = point(to.x, to.y).map(|at| px(at as f32 / self.scale_factor()));
                self.scroll_around(node, |shown, _| to - shown.origin, cx);
            }
            (Action::ScrollUp, _) => self.scroll_on(node, Axis::Vertical, 1., data, cx),
            (Action::ScrollDown, _) => self.scroll_on(node, Axis::Vertical, -1., data, cx),
            (Action::ScrollLeft, _) => self.scroll_on(node, Axis::Horizontal, 1., data, cx),
            (Action::ScrollRight, _) => self.scroll_on(node, Axis::Horizontal, -1., data, cx),
            _ => return false,
        }
        true
    }

    /// Where a press reaches `node`, once its scrollers have brought it into sight if none did
    /// before. `None` when what lies over it would take the press.
    pub(super) fn a11y_press_point(&mut self, node: NodeId, cx: &mut App) -> Option<Point<Pixels>> {
        if let Some(position) = self.press_point(node) {
            return Some(position);
        }
        self.bring_into_view(node, cx);
        self.draw_if_dirty(cx);
        self.press_point(node)
    }

    /// Where within `node` a press reaches it now, or the nearest node around it that takes one.
    fn press_point(&self, node: NodeId) -> Option<Point<Pixels>> {
        let placed = |id: NodeId| self.a11y.node_bounds.get(&id);
        let node = placed(node)?;
        let hitbox = iter::successors(Some(node), |inner| placed(inner.within?))
            .find_map(|node| node.hitbox)?;
        self.rendered_frame.pressed_at(hitbox, node.bounds)
    }

    pub(super) fn draw_if_dirty(&mut self, cx: &mut App) {
        if self.invalidator.is_dirty() {
            self.draw(cx).clear(cx);
        }
    }

    /// The scrollers `node` stands in with the box of each, innermost first.
    fn scrollers_around(
        &self,
        node: NodeId,
    ) -> impl Iterator<Item = (ScrollTargetId, Bounds<Pixels>)> + '_ {
        let placed = |id: NodeId| self.a11y.node_bounds.get(&id);
        let around =
            move |scroller: ScrollTargetId| Some((scroller, placed(scroller_node_id(scroller))?));
        let innermost = placed(node).and_then(|node| around(node.scroller?));
        iter::successors(innermost, move |(_, placed)| around(placed.scroller?))
            .map(|(scroller, placed)| (scroller, placed.bounds))
    }

    /// Moves each scroller around `node` the least that shows it.
    fn bring_into_view(&mut self, node: NodeId, cx: &mut App) {
        let Some(mut shown) = self.a11y.node_bounds.get(&node).map(|node| node.bounds) else {
            return;
        };
        let mut moves = Vec::new();
        for (scroller, viewport) in self.scrollers_around(node) {
            let by = least(shown, viewport);
            shown = (shown + by).intersect(&viewport);
            moves.push((scroller, by));
        }
        for (scroller, by) in moves.into_iter().rev() {
            self.scroll_by(scroller, by, cx);
        }
    }

    fn scroll_to_edge(&mut self, node: NodeId, hint: ScrollHint, cx: &mut App) {
        let along = move |shown: Bounds<Pixels>, viewport: Bounds<Pixels>| {
            let start = viewport.origin - shown.origin;
            let end = viewport.bottom_right() - shown.bottom_right();
            match hint {
                ScrollHint::TopLeft => start,
                ScrollHint::BottomRight => end,
                ScrollHint::TopEdge => point(px(0.), start.y),
                ScrollHint::BottomEdge => point(px(0.), end.y),
                ScrollHint::LeftEdge => point(start.x, px(0.)),
                ScrollHint::RightEdge => point(end.x, px(0.)),
            }
        };
        self.scroll_around(node, along, cx);
    }

    /// Moves the scroller `node` stands in by what `by` makes of the node's box and its own.
    fn scroll_around(
        &mut self,
        node: NodeId,
        by: impl FnOnce(Bounds<Pixels>, Bounds<Pixels>) -> Point<Pixels>,
        cx: &mut App,
    ) {
        self.draw_if_dirty(cx);
        let innermost = self.scrollers_around(node).next();
        let shown = self.a11y.node_bounds.get(&node).map(|node| node.bounds);
        if let Some(((scroller, viewport), shown)) = innermost.zip(shown) {
            self.scroll_by(scroller, by(shown, viewport), cx);
        }
    }

    /// Moves the innermost scroller around `node` that has room that way: by its own length less a
    /// line, so what was last read stays in sight, or by a line when `data` asks for an item.
    fn scroll_on(
        &mut self,
        node: NodeId,
        axis: Axis,
        way: f32,
        data: Option<&ActionData>,
        cx: &mut App,
    ) {
        let line = self.line_height();
        let item = matches!(data, Some(ActionData::ScrollUnit(ScrollUnit::Item)));
        let scrollers: Vec<_> = self.scrollers_around(node).collect();
        for (scroller, viewport) in scrollers {
            let length = match item {
                true => line,
                false => (viewport.size.along(axis) - line).max(line),
            };
            let by = Point::default().apply_along(axis, |_| length * way);
            if self.scroll_by(scroller, by, cx) {
                break;
            }
        }
    }

    /// Sends `scroller` the scroll a wheel turned over it would, and no other scroller. Whether it
    /// had room for any of it.
    fn scroll_by(&mut self, scroller: ScrollTargetId, by: Point<Pixels>, cx: &mut App) -> bool {
        let mut moved = false;
        for delta in [point(by.x, px(0.)), point(px(0.), by.y)] {
            if delta == Point::default() {
                continue;
            }
            self.draw_if_dirty(cx);
            let Some(position) = self.in_sight(scroller) else {
                break;
            };
            let (pointer, modifiers) = (self.mouse_position, self.modifiers);
            let under_way =
                std::mem::replace(&mut self.scroll_gesture, ScrollGesture::meant_for(scroller));
            let scroll = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(delta),
                modifiers: Modifiers::default(),
                ..Default::default()
            };
            self.dispatch_event(PlatformInput::Scroll(scroll), cx);
            moved |= self.scroll_gesture.reached();
            self.scroll_gesture = under_way;
            self.mouse_position = pointer;
            self.modifiers = modifiers;
            self.mouse_hit_test = (self.rendered_frame).hit_test(pointer, self.captured_hitbox);
            self.reset_cursor_style(cx);
        }
        moved
    }

    /// The middle of what shows of `scroller`.
    fn in_sight(&self, scroller: ScrollTargetId) -> Option<Point<Pixels>> {
        let id = scroller_node_id(scroller);
        let whole = self.a11y.node_bounds.get(&id)?.bounds;
        let window = Bounds::new(Point::default(), self.viewport_size);
        let shown = (self.scrollers_around(id))
            .fold(whole.intersect(&window), |shown, (_, around)| {
                shown.intersect(&around)
            });
        (!shown.is_empty()).then(|| shown.center())
    }
}

/// The least that brings `shown` into `viewport`: nothing when it is all there, or fills it.
fn least(shown: Bounds<Pixels>, viewport: Bounds<Pixels>) -> Point<Pixels> {
    let start = viewport.origin - shown.origin;
    let end = viewport.bottom_right() - shown.bottom_right();
    let along = |start: Pixels, end: Pixels| {
        if start > px(0.) && end > px(0.) {
            start.min(end)
        } else if start < px(0.) && end < px(0.) {
            start.max(end)
        } else {
            px(0.)
        }
    };
    point(along(start.x, end.x), along(start.y, end.y))
}

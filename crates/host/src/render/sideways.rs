//! What takes a sideways drag itself in a tree's last draw, the frames it drew included, for the
//! phone's swipe from anywhere: a sideways scroller takes the ways it has room left to scroll, a node
//! hearing the wheel (a finger's pan) the way its `pans` declares, either way when it declares none,
//! as does a resize handle that is dragged sideways (`sensors.rs`).
//! And what hears a pinch, for the two fingers the phone's launcher reads.
use super::*;
use gpui_kit::Overflow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidewaysDrag {
    pub bounds: Bounds<Pixels>,
    pub only: Option<wire::Pans>,
}

impl SidewaysDrag {
    pub fn takes(&self, start: Point<Pixels>, moving_x: Pixels) -> bool {
        let goes_its_way = match self.only {
            None => true,
            Some(wire::Pans::Left) => moving_x < px(0.),
            Some(wire::Pans::Right) => moving_x > px(0.),
        };
        goes_its_way && self.bounds.contains(&start)
    }
}

#[derive(Clone, Copy)]
struct Ways {
    left: bool,
    right: bool,
}

impl Ways {
    fn of_a_pan(only: Option<wire::Pans>) -> Self {
        Self {
            left: only != Some(wire::Pans::Right),
            right: only != Some(wire::Pans::Left),
        }
    }

    fn left_to_scroll(handle: &ScrollHandle) -> Self {
        let offset = f32::from(handle.offset().x);
        let most = f32::from(handle.max_offset().x);
        Self {
            left: offset + most > 0.,
            right: offset < 0.,
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            left: self.left || other.left,
            right: self.right || other.right,
        }
    }

    fn drag_over(self, bounds: Bounds<Pixels>) -> Option<SidewaysDrag> {
        let only = match (self.left, self.right) {
            (false, false) => return None,
            (true, true) => None,
            (true, false) => Some(wire::Pans::Left),
            (false, true) => Some(wire::Pans::Right),
        };
        Some(SidewaysDrag { bounds, only })
    }
}

impl ViewTree {
    pub(super) fn mark_sideways(
        &mut self,
        mut element: Stateful<Div>,
        style: &gpui_kit::StyleRefinement,
        identified: bool,
        wheel: bool,
        pans: Option<wire::Pans>,
    ) -> Stateful<Div> {
        let sideways = identified && style.overflow.x == Some(Overflow::Scroll);
        let upright = identified && style.overflow.y == Some(Overflow::Scroll);
        let scrolls = sideways || upright;
        let locked = scrolls && crate::contract::os().facts().touch_first;
        if locked {
            element = element.restrict_scroll_to_axis();
        }
        if !(sideways || wheel) || !crate::contract::os().facts().touch_first {
            return element;
        }
        let handle = match scrolls {
            true => (self.scrolls.get(&self.authored_path)).map(|scroller| scroller.handle.clone()),
            false => None,
        };
        let panned = wheel.then(|| Ways::of_a_pan(pans));
        let owner = self.standing();
        let mark = canvas(
            move |bounds, window, _| {
                let scrolled = (handle.as_ref())
                    .filter(|_| sideways)
                    .map(Ways::left_to_scroll);
                let bounds = handle.as_ref().map_or(bounds, ScrollHandle::bounds);
                let shown = bounds.intersect(&window.content_mask().bounds);
                let in_sight = shown.size.width > px(0.) && shown.size.height > px(0.);
                let ways = [panned, scrolled].into_iter().flatten().reduce(Ways::or);
                let drag = ways
                    .filter(|_| in_sight)
                    .and_then(|ways| ways.drag_over(shown));
                owner.drags_sideways(drag);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        element.child(super::layout::over_padding(&style.padding, mark))
    }

    pub(super) fn mark_pinched(
        &mut self,
        element: Stateful<Div>,
        style: &gpui_kit::StyleRefinement,
    ) -> Stateful<Div> {
        if !crate::contract::os().facts().touch_first {
            return element;
        }
        let owner = self.standing();
        let mark = canvas(
            move |bounds, window, _| {
                let shown = bounds.intersect(&window.content_mask().bounds);
                let in_sight = shown.size.width > px(0.) && shown.size.height > px(0.);
                owner.hears_pinches(in_sight.then_some(shown));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        element.child(super::layout::over_padding(&style.padding, mark))
    }

    pub fn pinched(&self, cx: &App) -> Vec<Bounds<Pixels>> {
        let framed =
            (self.drawn_frame_trees(cx).into_iter()).flat_map(|frame| frame.read(cx).pinched(cx));
        self.pinched_drawn().into_iter().chain(framed).collect()
    }

    pub fn sideways(&self, cx: &App) -> Vec<SidewaysDrag> {
        let framed =
            (self.drawn_frame_trees(cx).into_iter()).flat_map(|frame| frame.read(cx).sideways(cx));
        self.sideways_drawn().into_iter().chain(framed).collect()
    }
}

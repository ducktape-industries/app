//! What takes a sideways drag itself in a tree's last draw, the frames it drew included, for the
//! phone's swipe from anywhere: a sideways scroller takes the ways it has room left to scroll, a node
//! hearing the wheel (a finger's pan) the way its `pans` declares, either way when it declares none,
//! as does a resize handle that is dragged sideways (`sensors.rs`). One pulled down takes neither. A web
//! page takes both ways: what it does with a finger it says to nobody outside it, and no page can stop a
//! swipe begun over it.
//! And what hears a pinch, for the two fingers the phone's launcher reads.
use super::*;
use gpui_kit::{DrawnBounds, Overflow};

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
            Some(wire::Pans::Down) => false,
        };
        goes_its_way && self.bounds.contains(&start)
    }
}

/// What takes a sideways drag, by the place a scroll takes along with the row it is in.
#[derive(Clone, Copy)]
pub(super) struct TakesDrags {
    pub(super) at: DrawnBounds,
    pub(super) only: Option<wire::Pans>,
}

#[derive(Clone, Copy)]
struct Ways {
    left: bool,
    right: bool,
}

impl Ways {
    fn of_a_pan(only: Option<wire::Pans>) -> Self {
        let (left, right) = match only {
            None => (true, true),
            Some(wire::Pans::Left) => (true, false),
            Some(wire::Pans::Right) => (false, true),
            Some(wire::Pans::Down) => (false, false),
        };
        Self { left, right }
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

    fn drags_over(self, at: DrawnBounds) -> Option<TakesDrags> {
        let only = match (self.left, self.right) {
            (false, false) => return None,
            (true, true) => None,
            (true, false) => Some(wire::Pans::Left),
            (false, true) => Some(wire::Pans::Right),
        };
        Some(TakesDrags { at, only })
    }
}

fn shown(at: DrawnBounds, window: &Window) -> Option<Bounds<Pixels>> {
    Some(at.was_shown(window)).filter(|shown| !shown.is_empty())
}

impl ViewTree {
    /// The box a web page stands in, laid over it.
    pub(super) fn mark_page(&self) -> Option<impl IntoElement + use<>> {
        if !crate::contract::os().facts().touch_first {
            return None;
        }
        let owner = self.standing();
        let mark = canvas(
            move |bounds, window, _| {
                let at = window.drawn_bounds(bounds);
                owner.drags_sideways(Some(TakesDrags { at, only: None }));
            },
            |_, _, _, _| {},
        );
        Some(mark.moving_along().absolute().inset_0())
    }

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
                let ways = [panned, scrolled].into_iter().flatten().reduce(Ways::or);
                let at = window.drawn_bounds(bounds);
                owner.drags_sideways(ways.and_then(|ways| ways.drags_over(at)));
            },
            |_, _, _, _| {},
        )
        .moving_along()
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
                owner.hears_pinches(window.drawn_bounds(bounds));
            },
            |_, _, _, _| {},
        )
        .moving_along()
        .showing(gpui_kit::Shows::Nothing)
        .absolute()
        .inset_0();
        element.child(super::layout::over_padding(&style.padding, mark))
    }

    pub fn pinched(&self, window: &Window, cx: &App) -> Vec<Bounds<Pixels>> {
        let framed = (self.drawn_frame_trees(cx).into_iter())
            .flat_map(|frame| frame.read(cx).pinched(window, cx));
        (self.pinched_drawn().into_iter())
            .filter_map(|at| shown(at, window))
            .chain(framed)
            .collect()
    }

    pub fn sideways(&self, window: &Window, cx: &App) -> Vec<SidewaysDrag> {
        let framed = (self.drawn_frame_trees(cx).into_iter())
            .flat_map(|frame| frame.read(cx).sideways(window, cx));
        let taken = |TakesDrags { at, only }| {
            let bounds = shown(at, window)?;
            Some(SidewaysDrag { bounds, only })
        };
        (self.sideways_drawn().into_iter())
            .filter_map(taken)
            .chain(framed)
            .collect()
    }
}

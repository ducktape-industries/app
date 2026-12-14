//! What takes a sideways drag itself in a tree's last draw, the frames it drew included, for the
//! phone's swipe from anywhere: a sideways scroller with room to scroll takes either way, a node
//! hearing the wheel (a finger's pan) takes the way its `pans` declares, either way when it declares none.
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
        let only = match sideways {
            true => None,
            false => pans,
        };
        let drawn = self.owned().sideways.clone();
        let mark = canvas(
            move |bounds, window, _| {
                let (bounds, takes) = match &handle {
                    Some(handle) => (handle.bounds(), wheel || handle.max_offset().x > px(0.)),
                    None => (bounds, true),
                };
                let shown = bounds.intersect(&window.content_mask().bounds);
                if takes && shown.size.width > px(0.) && shown.size.height > px(0.) {
                    drawn.borrow_mut().push(SidewaysDrag {
                        bounds: shown,
                        only,
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        element.child(super::layout::over_padding(&style.padding, mark))
    }

    pub fn sideways(&self, cx: &App) -> Vec<SidewaysDrag> {
        let framed =
            (self.drawn_frame_trees(cx).into_iter()).flat_map(|frame| frame.read(cx).sideways(cx));
        self.sideways_drawn().into_iter().chain(framed).collect()
    }
}

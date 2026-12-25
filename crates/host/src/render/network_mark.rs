//! What a network wears wherever the app draws it, its own logo or what stands for it: in the network's place, in the
//! middle of a screen that waits, and on its way between the two (`opening.rs`).
use super::Worn;
use super::app_mark::paint_mark;
use gpui_kit::{
    AnyElement, Bounds, Corners, Div, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled,
    Window, canvas, div,
};

impl Worn {
    pub(super) fn paint(&self, within: Bounds<Pixels>, drawn_out: f32, window: &mut Window) {
        match self {
            Self::Nothing => paint_mark(within, drawn_out, window),
            Self::Unread => {}
            Self::Picture(logo) => {
                logo.paint(within, &ObjectFit::Contain, Corners::default(), window)
            }
        }
    }
}

pub fn network_mark(worn: &Worn, size: Pixels, initial: impl IntoElement + Styled) -> AnyElement {
    if *worn == Worn::Nothing {
        return initial
            .size(size)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .into_any_element();
    }
    worn_mark(worn.clone(), size).into_any_element()
}

pub(super) fn worn_mark(worn: Worn, side: Pixels) -> Div {
    let painted = canvas(
        |_, _, _| (),
        move |at, (), window, _| worn.paint(at, 1., window),
    );
    let painted = painted.moving_along().size_full();
    div().size(side).flex_none().child(painted)
}

#[cfg(test)]
mod tests {
    use super::super::KeptPicture;
    use super::*;
    use gpui_kit::{
        Context, InteractiveElement as _, Render, TestAppContext, VisualTestContext, px, size,
    };

    struct Tile(Worn);

    impl Render for Tile {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let letter = div().debug_selector(|| "initial".to_owned()).child("N");
            network_mark(&self.0, px(32.), letter)
        }
    }

    #[gpui_kit::test]
    fn a_logo_is_drawn_in_the_frame_that_asks_for_it_and_a_letter_only_where_there_is_none(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (tile, cx) = cx.add_window_view(|_, _| Tile(Worn::Nothing));
        let slot = size(px(32.), px(32.));
        let shows = |worn: Worn, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                tile.update(cx, |tile, cx| {
                    tile.0 = worn;
                    cx.notify();
                });
                crate::render::draw_frame(window, cx);
                window.painted_images().len()
            })
        };
        assert_eq!(shows(Worn::Nothing, cx), 0);
        assert_eq!(cx.debug_bounds("initial").map(|at| at.size), Some(slot));
        let logos = [1, 2].map(|shade| (Worn::Picture(KeptPicture::of_shade(shade)), 1));
        for (worn, pictures) in [(Worn::Unread, 0)].into_iter().chain(logos) {
            assert_eq!(shows(worn, cx), pictures);
            assert_eq!(cx.debug_bounds("initial"), None);
        }
        assert_eq!(shows(Worn::Nothing, cx), 0);
        assert!(cx.debug_bounds("initial").is_some());
    }
}

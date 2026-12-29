//! What stands across the screen under the status bar, the page begun under it: what goes on elsewhere (`going_on`), and
//! under that what failed (`notice`). It slides out from under the bar, and back.

use ducktape_host::a11y;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Styled as _, Window, div, px, size,
};

/// The strip in one frame, its height in it, and the height it settles at: none when it is going.
pub(super) struct Strip {
    pub(super) drawn: AnyElement,
    pub(super) height: Pixels,
    pub(super) settled: Pixels,
}

/// Where a strip stands once it has come, and what is under its words.
pub(super) struct Stands {
    pub(super) top: Pixels,
    pub(super) width: Pixels,
    pub(super) tall: Pixels,
    pub(super) ground: Hsla,
}

pub(super) fn tall(
    words: impl IntoElement,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    let mut words = words.into_any_element();
    words.layout_as_root(room, window, cx).height
}

impl Strip {
    pub(super) fn of(
        id: &'static str,
        stands: Stands,
        (progress, slides, leaving): (f32, bool, bool),
        whole: Div,
    ) -> Self {
        let Stands {
            top,
            width,
            tall,
            ground,
        } = stands;
        let (height, opacity) = match slides {
            true => (tall * progress, 1.),
            false => (tall, progress),
        };
        let drawn = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .absolute()
            .top(top)
            .left_0()
            .w(width)
            .h(height)
            .overflow_hidden()
            .opacity(opacity)
            .bg(ground)
            .child(whole.absolute().bottom_0().left_0().w(width).h(tall));
        let (drawn, settled) = match leaving {
            true => (a11y::leaving(drawn), px(0.)),
            false => (drawn, tall),
        };
        Self {
            drawn: drawn.into_any_element(),
            height,
            settled,
        }
    }
}

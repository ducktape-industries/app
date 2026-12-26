//! The bar across the top, whole where everything in it fits side by side and folded where it does not. Which
//! of the two is settled as the bar is laid out, from what the whole one asks there and then: nothing
//! of the last frame is kept for it, and no frame is drawn again after it.

use super::{Bar, Chrome};
use crate::shell::ink::Ink;
use gpui_kit::*;

pub(super) struct Fitted {
    chrome: WeakEntity<Chrome>,
    bar: Bar,
}

impl Fitted {
    pub(super) fn new(chrome: WeakEntity<Chrome>, bar: Bar) -> Self {
        Self { chrome, bar }
    }

    fn drawn(&self, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.bar.dark);
        self.chrome
            .update(cx, |chrome, cx| {
                chrome.bar(&self.bar, narrow, &ink, window, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Element for Fitted {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let room = bounds.size.map(AvailableSpace::Definite);
        let side_by_side = size(AvailableSpace::MaxContent, room.height);
        let mut whole = self.drawn(false, window, cx);
        let asks = whole.layout_as_root(side_by_side, window, cx).width;
        let mut fits = match asks > bounds.size.width {
            true => self.drawn(true, window, cx),
            false => whole,
        };
        fits.layout_as_root(room, window, cx);
        fits.prepaint_at(bounds.origin, window, cx);
        fits
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        fits: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        fits.paint(window, cx);
    }
}

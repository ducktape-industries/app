//! A field's pixels, as an element of its tree. The row they ask to have in sight, as the keys come,
//! typing moves the caret or a keyboard covers more, is brought there by the scroller around the field
//! in the tree. In a drawing that asks for none, a container that scrolls goes along with what comes
//! or goes above a field with the keys, and the field stays where it is on the screen (AX-132). A list
//! keeps its rows in place by itself.
//!
//! A frame may be drawn more than once before it is shown, so a drawing only says where the
//! container goes, and it goes there after. What is above the field may be as tall as the container
//! is scrolled (`wire::Follows`), so between two frames of the view it goes one way only: turned
//! back by its own move it could go to and fro for ever.
use super::*;
use crate::runtime::Reveal;

/// The pixels of the field at `path`, drawn in the layer that begins at `layer`.
pub(super) struct Typed {
    pub(super) tree: gpui_kit::WeakEntity<ViewTree>,
    pub(super) path: AuthoredPath,
    pub(super) layer: usize,
    pub(super) pixels: AnyElement,
}

/// Where a field with the keys was drawn, from the top of the scroller around it, and how far that
/// was scrolled.
#[derive(Clone, Copy)]
pub(super) struct Stood {
    top: Pixels,
    scrolled: Pixels,
}

impl ViewTree {
    fn field_drawn(
        &mut self,
        path: &AuthoredPath,
        layer: usize,
        drawn: Bounds<Pixels>,
        asks_to_be_shown: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.fields.get(path) else {
            return;
        };
        let (stood, has_the_keys) = (field.stood, field.is_focused(window, cx));
        let scroller = (self.nearest_above(path, layer))
            .filter(|_| has_the_keys)
            .and_then(|(key, _)| Some((key.to_vec(), self.down_handle(key)?)));
        let Some((scroller, handle)) = scroller else {
            if let Some(field) = self.fields.get_mut(path) {
                (field.stood, field.goes_to) = (None, None);
            }
            return;
        };
        let stands = Stood {
            top: drawn.top() - handle.bounds().top(),
            scrolled: handle.offset().y,
        };
        let stood = stood.filter(|it| !asks_to_be_shown && it.scrolled == stands.scrolled);
        let stays = stood.is_some_and(|it| (stands.top - it.top).abs() < px(1.));
        let goes_to = (stood.filter(|_| !stays))
            .and_then(|it| self.goes_along(&scroller, &handle, it, stands, drawn.size.height));
        if let Some(field) = self.fields.get_mut(path) {
            field.goes_to = goes_to;
            if !stays && goes_to.is_none() {
                field.stood = Some(stands);
            }
        }
        if goes_to.is_some() {
            let (tree, path) = (cx.entity().downgrade(), path.clone());
            cx.defer(move |cx| {
                let _ = tree.update(cx, |tree, cx| tree.went_along(&path, &scroller, cx));
            });
        }
    }

    /// Where the field stands once its scroller has gone along with what came or went above it.
    fn goes_along(
        &self,
        scroller: &[wire::ElementIdWire],
        handle: &ScrollHandle,
        stood: Stood,
        stands: Stood,
        height: Pixels,
    ) -> Option<Stood> {
        let by = stands.top - stood.top;
        let was_in_sight = stood.top < handle.bounds().size.height && stood.top + height > px(0.);
        let goes_with_its_end = (self.follows.get(scroller)).is_some_and(|it| it.following);
        let turns_back = self.went_down.is_some_and(|down| down != (by > px(0.)));
        if !was_in_sight || goes_with_its_end || turns_back {
            return None;
        }
        let scrolled = (stands.scrolled - by).clamp(-handle.max_offset().y, px(0.));
        (scrolled != stands.scrolled).then(|| Stood {
            top: stands.top + scrolled - stands.scrolled,
            scrolled,
        })
    }

    /// Moves the scroller to where the last drawing of the field said, if nothing moved it since.
    fn went_along(
        &mut self,
        path: &AuthoredPath,
        scroller: &[wire::ElementIdWire],
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.down_handle(scroller) else {
            return;
        };
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        let offset = handle.offset();
        let Some(to) = (field.goes_to.take())
            .filter(|_| field.stood.is_some_and(|it| it.scrolled == offset.y))
        else {
            return;
        };
        field.stood = Some(to);
        self.went_down = Some(to.scrolled < offset.y);
        handle.set_offset(point(offset.x, to.scrolled));
        self.touch(scroller, cx);
    }
}

impl Typed {
    fn reveals(&self, field: Bounds<Pixels>, row: Bounds<Pixels>, cx: &mut App) {
        let request = Reveal::Field {
            top: f32::from(field.top()),
            bottom: f32::from(field.bottom()),
            line_top: f32::from(row.top()),
            line_bottom: f32::from(row.bottom()),
        };
        let (tree, path, layer) = (self.tree.clone(), self.path.clone(), self.layer);
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| {
                tree.reveal_around(&path, layer, request, cx);
            });
        });
    }
}

impl Element for Typed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.pixels.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let asked_before = window.take_autoscroll();
        self.pixels.prepaint(window, cx);
        let row = window.take_autoscroll();
        let asks = row.is_some();
        if let Some(asked) = asked_before {
            window.request_autoscroll(asked);
        }
        if let Some(row) = row {
            self.reveals(bounds, row, cx);
        }
        let _ = self.tree.update(cx, |tree, cx| {
            tree.field_drawn(&self.path, self.layer, bounds, asks, window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.pixels.paint(window, cx);
    }
}

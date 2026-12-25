//! A field's pixels, as an element of its tree. The row they ask to have in sight, as typing moves
//! the caret, is brought there by the scroller around the field in the tree.
use super::*;
use crate::runtime::Reveal;

/// The pixels of the field at `path`, drawn in the layer that begins at `layer`.
pub(super) struct Typed {
    pub(super) tree: gpui_kit::WeakEntity<ViewTree>,
    pub(super) path: AuthoredPath,
    pub(super) layer: usize,
    pub(super) pixels: AnyElement,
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
        if let Some(asked) = asked_before {
            window.request_autoscroll(asked);
        }
        if let Some(row) = row {
            self.reveals(bounds, row, cx);
        }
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

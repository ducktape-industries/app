//! A field's pixels, as an element of its tree. The row they ask to have in sight, as the keys come,
//! typing moves the caret or a keyboard covers more, is brought there by the scroller around the field
//! in the tree. In a drawing that asks for none, a container that scrolls goes along with what comes
//! or goes above a field with the keys, and the field stays where it is on the screen (AX-132): but
//! where the person opened something there since, that has the container go along (AX-140). A list
//! keeps its rows in place by itself.
//!
//! A frame may be drawn more than once before it is shown, and a drawing that is given up may have the
//! field elsewhere. So a drawing only says where the field is and which line it asks for, and what the
//! last one said is answered once the frame is whole. What is above the field may be as tall as the
//! container is scrolled (`wire::Follows`), so between two frames of the view it goes one way only:
//! turned back by its own move it could go to and fro for ever.
use super::*;
use crate::runtime::Reveal;

/// The pixels of the field at `path`.
pub(super) struct Typed {
    pub(super) tree: gpui_kit::WeakEntity<ViewTree>,
    pub(super) path: AuthoredPath,
    pub(super) pixels: AnyElement,
}

/// What a drawing of a field said.
pub(super) struct Said {
    drawn: gpui_kit::DrawnBounds,
    /// How far the scroller around it was scrolled.
    scrolled: Option<Pixels>,
    /// From where to where, down from its top, it asks to be in sight.
    line: Option<[Pixels; 2]>,
}

/// Where a field with the keys was shown, from the top of the scroller around it, and how far that
/// was scrolled.
#[derive(Clone, Copy)]
pub(super) struct Stood {
    top: Pixels,
    scrolled: Pixels,
}

impl ViewTree {
    pub(super) fn row_typed_in(
        &self,
        list: &AuthoredPath,
        window: &Window,
        cx: &App,
    ) -> Option<usize> {
        let mut fields = self.fields.iter().filter(|(it, _)| it.starts_with(list));
        let field = fields.find(|(_, field)| field.is_focused(window));
        let typed_in =
            (field.map(|(path, _)| path)).or_else(|| self.frame_with_the_keys(list, window, cx))?;
        self.tree.row(typed_in.get(..=list.len())?)
    }

    /// Whether what is typed goes to a field in what floats from `node`, and not to one beside that.
    pub(super) fn is_typed_in_over(&self, node: &AuthoredPath, window: &Window) -> bool {
        self.fields.iter().any(|(path, field)| {
            path.starts_with(node) && field.layer > node.len() && field.is_typed_in(window)
        })
    }

    fn scroller_around(
        &self,
        path: &AuthoredPath,
    ) -> Option<(Vec<wire::ElementIdWire>, ScrollHandle)> {
        let layer = self.fields.get(path)?.layer;
        let (key, _) = self.nearest_above(path, layer)?;
        Some((key.to_vec(), self.down_handle(key)?))
    }

    fn field_drawn(
        &mut self,
        path: &AuthoredPath,
        bounds: Bounds<Pixels>,
        line: Option<[Pixels; 2]>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scroller = self.scroller_around(path);
        let scrolled = scroller.map(|(_, handle)| handle.offset().y);
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        let says_something = line.is_some() | field.is_focused(window);
        if !says_something {
            (field.stood, field.said) = (None, None);
            return;
        }
        let earlier = field.said.take();
        let will_be_answered = earlier.is_some();
        field.said = Some(Said {
            drawn: window.drawn_bounds(bounds),
            scrolled,
            line: line.or(earlier.and_then(|it| it.line)),
        });
        if !will_be_answered {
            let (tree, path) = (cx.entity().downgrade(), path.clone());
            window.defer(cx, move |window, cx| {
                let _ = tree.update(cx, |tree, cx| tree.field_shown(&path, window, cx));
            });
        }
    }

    /// Answers what the last drawing of the field in this frame said: brings the line it asked for in
    /// sight, or has its scroller go along, if nothing moved that since.
    fn field_shown(&mut self, path: &AuthoredPath, window: &Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        let layer = field.layer;
        let Some(Said {
            drawn,
            scrolled,
            line,
        }) = field.said.take()
        else {
            return;
        };
        let bounds = drawn.was(window);
        if let Some([top, bottom]) = line {
            let wanted = Reveal::Field {
                top: f32::from(bounds.top()),
                bottom: f32::from(bounds.bottom()),
                line_top: f32::from(bounds.top() + top),
                line_bottom: f32::from(bounds.top() + bottom),
            };
            self.reveal_around(path, layer, wanted, cx);
        }
        let scroller = self.scroller_around(path);
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        let around = (scroller.zip(scrolled)).filter(|_| field.is_focused(window));
        let Some(((scroller, handle), scrolled)) = around else {
            field.stood = None;
            return;
        };
        let stands = Stood {
            top: bounds.top() - handle.bounds().top(),
            scrolled,
        };
        let stood = (field.stood).filter(|it| line.is_none() && it.scrolled == scrolled);
        let stays = stood.is_some_and(|it| (stands.top - it.top).abs() < px(1.));
        if stays {
            return;
        }
        let offset = handle.offset();
        let goes_to = (stood.filter(|_| offset.y == scrolled))
            .and_then(|it| self.goes_along(&scroller, &handle, it, stands, bounds.size.height));
        if let Some(field) = self.fields.get_mut(path) {
            field.stood = Some(goes_to.unwrap_or(stands));
        }
        if let Some(to) = goes_to {
            self.went_down = Some(to.scrolled < offset.y);
            handle.set_offset(point(offset.x, to.scrolled));
            self.touch(&scroller, cx);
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
        let goes_with_the_opened = self.goes_along_with_what_opened(scroller);
        if !was_in_sight || goes_with_its_end || goes_with_the_opened || turns_back {
            return None;
        }
        let scrolled = (stands.scrolled - by).clamp(-handle.max_offset().y, px(0.));
        (scrolled != stands.scrolled).then(|| Stood {
            top: stands.top + scrolled - stands.scrolled,
            scrolled,
        })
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

    /// Where the field is matters while it has the keys, and it is drawn wherever it goes then.
    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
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
        let line = row.map(|row| [row.top() - bounds.top(), row.bottom() - bounds.top()]);
        let _ = self.tree.update(cx, |tree, cx| {
            tree.field_drawn(&self.path, bounds, line, window, cx);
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

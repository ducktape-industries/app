//! A focused field's pixels, in its seat's tree or in a frame drawn inside it, drawn over its slot
//! by the seat, outside the pane's cached tree: its keys and its caret redraw the field alone.
use super::*;
use gpui_kit::AvailableSpace;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Place {
    bounds: Bounds<Pixels>,
    mask: gpui_kit::ContentMask<Pixels>,
    text: gpui_kit::TextStyleRefinement,
    scopes: Option<Vec<super::pointer::ScopeKey>>,
}

/// The field this render lets float, where its slot was laid, and whether it still floats.
pub(super) struct Floating {
    path: AuthoredPath,
    floats: Rc<Cell<bool>>,
    place: Rc<RefCell<Option<Place>>>,
}

impl Floating {
    pub(super) fn sink(&self) {
        self.floats.set(false);
    }
}

/// A field's place in its tree: its pixels laid out there, and drawn there unless it floats.
pub(super) struct Slot {
    tree: Entity<ViewTree>,
    path: AuthoredPath,
    pixels: AnyElement,
    floats: Rc<Cell<bool>>,
    place: Rc<RefCell<Option<Place>>>,
}

pub(super) fn slot(
    tree: Entity<ViewTree>,
    path: AuthoredPath,
    pixels: AnyElement,
    floats: bool,
) -> (Slot, Option<Floating>) {
    let slot = Slot {
        tree,
        path,
        pixels,
        floats: Rc::new(Cell::new(floats)),
        place: Rc::default(),
    };
    let floating = floats.then(|| Floating {
        path: slot.path.clone(),
        floats: slot.floats.clone(),
        place: slot.place.clone(),
    });
    (slot, floating)
}

fn text_refinement(style: gpui_kit::TextStyle) -> gpui_kit::TextStyleRefinement {
    let gpui_kit::TextStyle {
        color,
        font_family,
        font_features,
        font_fallbacks,
        font_size,
        line_height,
        font_weight,
        font_style,
        background_color,
        underline,
        strikethrough,
        white_space,
        text_overflow,
        text_align,
        line_clamp,
    } = style;
    gpui_kit::TextStyleRefinement {
        color: Some(color),
        font_family: Some(font_family),
        font_features: Some(font_features),
        font_fallbacks,
        font_size: Some(font_size),
        line_height: Some(line_height),
        font_weight: Some(font_weight),
        font_style: Some(font_style),
        background_color,
        underline,
        strikethrough,
        white_space: Some(white_space),
        text_overflow,
        text_align: Some(text_align),
        line_clamp,
    }
}

impl IntoElement for Slot {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Slot {
    type RequestLayoutState = ();
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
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
    ) -> bool {
        let floats = self.floats.get();
        match floats {
            true => {
                *self.place.borrow_mut() = Some(Place {
                    bounds,
                    mask: window.content_mask(),
                    text: text_refinement(window.text_style()),
                    scopes: super::pointer::stack(window, cx),
                });
            }
            false => {
                layout::prepaint_field(&self.tree, &self.path, bounds, window, cx, |window, cx| {
                    self.pixels.prepaint(window, cx);
                });
            }
        }
        floats
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        floated: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !*floated {
            self.pixels.paint(window, cx);
        }
    }
}

/// A seat's tree as a shell draws it: the cached tree, then the field floating over it.
pub struct Seated {
    tree: Entity<ViewTree>,
    view: AnyElement,
    floated: Option<(AnyElement, Place)>,
}

pub fn seated(tree: Entity<ViewTree>) -> Seated {
    let view = gpui_kit::AnyView::from(tree.clone())
        .cached(gpui_kit::StyleRefinement::default().size_full())
        .into_any_element();
    Seated {
        tree,
        view,
        floated: None,
    }
}

fn floating_tree(tree: &Entity<ViewTree>, cx: &App) -> Option<Entity<ViewTree>> {
    let drawn = tree.read(cx);
    if drawn.floating.is_some() {
        return Some(tree.clone());
    }
    (drawn.drawn_frame_trees(cx).iter()).find_map(|inner| floating_tree(inner, cx))
}

fn float(
    seated: &Entity<ViewTree>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(AnyElement, Place)> {
    let tree = &floating_tree(seated, cx)?;
    let (path, place, key) = {
        let drawn = tree.read(cx);
        let floating = drawn.floating.as_ref()?;
        let place = floating.place.borrow().clone()?;
        (floating.path.clone(), place, drawn.perf_key)
    };
    let _timed = key.and_then(|key| {
        crate::perf::count(key, "floats", 1);
        crate::perf::time(key, "float.prepaint")
    });
    let pixels = tree.update(cx, |tree, cx| tree.field_pixels(&path, window, cx))?;
    let mut element = div()
        .id(host_id("floating"))
        .w(place.bounds.size.width)
        .h(place.bounds.size.height)
        .child(pixels)
        .into_any_element();
    window.with_text_style(Some(place.text.clone()), |window| {
        window.with_content_mask(Some(place.mask), |window| {
            super::pointer::within(place.scopes.clone(), window, cx, |window, cx| {
                layout::prepaint_field(tree, &path, place.bounds, window, cx, |window, cx| {
                    element.prepaint_as_root(
                        place.bounds.origin,
                        place.bounds.size.map(AvailableSpace::Definite),
                        window,
                        cx,
                    );
                });
            })
        })
    });
    let regrown = tree.read(cx).field_regrown(&path, cx);
    if regrown {
        let tree = tree.downgrade();
        cx.defer(move |cx| {
            let _ = tree.update(cx, |_, cx| cx.notify());
        });
    }
    Some((element, place))
}

impl IntoElement for Seated {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Seated {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.tree.update(cx, |tree, _| tree.seated = true);
        (self.view.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.view.prepaint(window, cx);
        self.floated = float(&self.tree, window, cx);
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
        self.view.paint(window, cx);
        let key = self.tree.read(cx).perf_key;
        let Some((element, place)) = &mut self.floated else {
            return;
        };
        let _timed = key.and_then(|key| crate::perf::time(key, "float.paint"));
        window.with_text_style(Some(place.text.clone()), |window| {
            window.with_content_mask(Some(place.mask), |window| element.paint(window, cx))
        });
    }
}

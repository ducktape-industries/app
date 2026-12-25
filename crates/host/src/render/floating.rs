//! A focused field's pixels, in its seat's tree or in a frame drawn inside it, drawn over its slot
//! by the seat as a part of its own, outside the pane's cached tree: its keys and its caret draw the
//! field alone.
use super::*;
use gpui_kit::AvailableSpace;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Place {
    bounds: Bounds<Pixels>,
    mask: gpui_kit::ContentMask<Pixels>,
    text: gpui_kit::TextStyleRefinement,
    scopes: super::pointer::Scopes,
}

/// The field that floats and where its slot was laid, held by the owner whose drawing the slot is in.
pub(super) struct Floating {
    path: AuthoredPath,
    layer: usize,
    place: RefCell<Option<Place>>,
}

/// A field's place in its tree: its pixels laid out there, and drawn there unless it floats.
pub(super) struct Slot {
    tree: Entity<ViewTree>,
    path: AuthoredPath,
    layer: usize,
    pixels: AnyElement,
    floating: Option<Rc<Floating>>,
    floats_here: bool,
}

pub(super) fn slot(
    tree: Entity<ViewTree>,
    path: AuthoredPath,
    layer: usize,
    pixels: AnyElement,
    floats: bool,
) -> Slot {
    let floating = floats.then(|| {
        Rc::new(Floating {
            path: path.clone(),
            layer,
            place: RefCell::default(),
        })
    });
    Slot {
        tree,
        path,
        layer,
        pixels,
        floating,
        floats_here: false,
    }
}

impl Slot {
    pub(super) fn floating(&self) -> Option<Rc<Floating>> {
        self.floating.clone()
    }
}

impl ViewTree {
    pub(super) fn seat(&mut self, seated: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.seated, seated) != seated {
            cx.notify();
        }
    }

    pub(super) fn let_fields_float(&mut self, covered: bool, cx: &mut Context<Self>) {
        let may = self.seated && !covered;
        if std::mem::replace(&mut self.fields_may_float, may) != may {
            self.touch_owners(cx, |owned| owned.draws_by_fields_that_float);
        }
    }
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

impl Element for Slot {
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
        match &self.floating {
            Some(floating) => {
                window.draw_on_each_scroll();
                if let Some(seat) = window.provided::<FloatsIn>() {
                    window.drawn_in(seat.0);
                }
                *floating.place.borrow_mut() = Some(Place {
                    bounds,
                    mask: window.content_mask(),
                    text: text_refinement(window.text_style()),
                    scopes: super::pointer::Scopes::around(window),
                });
            }
            None => {
                let (tree, path, layer) = (&self.tree, &self.path, self.layer);
                layout::prepaint_field(tree, path, layer, bounds, window, cx, |window, cx| {
                    self.pixels.prepaint(window, cx);
                });
                let regrown = self.floats_here && self.tree.read(cx).field_regrown(&self.path, cx);
                if regrown {
                    let path = self.path.clone();
                    self.tree.update(cx, |tree, cx| tree.touch_next(path, cx));
                }
            }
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
        if self.floating.is_none() {
            self.pixels.paint(window, cx);
        }
    }
}

/// The gpui view that draws the floating field of the trees in it.
struct FloatsIn(gpui_kit::EntityId);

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
    if drawn.floating.strong_count() > 0 {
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
    let (path, layer, place, key) = {
        let drawn = tree.read(cx);
        let floating = drawn.floating.upgrade()?;
        let place = floating.place.borrow().clone()?;
        let (path, layer) = (floating.path.clone(), floating.layer);
        (path, layer, place, drawn.perf_key)
    };
    let _timed = key.and_then(|key| {
        crate::perf::count(key, "floats", 1);
        crate::perf::time(key, "float.prepaint")
    });
    let (drawn, at) = (tree.clone(), path.clone());
    let pixels = gpui_kit::part(move |window, cx| {
        let pixels = drawn.update(cx, |tree, cx| tree.field_pixels(&at, true, window, cx));
        let floated = pixels.map(|pixels| Slot {
            floats_here: true,
            ..slot(drawn.clone(), at.clone(), layer, pixels, false)
        });
        div().size_full().children(floated)
    });
    let mut element = div()
        .id(host_id("floating"))
        .w(place.bounds.size.width)
        .h(place.bounds.size.height)
        .child(pixels)
        .into_any_element();
    window.with_text_style(Some(place.text.clone()), |window| {
        window.with_content_mask(Some(place.mask), |window| {
            window.provide(place.scopes.clone(), |window| {
                element.prepaint_as_root(
                    place.bounds.origin,
                    place.bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
            })
        })
    });
    Some((element, place))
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
        self.tree.update(cx, |tree, cx| tree.seat(true, cx));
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
        let seat = FloatsIn(window.current_view());
        window.provide(seat, |window| self.view.prepaint(window, cx));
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

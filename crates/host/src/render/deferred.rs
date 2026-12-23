//! A view's layer and a desk window's. A view's deferred draws are drawn by a
//! portal by priority, its pane's (its embedder's, for a frame lent it) or a dialog's own inside the dialog: over the
//! view, under the pane above it and every host layer. Desk windows draw masked.
use super::*;
use gpui_base::ScrollbarHandle as _;
use gpui_kit::AvailableSpace;
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

type Scopes = Rc<RefCell<Option<Vec<super::pointer::ScopeKey>>>>;
type Mask = Rc<Cell<Option<gpui_kit::ContentMask<Pixels>>>>;
pub(super) type Portal = Rc<RefCell<Vec<Placed>>>;

#[derive(Clone)]
pub(super) struct Lent {
    pub(super) portal: Portal,
    pub(super) body: Option<gpui_kit::Size<Pixels>>,
    pub(super) screen: Option<super::screen::Screen>,
}

pub(super) fn lent() -> Option<Lent> {
    LENT.with_borrow(Clone::clone)
}

/// The host's band, over every window's rank and every priority a view
/// asks for: each window draws at its rank (`PaneLayer`), and a view's
/// draws inside its window's; the host's layers over the desk (its dialogs,
/// the bar's menus, what was done) defer at `HOST_BAND + n`, so no window and
/// no view draw paints or takes a click above them.
pub const HOST_BAND: usize = usize::MAX / 2;

pub(super) const VIEW_CEILING: usize = 16;

pub(super) const CHROME_LAYER: usize = HOST_BAND - 1;

pub(super) fn over_window(layer: Portaled) -> gpui_kit::Deferred {
    gpui_kit::deferred(layer.into_any_element()).with_priority(CHROME_LAYER)
}

thread_local! {
    static DRAINING: RefCell<Vec<Portal>> = const { RefCell::new(Vec::new()) };
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    static LENT: RefCell<Option<Lent>> = const { RefCell::new(None) };
}

pub(super) struct Placed {
    key: u64,
    priority: usize,
    bounds: Option<Bounds<Pixels>>,
    element: AnyElement,
}

impl ViewTree {
    pub(super) fn deferred(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Deferred {
            content, priority, ..
        } = node
        else {
            unreachable!()
        };
        let Some(portal) = self.portal.clone() else {
            return self.node(content, window, cx);
        };
        self.owned().placed_in_an_outer_layer = true;
        let content = self.node(content, window, cx);
        let lent = self.lent.as_ref().map(|lent| lent.portal.clone());
        let content = match lent.is_some_and(|lent| Rc::ptr_eq(&lent, &portal)) {
            true => super::pointer::lifted(cx.entity_id(), content),
            false => content,
        };
        deferred(content, *priority, &portal).into_any_element()
    }

    pub(super) fn in_own_portal(
        &mut self,
        own: bool,
        lower: impl FnOnce(&mut Self) -> AnyElement,
    ) -> (AnyElement, Option<Portaled>) {
        if !own {
            return (lower(self), None);
        }
        let portal = Portal::default();
        let around = self.portal.replace(portal.clone());
        let lowered = lower(self);
        self.portal = around;
        (lowered, Some(Portaled(portal, None)))
    }
}

pub(super) fn deferred(child: AnyElement, priority: usize, portal: &Portal) -> SlotDeferred {
    slot(child, priority, Destination::Pane(portal.clone()))
}

pub(super) fn over_layer(child: AnyElement, priority: usize, portal: &Portal) -> SlotDeferred {
    slot(child, priority, Destination::Layer(portal.clone()))
}

pub(super) fn over_tree(
    child: AnyElement,
    tree: gpui_kit::EntityId,
    portal: &Portal,
) -> SlotDeferred {
    slot(child, 0, Destination::Tree(portal.clone(), tree))
}

pub(super) fn scroll_overlay(child: AnyElement, when: wire::ScrollOverlay) -> AnyElement {
    slot(child, 0, Destination::Page(when)).into_any_element()
}

enum Destination {
    Pane(Portal),
    Layer(Portal),
    Tree(Portal, gpui_kit::EntityId),
    Page(wire::ScrollOverlay),
}

impl Destination {
    fn portal(&self) -> Option<&Portal> {
        match self {
            Self::Pane(portal) | Self::Layer(portal) | Self::Tree(portal, _) => Some(portal),
            Self::Page(_) => None,
        }
    }
}

fn slot(child: AnyElement, priority: usize, destination: Destination) -> SlotDeferred {
    let scopes = Scopes::default();
    SlotDeferred {
        child: Some(Inside(child, scopes.clone()).into_any_element()),
        priority: priority.min(VIEW_CEILING),
        scopes,
        destination,
    }
}

pub(super) struct SlotDeferred {
    child: Option<AnyElement>,
    priority: usize,
    scopes: Scopes,
    destination: Destination,
}

fn filling() -> gpui_kit::Style {
    gpui_kit::Style {
        position: gpui_kit::Position::Absolute,
        inset: gpui_kit::Edges::all(gpui_kit::Length::Definite(px(0.).into())),
        ..Default::default()
    }
}

impl IntoElement for SlotDeferred {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for SlotDeferred {
    type RequestLayoutState = bool;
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
    ) -> (LayoutId, bool) {
        let child = self.child.as_mut().expect("deferred child before prepaint");
        if self.destination.portal().is_some_and(drains) {
            return (child.request_layout(window, cx), true);
        }
        let style = match &self.destination {
            Destination::Pane(_) | Destination::Layer(_) | Destination::Tree(..) => filling(),
            Destination::Page(_) => gpui_kit::Style {
                position: gpui_kit::Position::Absolute,
                ..Default::default()
            },
        };
        (window.request_layout(style, None, cx), false)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        in_place: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *in_place {
            self.child
                .as_mut()
                .expect("deferred child before prepaint")
                .prepaint(window, cx);
            return;
        }
        let element = self.child.take().expect("deferred child is drawn once");
        let (portal, bounds) = match &self.destination {
            Destination::Pane(portal) => {
                if place_is_clipped_out(bounds, window.content_mask().bounds) {
                    return;
                }
                (portal.clone(), Some(bounds))
            }
            Destination::Layer(portal) | Destination::Tree(portal, _) => (portal.clone(), None),
            Destination::Page(when) => {
                let target = PAGE.with_borrow(|page| page.as_ref()?.target(*when));
                let Some((portal, bounds)) = target else {
                    return;
                };
                (portal, Some(bounds))
            }
        };
        *self.scopes.borrow_mut() = match &self.destination {
            Destination::Tree(_, tree) => super::pointer::stack_around(*tree, window, cx),
            _ => super::pointer::stack(window, cx),
        };
        let key = window.with_global_id(ElementId::Name("deferred".into()), |id, _| {
            let mut hasher = std::hash::DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        });
        portal.borrow_mut().push(Placed {
            key,
            priority: self.priority,
            bounds,
            element,
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _in_place: &mut bool,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

fn place_is_clipped_out(place: Bounds<Pixels>, mask: Bounds<Pixels>) -> bool {
    let place_overlaps_mask = mask.intersects(&place);
    let place_starts_in_mask = mask.contains(&place.origin);
    !(place_overlaps_mask | place_starts_in_mask)
}

struct Page {
    handle: ScrollHandle,
    portal: Portal,
}

impl Page {
    fn target(&self, when: wire::ScrollOverlay) -> Option<(Portal, Bounds<Pixels>)> {
        let visible = match when {
            wire::ScrollOverlay::BeforeEnd => {
                self.handle.max_offset().y + self.handle.offset().y > px(0.)
            }
            wire::ScrollOverlay::Always => true,
        };
        visible.then(|| (self.portal.clone(), self.handle.viewport_bounds()))
    }
}

pub(super) struct ScrollPage(pub(super) AnyElement, pub(super) ScrollHandle);

impl IntoElement for ScrollPage {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for ScrollPage {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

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
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let outer = PAGE.replace(Some(Page {
            handle: self.1.clone(),
            portal: Portal::default(),
        }));
        self.0.prepaint(window, cx);
        let page = PAGE.replace(outer)?;
        if page.portal.borrow().is_empty() {
            return None;
        }
        let bounds = self.1.viewport_bounds();
        let mut layer = div()
            .size_full()
            .overflow_hidden()
            .child(Portaled(page.portal, None))
            .into_any_element();
        layer.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        Some(layer)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        layer: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(window, cx);
        if let Some(layer) = layer {
            layer.paint(window, cx);
        }
    }
}

pub(super) struct Portaled(pub(super) Portal, pub(super) Option<AnyElement>);

impl IntoElement for Portaled {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Portaled {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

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
        (window.request_layout(filling(), None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let tip = self.1.take();
        let mut placed = std::mem::take(&mut *self.0.borrow_mut());
        placed.sort_by_key(|placed| placed.priority);
        let mut seen = std::collections::HashMap::<u64, u64>::new();
        draining(&self.0, || {
            let mut drawn: Vec<_> = placed
                .into_iter()
                .map(|placed| {
                    let nth = seen.entry(placed.key).or_default();
                    let mut hasher = std::hash::DefaultHasher::new();
                    (placed.key, *nth).hash(&mut hasher);
                    *nth += 1;
                    let at = placed.bounds.unwrap_or(bounds);
                    let mut element = div()
                        .id(ElementId::Integer(hasher.finish()))
                        .w(at.size.width)
                        .h(at.size.height)
                        .child(placed.element)
                        .into_any_element();
                    element.prepaint_as_root(
                        at.origin,
                        at.size.map(AvailableSpace::Definite),
                        window,
                        cx,
                    );
                    element
                })
                .collect();
            drawn.extend(tip.map(|mut tip| {
                tip.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                tip
            }));
            drawn
        })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        drawn: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for element in drawn {
            element.paint(window, cx);
        }
    }
}

pub(super) struct Lending(pub(super) AnyElement, pub(super) Option<Lent>);

struct Restore(Option<Lent>);

impl Drop for Restore {
    fn drop(&mut self) {
        let lent = self.0.take();
        LENT.with_borrow_mut(|held| *held = lent);
    }
}

impl IntoElement for Lending {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Lending {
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
        let lent = self.1.clone();
        let _restore = Restore(LENT.with_borrow_mut(|held| std::mem::replace(held, lent)));
        (self.0.request_layout(window, cx), ())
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
        self.0.prepaint(window, cx);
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
        self.0.paint(window, cx);
    }
}

/// A desk window's layer (`PaneLayer`): `child` drawn after the window's
/// other draws at `priority`, and only inside the content mask it is laid
/// out in (the desk's), so a window dragged past the desk's edge never
/// paints or takes a press over the chrome beside it.
pub fn clipped(child: AnyElement, priority: usize) -> Clipped {
    let mask = Mask::default();
    Clipped {
        child: Some(Masked(child, mask.clone()).into_any_element()),
        priority,
        mask,
    }
}

/// See [`clipped`].
pub struct Clipped {
    child: Option<AnyElement>,
    priority: usize,
    mask: Mask,
}

impl IntoElement for Clipped {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Clipped {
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
        (
            self.child
                .as_mut()
                .expect("deferred child before prepaint")
                .request_layout(window, cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        let child = self.child.take().expect("deferred child is drawn once");
        self.mask.set(Some(window.content_mask()));
        window.defer_draw(child, window.element_offset(), self.priority, None);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

struct Masked(AnyElement, Mask);

impl IntoElement for Masked {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Masked {
    type RequestLayoutState = ();
    type PrepaintState = Option<gpui_kit::ContentMask<Pixels>>;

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
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_kit::ContentMask<Pixels>> {
        let mask = self.1.get();
        window.with_content_mask(mask, |window| self.0.prepaint(window, cx));
        mask
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        mask: &mut Option<gpui_kit::ContentMask<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(*mask, |window| self.0.paint(window, cx));
    }
}

pub(super) struct Layer(pub(super) AnyElement, pub(super) Option<crate::perf::Key>);

impl Layer {
    fn time(&self, stage: &'static str) -> Option<crate::perf::Timer> {
        self.1.and_then(|key| crate::perf::time(key, stage))
    }
}

impl IntoElement for Layer {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Layer {
    type RequestLayoutState = Option<crate::perf::Timer>;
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
    ) -> (LayoutId, Option<crate::perf::Timer>) {
        let requesting = self.time("layout.request");
        let id = self.0.request_layout(window, cx);
        drop(requesting);
        (id, self.time("layout.solve"))
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        solving: &mut Option<crate::perf::Timer>,
        window: &mut Window,
        cx: &mut App,
    ) {
        drop(solving.take());
        let _timed = self.time("prepaint");
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Option<crate::perf::Timer>,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let _timed = self.time("paint");
        self.0.paint(window, cx);
    }
}

fn draining<R>(portal: &Portal, f: impl FnOnce() -> R) -> R {
    struct Drained;
    impl Drop for Drained {
        fn drop(&mut self) {
            DRAINING.with_borrow_mut(|draining| draining.pop());
        }
    }
    DRAINING.with_borrow_mut(|draining| draining.push(portal.clone()));
    let _drained = Drained;
    f()
}

fn drains(portal: &Portal) -> bool {
    DRAINING.with_borrow(|draining| draining.iter().any(|at| Rc::ptr_eq(at, portal)))
}

struct Inside(AnyElement, Scopes);

impl IntoElement for Inside {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Inside {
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
        (self.0.request_layout(window, cx), ())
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
        let scopes = self.1.borrow_mut().take();
        super::pointer::within(scopes, window, cx, |window, cx| self.0.prepaint(window, cx));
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
        self.0.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Clipped(Portal);
    impl Render for Clipped {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let overlay = div()
                .absolute()
                .left(px(30.))
                .size(px(100.))
                .bg(rgb(0xff00ff))
                .into_any_element();
            div()
                .size(px(40.))
                .overflow_hidden()
                .child(Layer(
                    deferred(overlay, usize::MAX, &self.0).into_any_element(),
                    None,
                ))
                .child(Portaled(self.0.clone(), None))
        }
    }

    #[gpui_kit::test]
    fn deferred_view_paint_keeps_slot_mask(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(200.), px(200.)), |_, _| Clipped(Portal::default()));
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let quads: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(rgb(0xff00ff).into()))
                .collect();
            assert!(!quads.is_empty(), "the deferred view child must paint");
            let bound = gpui_kit::ScaledPixels(40. * window.scale_factor());
            for quad in quads {
                assert!(
                    quad.content_mask.bounds.size.width <= bound,
                    "{:?}",
                    quad.content_mask
                );
                assert!(
                    quad.content_mask.bounds.size.height <= bound,
                    "{:?}",
                    quad.content_mask
                );
            }
        })
        .unwrap();
    }

    const SPILL: u32 = 0x00ffff;

    struct Spilled(Rc<RefCell<Vec<&'static str>>>);
    impl Render for Spilled {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
            let log = self.0.clone();
            let spill = div()
                .id("spill")
                .absolute()
                .left(px(30.))
                .size(px(100.))
                .bg(rgb(SPILL))
                .occlude()
                .on_click(move |_, _, _| log.borrow_mut().push("spill"));
            div()
                .size(px(40.))
                .overflow_hidden()
                .child(clipped(spill.into_any_element(), 0))
        }
    }

    #[gpui_kit::test]
    fn a_clipped_draw_paints_and_takes_clicks_only_inside_its_mask(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let log = Rc::new(RefCell::new(Vec::new()));
        let window = cx.open_window(size(px(200.), px(200.)), {
            let log = log.clone();
            move |_, _| Spilled(log)
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let quads: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(rgb(SPILL).into()))
                .collect();
            assert!(!quads.is_empty(), "the clipped draw paints");
            let bound = gpui_kit::ScaledPixels(40. * window.scale_factor());
            for quad in quads {
                let mask = quad.content_mask.bounds;
                assert!(mask.origin.x + mask.size.width <= bound, "{mask:?}");
            }
        });
        native.simulate_click(point(px(100.), px(10.)), Default::default());
        assert!(
            log.borrow().is_empty(),
            "a click outside the mask reached the draw: {:?}",
            log.borrow()
        );
        native.simulate_click(point(px(35.), px(10.)), Default::default());
        assert_eq!(*log.borrow(), ["spill"]);
    }

    #[gpui_kit::test]
    fn a_draw_times_gpuis_passes_over_the_tree(cx: &mut gpui_kit::TestAppContext) {
        let _on = crate::perf::on_for_test();
        let key = crate::perf::Key::View {
            program: "layer-test",
            instance: 1,
        };
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(200.), px(200.)), |_, cx| {
            crate::render::tests::Seat(
                cx.new(|_| ViewTree::new(wire::Node::Space).with_perf_key(key)),
            )
        });
        let seat = window.root(cx).unwrap();
        let samples = || {
            let view = crate::perf::snapshot(false)["views"]["layer-test"].clone();
            [
                "render",
                "layout.request",
                "layout.solve",
                "prepaint",
                "paint",
            ]
            .map(|stage| view[stage]["n"].as_u64().unwrap_or(0))
        };
        cx.update_window(window.into(), |_, window, cx| {
            crate::perf::reset();
            seat.update(cx, |seat, cx| seat.0.update(cx, |_, cx| cx.notify()));
            window.draw(cx).clear(cx);
        })
        .unwrap();
        assert_eq!(samples(), [1; 5]);
        cx.update_window(window.into(), |_, window, cx| {
            seat.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        })
        .unwrap();
        assert_eq!(samples(), [1; 5], "a cached draw runs no pass");
    }

    #[gpui_kit::test]
    fn nested_view_deferrals_draw_in_place(cx: &mut gpui_kit::TestAppContext) {
        const DEPTH: usize = 11;
        fn leaf() -> wire::Node {
            let style = gpui_kit::StyleRefinement::default()
                .size(px(20.))
                .bg(rgb(0xff00ff));
            wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::test_style(style),
                interactivity: Default::default(),
                children: Vec::new(),
            })
        }
        fn deferred(content: wire::Node) -> wire::Node {
            wire::Node::Deferred {
                priority: 16,
                content: Box::new(content),
            }
        }
        fn listed(level: usize, path: &mut Vec<wire::ElementIdWire>) -> wire::Node {
            if level == DEPTH {
                return leaf();
            }
            let id = wire::ElementIdWire::Name(format!("list-{level}").into());
            path.push(id.clone());
            let own = path.clone();
            path.push(wire::ElementIdWire::Integer(0));
            let row = listed(level + 1, path);
            path.pop();
            path.pop();
            deferred(wire::Node::UniformList {
                id,
                path: own,
                route: 1,
                style: crate::render::test_style(
                    gpui_kit::StyleRefinement::default().size(px(40.)),
                ),
                interactivity: Default::default(),
                count: 1,
                measure_index: 0,
                sizing: wire::list::UniformListSizing::Auto,
                horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
                y_flipped: false,
                scroll_request: None,
                revision: 0,
                indices: vec![0],
                children: vec![row],
            })
        }
        cx.update(gpui_kit::init);
        let direct = (0..DEPTH).fold(leaf(), |node, _| deferred(node));
        for root in [direct, listed(0, &mut Vec::new())] {
            let mut frame = wire::Frame {
                root: Some(root),
                ..Default::default()
            };
            crate::render::sanitize_whole(&mut frame).unwrap();
            let root = frame.root.unwrap();
            let window = cx.open_window(size(px(200.), px(200.)), move |_, _| ViewTree::new(root));
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                assert!(
                    window
                        .painted_quads()
                        .iter()
                        .any(|quad| quad.background.as_solid() == Some(rgb(0xff00ff).into())),
                    "the innermost content paints"
                );
            })
            .unwrap();
        }
    }

    const BELOW: u32 = 0xff00ff;
    const ABOVE: u32 = 0x00ff00;

    fn boxed(
        id: &str,
        style: gpui_kit::StyleRefinement,
        interactivity: Option<Box<wire::Interactivity>>,
        children: Vec<wire::Node>,
    ) -> wire::Node {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(id.to_owned().into())),
            style: crate::render::test_style(style),
            interactivity,
            children,
        })
    }

    fn overlay(style: gpui_kit::StyleRefinement) -> wire::Node {
        let clicks = wire::Interactivity {
            on_click: Some(1),
            occlude: true,
            ..Default::default()
        };
        wire::Node::Deferred {
            priority: 16,
            content: Box::new(boxed(
                "overlay",
                style.bg(rgb(BELOW)),
                Some(Box::new(clicks)),
                Vec::new(),
            )),
        }
    }

    fn order(window: &mut Window, color: u32) -> gpui_kit::DrawOrder {
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background.as_solid() == Some(rgb(color).into()))
            .unwrap_or_else(|| panic!("{color:06x} paints"))
            .order
    }

    fn dialog() -> wire::Node {
        wire::Node::Overlay {
            id: wire::ElementIdWire::Name("dialog".to_owned().into()),
            label: Some("Picture".to_owned()),
            style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
            on_dismiss: None,
            children: vec![
                boxed(
                    "base",
                    gpui_kit::StyleRefinement::default().size_full(),
                    None,
                    Vec::new(),
                ),
                boxed(
                    "modal",
                    gpui_kit::StyleRefinement::default()
                        .size_full()
                        .bg(rgb(BELOW)),
                    None,
                    Vec::new(),
                ),
            ],
        }
    }

    struct Embedder {
        frame: Entity<ViewTree>,
        lent: Option<Lent>,
        layer: Portal,
    }
    impl Render for Embedder {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.layer.borrow_mut().clear();
            let frame = gpui_kit::AnyView::from(self.frame.clone()).into_any_element();
            div()
                .relative()
                .size(px(200.))
                .child(crate::render::pointer::TipLayer)
                .child(
                    div()
                        .relative()
                        .size(px(50.))
                        .overflow_hidden()
                        .child(Lending(frame, self.lent.clone())),
                )
                .child(Portaled(self.layer.clone(), None))
        }
    }

    fn drawn<R>(
        root: wire::Node,
        lends: bool,
        cx: &mut gpui_kit::TestAppContext,
        read: impl FnOnce(gpui_kit::EntityId, &mut Window, &mut App) -> R,
    ) -> R {
        cx.update(gpui_kit::init);
        let layer = Portal::default();
        let lent = lends.then(|| Lent {
            portal: layer.clone(),
            body: None,
            screen: None,
        });
        let frame = cx.new(|_| ViewTree::new(root));
        let id = frame.entity_id();
        let window = cx.open_window(size(px(200.), px(200.)), move |_, _| Embedder {
            frame,
            lent,
            layer,
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            window.refresh();
            crate::render::draw_frame(window, cx);
            read(id, window, cx)
        })
    }

    fn dialog_width(lends: bool, cx: &mut gpui_kit::TestAppContext) -> f32 {
        drawn(dialog(), lends, cx, |_, window, _| {
            let quad = (window.painted_quads().into_iter())
                .find(|quad| quad.background.as_solid() == Some(rgb(BELOW).into()))
                .expect("the dialog paints");
            quad.bounds.size.width.0 / window.scale_factor()
        })
    }

    #[gpui_kit::test]
    fn a_frame_lent_its_embedders_layer_lays_its_dialog_over_the_embedders_pane(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        assert_eq!(dialog_width(true, cx), 200.);
    }

    #[gpui_kit::test]
    fn a_frame_keeping_its_own_layer_lays_its_dialog_in_its_box(cx: &mut gpui_kit::TestAppContext) {
        assert_eq!(dialog_width(false, cx), 50.);
    }

    fn dialog_holding_a_popup() -> wire::Node {
        let popup = wire::Node::Deferred {
            priority: 16,
            content: Box::new(boxed(
                "popup",
                gpui_kit::StyleRefinement::default()
                    .absolute()
                    .top(px(40.))
                    .size(px(8.))
                    .bg(rgb(ABOVE)),
                None,
                Vec::new(),
            )),
        };
        let field = boxed(
            "field",
            gpui_kit::StyleRefinement::default()
                .relative()
                .size(px(40.))
                .overflow_hidden(),
            None,
            vec![popup],
        );
        wire::Node::Overlay {
            id: wire::ElementIdWire::Name("dialog".to_owned().into()),
            label: Some("Mention".to_owned()),
            style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
            on_dismiss: None,
            children: vec![
                boxed(
                    "base",
                    gpui_kit::StyleRefinement::default().size_full(),
                    None,
                    Vec::new(),
                ),
                boxed(
                    "modal",
                    gpui_kit::StyleRefinement::default(),
                    None,
                    vec![field],
                ),
            ],
        }
    }

    fn popup_paints(lends: bool, cx: &mut gpui_kit::TestAppContext) -> bool {
        drawn(dialog_holding_a_popup(), lends, cx, |_, window, _| {
            (window.painted_quads().into_iter())
                .any(|quad| quad.background.as_solid() == Some(rgb(ABOVE).into()))
        })
    }

    #[gpui_kit::test]
    fn a_popup_in_a_lifted_dialog_draws_past_the_box_it_opens_from(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        assert!(popup_paints(true, cx));
    }

    #[gpui_kit::test]
    fn a_popup_in_a_dialog_draws_past_the_box_it_opens_from(cx: &mut gpui_kit::TestAppContext) {
        assert!(popup_paints(false, cx));
    }

    fn popup_beside() -> wire::Node {
        let presses = wire::Interactivity {
            on_click: Some(1),
            consumes_click: true,
            occlude: true,
            ..Default::default()
        };
        let popup = wire::Node::Deferred {
            priority: 16,
            content: Box::new(boxed(
                "popup",
                gpui_kit::StyleRefinement::default()
                    .absolute()
                    .left(px(100.))
                    .size(px(20.))
                    .bg(rgb(ABOVE)),
                Some(Box::new(presses)),
                Vec::new(),
            )),
        };
        boxed(
            "root",
            gpui_kit::StyleRefinement::default().size_full(),
            None,
            vec![popup],
        )
    }

    #[gpui_kit::test]
    fn a_press_on_what_a_frame_lifted_is_the_frames_where_it_paints(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (on_it, beside) = drawn(popup_beside(), true, cx, |frame, window, cx| {
            let at = |x: f32| point(px(x), px(10.));
            (
                crate::render::pointer::presses_in(frame, at(110.), window, cx),
                crate::render::pointer::presses_in(frame, at(160.), window, cx),
            )
        });
        assert!(on_it, "a press on the lifted popup is the frame's");
        assert!(!beside, "a press beside it is not");
    }

    struct Desk {
        below: Entity<ViewTree>,
        log: Rc<RefCell<Vec<&'static str>>>,
    }
    impl Render for Desk {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::StatefulInteractiveElement as _;
            let log = self.log.clone();
            let below = div().absolute().size(px(100.)).child(
                gpui_kit::AnyView::from(self.below.clone())
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            );
            let above = div()
                .id("above")
                .absolute()
                .left(px(50.))
                .size(px(100.))
                .bg(rgb(ABOVE))
                .occlude()
                .on_click(move |_, _, _| log.borrow_mut().push("above"));
            div()
                .relative()
                .size(px(200.))
                .child(clipped(below.into_any_element(), 0))
                .child(clipped(above.into_any_element(), 1))
        }
    }

    #[gpui_kit::test]
    fn a_views_overlay_stays_under_the_pane_above_its_pane(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let root = boxed(
            "slot",
            gpui_kit::StyleRefinement::default().relative().size_full(),
            None,
            vec![overlay(
                gpui_kit::StyleRefinement::default().absolute().inset_0(),
            )],
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let window = cx.open_window(size(px(200.), px(200.)), {
            let log = log.clone();
            move |_, cx| Desk {
                below: cx.new(|_| ViewTree::new(root)),
                log,
            }
        });
        let below = window
            .root(cx)
            .unwrap()
            .read_with(cx, |desk, _| desk.below.clone());
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _subscription) = crate::render::tests::emitted(&below, &mut native);
        for pass in ["drawn", "replayed from the view's cache"] {
            native.update(|window, cx| {
                window.refresh();
                crate::render::draw_frame(window, cx);
                let (below, above) = (order(window, BELOW), order(window, ABOVE));
                assert!(
                    below < above,
                    "{pass}: the overlay {below} over the pane above {above}"
                );
            });
            native.simulate_click(point(px(75.), px(50.)), Default::default());
            native.simulate_click(point(px(25.), px(50.)), Default::default());
            let clicks = events
                .borrow_mut()
                .drain(..)
                .filter(|event| matches!(event, wire::Event::Click { handler: 1, .. }))
                .count();
            let heard: Vec<_> = log.borrow_mut().drain(..).collect();
            assert_eq!((heard, clicks), (vec!["above"], 1), "{pass}");
        }
    }

    struct Pane(Entity<ViewTree>);
    impl Render for Pane {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size(px(60.)).overflow_hidden().child(self.0.clone())
        }
    }

    #[gpui_kit::test]
    fn a_views_overlay_leaves_its_clip_at_its_place_and_stays_in_its_pane(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let inner = boxed(
            "inner",
            gpui_kit::StyleRefinement::default()
                .relative()
                .left(px(5.))
                .size(px(20.))
                .overflow_hidden(),
            None,
            vec![overlay(
                gpui_kit::StyleRefinement::default()
                    .absolute()
                    .left(px(10.))
                    .size(px(100.)),
            )],
        );
        let root = boxed(
            "page",
            gpui_kit::StyleRefinement::default().size_full(),
            None,
            vec![inner],
        );
        let window = cx.open_window(size(px(200.), px(200.)), move |_, cx| {
            Pane(cx.new(|_| ViewTree::new(root)))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.background.as_solid() == Some(rgb(BELOW).into()))
                .expect("the overlay paints");
            assert_eq!(quad.bounds.origin.x.0, 15. * scale, "{:?}", quad.bounds);
            let mask = quad.content_mask.bounds;
            let right = (mask.origin.x + mask.size.width).0;
            assert!(right > 25. * scale, "kept in the inner clip: {mask:?}");
            assert!(right <= 60. * scale, "out of its pane: {mask:?}");
        });
    }

    #[gpui_kit::test]
    fn a_views_overlay_whose_place_its_clip_hides_is_not_drawn(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let place = boxed(
            "place",
            gpui_kit::StyleRefinement::default()
                .absolute()
                .left(px(40.))
                .size(px(10.)),
            None,
            vec![overlay(
                gpui_kit::StyleRefinement::default()
                    .absolute()
                    .size(px(100.)),
            )],
        );
        let inner = boxed(
            "inner",
            gpui_kit::StyleRefinement::default()
                .relative()
                .size(px(20.))
                .overflow_hidden(),
            None,
            vec![place],
        );
        let root = boxed(
            "page",
            gpui_kit::StyleRefinement::default().size_full(),
            None,
            vec![inner],
        );
        let window = cx.open_window(size(px(200.), px(200.)), move |_, cx| {
            Pane(cx.new(|_| ViewTree::new(root)))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let drawn = window
                .painted_quads()
                .into_iter()
                .any(|quad| quad.background.as_solid() == Some(rgb(BELOW).into()));
            assert!(!drawn, "an overlay whose place its clip hides is drawn");
        });
    }

    #[test]
    fn a_caught_panic_leaves_no_deferral_inside() {
        let caught =
            std::panic::catch_unwind(|| draining(&Portal::default(), || panic!("prepaint")));
        assert!(caught.is_err());
        assert!(
            DRAINING.with_borrow(Vec::is_empty),
            "a caught panic left the thread draining"
        );
    }
}

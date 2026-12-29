//! A view's layer and a desk window's. A view's deferred draws are drawn by a
//! portal by priority, its pane's (its embedder's, for a frame lent it) or a dialog's own inside the dialog: over the
//! view, under the pane above it and every host layer. It stays in the node it was deferred in
//! (`DeferredAt`): the keys in it go up through that one. Out of sight with that node, it is drawn all the
//! same while someone types in it, or they would type nowhere: a phone's keyboard covers the node the
//! search was opened from. Desk windows draw masked.
use super::*;
use gpui_kit::AvailableSpace;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// The place a draw was deferred at, told to what is drawn of it elsewhere: the scopes around it, and
/// the handle of its element, which the keys go up to.
struct DeferredAt {
    scopes: super::pointer::Scopes,
    place: FocusHandle,
}

type Told = Rc<RefCell<Option<DeferredAt>>>;

/// Where a tree may draw, as its last drawing found it: its pane, and the screen past it where a
/// view may go over that. None for what is drawn over the window.
pub(super) type Mask = Rc<Cell<Option<gpui_kit::ContentMask<Pixels>>>>;

/// Where deferred draws wait for the element that draws them (`Portaled`), and the gpui view that
/// element stands in. What places one is drawn in the same frame as that view.
#[derive(Clone, Default)]
pub(super) struct Portal(Rc<RefCell<Waiting>>);

#[derive(Default)]
struct Waiting {
    placed: Vec<Placed>,
    /// How many times what waits here was drawn, and of each thing drawn the last time, by its place
    /// and what it shows there, the drawing it came with.
    drawings: u64,
    came: HashMap<(u64, Thing), u64>,
    drawn_in: Option<gpui_kit::EntityId>,
    is_over_window: bool,
    /// The view that draws by whether anything here covers the screen (`cover.rs`).
    told_of_cover: Option<gpui_kit::EntityId>,
}

impl PartialEq for Portal {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Portal {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().placed.clear();
    }

    pub(super) fn lies_over_window(&self, is_over_window: bool) {
        self.0.borrow_mut().is_over_window = is_over_window;
    }

    pub(super) fn tells_of_cover(&self, view: gpui_kit::EntityId) {
        self.0.borrow_mut().told_of_cover = Some(view);
    }

    pub(super) fn told_of_cover(&self) -> Option<gpui_kit::EntityId> {
        self.0.borrow().told_of_cover
    }

    /// Says as something is laid out that it will be placed here.
    fn awaits(&self, window: &mut Window) {
        let waiting = self.0.borrow();
        if waiting.is_over_window {
            window.will_defer_draw();
        }
        if let Some(view) = waiting.drawn_in {
            window.drawn_in(view);
        }
    }

    fn place(&self, placed: Placed, window: &Window) {
        let mut waiting = self.0.borrow_mut();
        if let Some(view) = waiting.drawn_in {
            window.drawn_in(view);
        }
        waiting.placed.push(placed);
    }

    /// What is to be drawn, the lowest first: by priority, then as the tree has it. What leaves has no
    /// priority any more: it goes down under all that came after it, as far as what it lay over. So a
    /// menu goes under the dialog or the sheet it opened, and stays over the dialog it was opened in.
    fn take(&self, window: &Window) -> Vec<Placed> {
        let waiting = &mut *self.0.borrow_mut();
        waiting.drawn_in = Some(window.current_view());
        waiting.drawings += 1;
        let mut placed = std::mem::take(&mut waiting.placed);
        let came = std::mem::take(&mut waiting.came);
        let mut alike = HashMap::<u64, u64>::new();
        for placed in &mut placed {
            if !placed.leaves {
                let thing = (placed.key, placed.shows.take());
                placed.rank.came = came.get(&thing).copied().unwrap_or(waiting.drawings);
                waiting.came.insert(thing, placed.rank.came);
            }
            let nth = alike.entry(placed.key).or_default();
            let mut hasher = std::hash::DefaultHasher::new();
            (placed.key, *nth).hash(&mut hasher);
            *nth += 1;
            placed.key = hasher.finish();
        }
        placed.sort_by_key(|placed| placed.rank.priority);
        for at in 0..placed.len() {
            let Placed {
                leaves: true, rank, ..
            } = placed[at]
            else {
                continue;
            };
            let lay_under_it = |under: &Placed| !under.leaves && under.rank.came <= rank.came;
            let lowest = placed[..at].iter().rposition(lay_under_it);
            let lowest = lowest.map_or(0, |under| under + 1);
            let came_since = placed[lowest..at].iter().position(|over| !over.leaves);
            if let Some(over_it) = came_since {
                placed[lowest + over_it..=at].rotate_right(1);
            }
        }
        placed
    }

    /// Where what comes with the drawing under way lies.
    fn newest(&self, priority: usize) -> Rank {
        let came = self.0.borrow().drawings;
        Rank { priority, came }
    }

    /// Whether the view that is drawn, which draws what waits here, has nothing to draw.
    fn is_empty_in(&self, window: &Window) -> bool {
        let mut waiting = self.0.borrow_mut();
        waiting.drawn_in = Some(window.current_view());
        waiting.placed.is_empty()
    }
}

/// Where a thing lies in a layer: at its priority, and there since the drawing it came with.
#[derive(Clone, Copy)]
pub(super) struct Rank {
    priority: usize,
    came: u64,
}

/// The portals whose draws are drawn now, and where in each: one placed in them is drawn where it is.
#[derive(Clone, Default)]
struct Draining(Vec<(Portal, Rank)>);

/// What a tree lends each frame in it that shares its layer.
#[derive(Clone, PartialEq)]
pub(super) struct Lent {
    pub(super) portal: Portal,
    pub(super) mask: Mask,
    pub(super) body: super::supplies::Body,
    pub(super) screen: Option<super::screen::Screen>,
    pub(super) under_the_bar: Pixels,
    pub(super) home_bar: Pixels,
}

pub(super) fn lent(window: &Window) -> Option<Lent> {
    let lent = window.provided::<Option<Lent>>()?;
    (*lent).clone()
}

/// The host's band, over every window's rank and every priority a view
/// asks for: each window draws at its rank (`PaneLayer`), and a view's
/// draws inside its window's; the host's layers over the desk (its dialogs,
/// the bar's menus, what was done) defer at `HOST_BAND + n`, so no window and
/// no view draw paints or takes a click above them.
pub const HOST_BAND: usize = usize::MAX / 2;

const VIEW_CEILING: usize = 16;

/// What a view's layer draws over all the view defers into it, whatever priority it asks for: its
/// sheet, over that its overlays, each by the priority asked for it, and over all of them its tip.
pub(super) const SHEET: usize = VIEW_CEILING + 1;
const OVERLAY: usize = SHEET + 1;
pub(super) const TIP: usize = OVERLAY + VIEW_CEILING + 1;

pub(super) fn overlay(priority: usize) -> usize {
    OVERLAY + priority.min(VIEW_CEILING)
}

pub(super) const CHROME_LAYER: usize = HOST_BAND - 1;

pub(super) fn over_window(layer: Portaled) -> OverWindow {
    OverWindow {
        portal: layer.0.clone(),
        has_a_tip: layer.1.is_some(),
        layer: Some(layer.into_any_element()),
    }
}

/// A tree's layer drawn over the window. What is drawn over the window is drawn with all of it, and
/// so is every view around it, so a layer with nothing in it draws nothing there.
pub(super) struct OverWindow {
    portal: Portal,
    has_a_tip: bool,
    layer: Option<AnyElement>,
}

impl Element for OverWindow {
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
        if self.has_a_tip {
            window.will_defer_draw();
        }
        let layer = self.layer.as_mut().expect("a layer is laid out once");
        (layer.request_layout(window, cx), ())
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
        let layer = self.layer.take().expect("a layer is drawn once");
        if self.portal.is_empty_in(window) && !self.has_a_tip {
            return;
        }
        window.defer_draw(layer, window.element_offset(), CHROME_LAYER, None);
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

/// What a place in a layer shows, by the id of the outermost node drawn there: one overlay may show a
/// menu and then the dialog that the menu opened.
type Thing = Option<wire::ElementIdWire>;

fn shown_by(node: &wire::Node) -> Thing {
    match node {
        wire::Node::Deferred { content, .. } => shown_by(content),
        wire::Node::Anchored { children, .. } => children.first().and_then(shown_by),
        node => node.identity().cloned(),
    }
}

pub(super) struct Placed {
    key: u64,
    shows: Thing,
    rank: Rank,
    leaves: bool,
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
            return self.over(|this| this.node(content, window, cx));
        };
        let drawn = self.over(|this| this.node(content, window, cx));
        let priority = (*priority).min(VIEW_CEILING);
        self.put_in(&portal, drawn, priority, cx)
            .showing(content)
            .floating_from(cx.entity().downgrade(), self.authored_path.clone())
            .into_any_element()
    }

    /// Draws what stood in the layer over the tree at `rank`, and leaves, laid out as `leaving` in the
    /// box it stands in.
    pub(super) fn leave_in(
        &self,
        layer: &Portal,
        leaving: AnyElement,
        rank: Rank,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut leaving = self.put_in(layer, leaving, rank.priority, cx);
        leaving.left = Some(rank);
        leaving.into_any_element()
    }

    /// Draws `content`, laid out in the box it stands in, in `portal`.
    fn put_in(
        &self,
        portal: &Portal,
        content: AnyElement,
        priority: usize,
        cx: &Context<Self>,
    ) -> SlotDeferred {
        self.owned().placed_in_an_outer_layer = true;
        let is_lent = (self.lent.as_ref()).is_some_and(|lent| lent.portal == *portal);
        let content = match is_lent {
            true => super::pointer::lifted(cx.entity_id(), content),
            false => content,
        };
        deferred(content, priority, portal)
    }

    /// The layer over the whole tree: what the tree around it lends, else its own.
    pub(super) fn over_the_tree(&self) -> Option<Portal> {
        let lent = self.lent.as_ref().map(|lent| &lent.portal);
        lent.or(self.layer.as_ref()).cloned()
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

/// Drawn where it is placed whatever cuts it off there: only the portal's own mask cuts it.
pub(super) fn never_cut_off(child: AnyElement, priority: usize, portal: &Portal) -> SlotDeferred {
    slot(child, priority, Destination::Place(portal.clone()))
}

pub(super) fn over_layer(child: AnyElement, priority: usize, portal: &Portal) -> SlotDeferred {
    slot(child, priority, Destination::Layer(portal.clone()))
}

pub(super) fn over_tree(
    child: AnyElement,
    tree: gpui_kit::EntityId,
    portal: &Portal,
) -> SlotDeferred {
    slot(child, SHEET, Destination::Tree(portal.clone(), tree))
}

enum Destination {
    Pane(Portal),
    Place(Portal),
    Layer(Portal),
    Tree(Portal, gpui_kit::EntityId),
}

impl Destination {
    fn portal(&self) -> &Portal {
        match self {
            Self::Pane(portal)
            | Self::Place(portal)
            | Self::Layer(portal)
            | Self::Tree(portal, _) => portal,
        }
    }
}

fn slot(child: AnyElement, priority: usize, destination: Destination) -> SlotDeferred {
    let deferred_at = Told::default();
    SlotDeferred {
        child: Some(Inside(child, deferred_at.clone()).into_any_element()),
        priority,
        shows: None,
        left: None,
        floats_from: None,
        deferred_at,
        destination,
    }
}

pub(super) struct SlotDeferred {
    child: Option<AnyElement>,
    priority: usize,
    shows: Thing,
    /// Of what leaves, where it lay.
    left: Option<Rank>,
    floats_from: Option<(gpui_kit::WeakEntity<ViewTree>, AuthoredPath)>,
    deferred_at: Told,
    destination: Destination,
}

impl SlotDeferred {
    /// Says that what is drawn here is `node`: another one here later came later.
    pub(super) fn showing(mut self, node: &wire::Node) -> Self {
        self.shows = shown_by(node);
        self
    }

    fn floating_from(mut self, tree: gpui_kit::WeakEntity<ViewTree>, node: AuthoredPath) -> Self {
        self.floats_from = Some((tree, node));
        self
    }

    fn is_typed_in(&self, window: &Window, cx: &App) -> bool {
        self.floats_from.as_ref().is_some_and(|(tree, node)| {
            let tree = tree.upgrade();
            tree.is_some_and(|tree| tree.read(cx).is_typed_in_over(node, window))
        })
    }
}

fn filling() -> gpui_kit::Style {
    gpui_kit::Style {
        position: gpui_kit::Position::Absolute,
        inset: gpui_kit::Edges::all(gpui_kit::Length::Definite(px(0.).into())),
        ..Default::default()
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
        if drains(self.destination.portal(), window) {
            return (child.request_layout(window, cx), true);
        }
        self.destination.portal().awaits(window);
        (window.request_layout(filling(), None, cx), false)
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
                let is_cut_off = place_is_clipped_out(bounds, window.content_mask().bounds);
                if is_cut_off && !self.is_typed_in(window, cx) {
                    return;
                }
                (portal.clone(), Some(bounds))
            }
            Destination::Place(portal) => (portal.clone(), Some(bounds)),
            Destination::Layer(portal) | Destination::Tree(portal, _) => (portal.clone(), None),
        };
        let scopes = match &self.destination {
            Destination::Tree(_, tree) => super::pointer::Scopes::around_tree(*tree, window),
            _ => super::pointer::Scopes::around(window),
        };
        let place = cx.focus_handle();
        window.set_focus_handle(&place, cx);
        *self.deferred_at.borrow_mut() = Some(DeferredAt { scopes, place });
        let key = window.with_global_id(ElementId::Name("deferred".into()), |id, _| {
            let mut hasher = std::hash::DefaultHasher::new();
            id.hash(&mut hasher);
            hasher.finish()
        });
        let placed = Placed {
            key,
            shows: self.shows.take(),
            rank: self.left.unwrap_or_else(|| portal.newest(self.priority)),
            leaves: self.left.is_some(),
            bounds,
            element,
        };
        portal.place(placed, window);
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

pub(super) struct Portaled(pub(super) Portal, pub(super) Option<AnyElement>);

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
        let placed = self.0.take(window);
        let mut draws = |mut element: AnyElement, at: Bounds<Pixels>, rank| {
            let room = at.size.map(AvailableSpace::Definite);
            draining((&self.0, rank), window, |window| {
                element.prepaint_as_root(at.origin, room, window, cx)
            });
            element
        };
        let mut drawn = Vec::with_capacity(placed.len());
        for placed in placed {
            let at = placed.bounds.unwrap_or(bounds);
            let element = div()
                .id(ElementId::Integer(placed.key))
                .w(at.size.width)
                .h(at.size.height)
                .child(placed.element);
            drawn.push(draws(element.into_any_element(), at, placed.rank));
        }
        drawn.extend(tip.map(|tip| draws(tip, bounds, self.0.newest(TIP))));
        drawn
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

impl Element for Lending {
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
        window.provide(self.1.clone(), |window| {
            (self.0.request_layout(window, cx), ())
        })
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
        window.provide(self.1.clone(), |window| self.0.prepaint(window, cx));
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
    Clipped {
        child: Some(child),
        priority,
        mask: None,
    }
}

/// `child` laid out where it stands and drawn over what its tree draws, inside `mask` alone.
pub(super) fn over_all(child: AnyElement, mask: Mask) -> Clipped {
    Clipped {
        child: Some(child),
        priority: 0,
        mask: Some(mask),
    }
}

/// See [`clipped`] and [`over_all`].
pub struct Clipped {
    child: Option<AnyElement>,
    priority: usize,
    mask: Option<Mask>,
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
        window.will_defer_draw();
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
        let mask = match &self.mask {
            Some(mask) => mask.get(),
            None => Some(window.content_mask()),
        };
        window.defer_draw(child, window.element_offset(), self.priority, mask);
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

pub(super) struct Layer(pub(super) AnyElement, pub(super) Option<crate::perf::Key>);

impl Layer {
    fn time(&self, stage: &'static str) -> Option<crate::perf::Timer> {
        self.1.and_then(|key| crate::perf::time(key, stage))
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

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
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

fn draining<R>(
    (portal, rank): (&Portal, Rank),
    window: &mut Window,
    f: impl FnOnce(&mut Window) -> R,
) -> R {
    let around = window.provided::<Draining>();
    let mut draining = around.map_or_else(Draining::default, |around| (*around).clone());
    draining.0.push((portal.clone(), rank));
    window.provide(draining, f)
}

fn drains(portal: &Portal, window: &Window) -> bool {
    drawn_at(portal, window).is_some()
}

/// Where in `portal` the draw lies that what is drawn now is part of.
pub(super) fn drawn_at(portal: &Portal, window: &Window) -> Option<Rank> {
    let draining = window.provided::<Draining>()?;
    let mut draining = draining.0.iter();
    draining.find_map(|(drains, rank)| (drains == portal).then_some(*rank))
}

struct Inside(AnyElement, Told);

impl Element for Inside {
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
        match self.1.take() {
            Some(at) => {
                window.set_floats_from(&at.place);
                window.provide(at.scopes, |window| self.0.prepaint(window, cx))
            }
            None => self.0.prepaint(window, cx),
        };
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

    fn painted_at(window: &mut Window, color: u32) -> usize {
        window
            .painted_quads()
            .iter()
            .position(|quad| quad.background.as_solid() == Some(rgb(color).into()))
            .unwrap_or_else(|| panic!("{color:06x} paints"))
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
            self.layer.clear();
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
            mask: Mask::default(),
            body: Default::default(),
            screen: None,
            under_the_bar: px(0.),
            home_bar: px(0.),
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

    const SHOWN: u32 = 0x0000ff;

    fn an_overlay_a_sheet_and_a_notice() -> wire::Node {
        let over = wire::Node::Deferred {
            priority: 16,
            content: Box::new(boxed(
                "notice",
                gpui_kit::StyleRefinement::default()
                    .size(px(40.))
                    .bg(rgb(ABOVE)),
                None,
                Vec::new(),
            )),
        };
        let sheet = wire::Node::Sheet {
            id: wire::ElementIdWire::Name("sheet".to_owned().into()),
            label: Some("Who can edit".to_owned()),
            style: crate::render::test_style(gpui_kit::StyleRefinement::default().bg(rgb(SHOWN))),
            detents: vec![1.],
            on_dismiss: None,
            docks_below: None,
            child: Box::new(boxed(
                "people",
                gpui_kit::StyleRefinement::default(),
                None,
                Vec::new(),
            )),
        };
        let fills = gpui_kit::StyleRefinement::default().size_full();
        boxed("root", fills, None, vec![dialog(), sheet, over])
    }

    fn stands_in_order(lends: bool, cx: &mut gpui_kit::TestAppContext) {
        let page = an_overlay_a_sheet_and_a_notice();
        let [notice, sheet, overlay] = drawn(page, lends, cx, |_, window, _| {
            [ABOVE, SHOWN, BELOW].map(|color| painted_at(window, color))
        });
        assert!(notice < sheet, "a sheet lies over what its view defers");
        assert!(sheet < overlay, "an overlay lies over the sheet");
    }

    #[gpui_kit::test]
    fn a_sheet_lies_over_all_its_view_defers_and_under_its_overlay(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        stands_in_order(false, cx);
    }

    #[gpui_kit::test]
    fn a_sheet_in_a_layer_lent_its_frame_stands_as_in_the_frames_own(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        stands_in_order(true, cx);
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
                let (below, above) = (painted_at(window, BELOW), painted_at(window, ABOVE));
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
}

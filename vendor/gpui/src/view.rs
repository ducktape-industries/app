use crate::{
    AnyElement, AnyEntity, AnyWeakEntity, App, AvailableSpace, Bounds, Context, Element, ElementId,
    Entity, EntityId, GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Render,
    RenderOnce, Size, Style, StyleRefinement, WeakEntity,
};
use crate::{
    Empty, Shows, Window,
    numbered::Number,
    taffy::{KeptLayout, LaidWithin},
    window::{
        reads::Reads,
        reuse::{LastPaint, LayoutInputs, Painted, PrepaintInputs, Prepainted, Stands},
    },
};
use anyhow::Result;
use gpui_util::collections::FxHashSet;
use refineable::Refineable;
use std::{
    any::{Any, TypeId, type_name},
    fmt,
    rc::Rc,
};

/// A dynamically-typed view handle that can be downcast to a specific `Entity<V>`.
///
/// This is the type-erased counterpart to [`ViewElement`]: it holds an entity plus
/// a function pointer to its render, and is itself a [`View`], so embedding it as an
/// element goes through the same [`ViewElement`] machinery as any other view.
#[derive(Clone, Debug)]
pub struct AnyView {
    entity: AnyEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl<V: Render> From<Entity<V>> for AnyView {
    fn from(value: Entity<V>) -> Self {
        AnyView {
            entity: value.into_any(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl AnyView {
    /// Embed this view as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is recycled from the previous frame unless
    /// [Context::notify] was called on the backing entity since it was rendered
    /// (or [Window::refresh] is called, which ignores caching).
    pub fn cached(self, style: StyleRefinement) -> ViewElement<AnyView> {
        let view = self.downgrade();
        self.into_element().cached(style, view)
    }

    /// Embed this view as a cached [`ViewElement`] laid out at the size of its contents.
    ///
    /// As [`Self::cached`], and its layout is recycled too: an unchanged view neither renders nor
    /// lays its contents out again. When only its place moved, it renders into the layout it has.
    pub fn retained(self) -> ViewElement<AnyView> {
        let view = self.downgrade();
        self.into_element().retained(view)
    }

    /// Convert this to a weak handle.
    pub fn downgrade(&self) -> AnyWeakView {
        AnyWeakView {
            entity: self.entity.downgrade(),
            render: self.render,
            view_type_name: self.view_type_name,
        }
    }

    /// Convert this to a [Entity] of a specific type.
    /// If this handle does not contain a view of the specified type, returns itself in an `Err` variant.
    pub fn downcast<T: 'static>(self) -> Result<Entity<T>, Self> {
        match self.entity.downcast() {
            Ok(entity) => Ok(entity),
            Err(entity) => Err(Self {
                entity,
                render: self.render,
                view_type_name: self.view_type_name,
            }),
        }
    }

    /// Gets the [TypeId] of the underlying view.
    pub fn entity_type(&self) -> TypeId {
        self.entity.entity_type
    }

    /// The [`EntityId`] of this view.
    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }
}

impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl Eq for AnyView {}

/// `AnyView` is the type-erased [`View`]: its `render` is a function pointer rather
/// than a concrete type, but it participates in the reactive graph exactly like any
/// other view via [`ViewElement`].
impl View for AnyView {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.entity.entity_id())
    }

    #[cfg(not(gpui_hot_reload))]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.render)(&self, window, cx)
    }

    // The stored function pointer was captured from the original binary, so it must be looked up
    // in the jump table to reach the patched render.
    #[cfg(gpui_hot_reload)]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        subsecond::HotFn::current(self.render).call((&self, window, cx))
    }
}

impl<V: 'static + Render> IntoElement for Entity<V> {
    type Element = ViewElement<Entity<V>>;

    fn into_element(self) -> Self::Element {
        ViewElement::with_type_name(self, type_name::<V>())
    }

    #[inline(never)]
    fn into_any_element(self) -> AnyElement {
        self.into_element().into_any()
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement<AnyView>;

    fn into_element(self) -> Self::Element {
        let view_type_name = self.view_type_name;
        ViewElement::with_type_name(self, view_type_name)
    }
}

/// A weak, dynamically-typed view handle.
pub struct AnyWeakView {
    entity: AnyWeakEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl AnyWeakView {
    /// Upgrade to a strong `AnyView` handle, if the view is still alive.
    pub fn upgrade(&self) -> Option<AnyView> {
        let entity = self.entity.upgrade()?;
        Some(AnyView {
            entity,
            render: self.render,
            view_type_name: self.view_type_name,
        })
    }
}

impl<V: 'static + Render> From<WeakEntity<V>> for AnyWeakView {
    fn from(view: WeakEntity<V>) -> Self {
        AnyWeakView {
            entity: view.into(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl PartialEq for AnyWeakView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl std::fmt::Debug for AnyWeakView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyWeakView")
            .field("entity_id", &self.entity.entity_id)
            .finish_non_exhaustive()
    }
}

mod any_view {
    use crate::{AnyElement, AnyView, App, IntoElement, Render, Window};

    pub(crate) fn render<V: 'static + Render>(
        view: &AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = view.clone().downcast::<V>().unwrap();
        // Record the view's Render type name so the accessibility debug dump can
        // attribute nodes to the view that produced them.
        #[cfg(debug_assertions)]
        window
            .a11y
            .view_type_names
            .insert(view.entity_id(), std::any::type_name::<V>());
        view.update(cx, |view, cx| view.render(window, cx).into_any_element())
    }
}

/// A renderable that participates in GPUI's reactive graph — the unifying model
/// behind [`Render`] and [`RenderOnce`].
///
/// When `entity_id()` returns `Some`, that id becomes the view's identity: it gets
/// a unique element-id space (so internal `use_state` / `.id(..)` never collide
/// across siblings) and `cx.notify()` on that entity re-renders only this view's
/// subtree. `None` behaves like a stateless component.
///
/// You rarely implement `View` directly. `Entity<T: Render>` and any `T: RenderOnce`
/// get a blanket impl below; implement it by hand only when a component needs both
/// parent-supplied props *and* a backing entity for identity.
pub trait View: 'static + Sized {
    /// This view's identity, if it has one. A view typically holds the backing
    /// entity as a field and returns its [`EntityId`] here.
    ///
    /// The id becomes this view's [`ElementId`], so two views keyed on the same
    /// entity must not be rendered at the same position in the element tree
    /// (e.g. as siblings under the same parent): their internal element state
    /// (`use_state`, scroll offsets, etc.) would silently collide. Nesting is
    /// fine — the id is scoped by the parent path.
    fn entity_id(&self) -> Option<EntityId>;

    /// Render this view into an element tree, consuming `self`.
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;
}

/// A stateless component (`RenderOnce`) is a `View` with no identity.
impl<T: RenderOnce> View for T {
    fn entity_id(&self) -> Option<EntityId> {
        None
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        RenderOnce::render(self, window, cx)
    }
}

/// An entity that renders itself (`Render`) is a `View` keyed on its own id.
impl<T: Render> View for Entity<T> {
    fn entity_id(&self) -> Option<EntityId> {
        Some(Entity::entity_id(self))
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.update(cx, |this, cx| {
            Render::render(this, window, cx).into_any_element()
        })
    }
}

impl<T: Render> Entity<T> {
    /// Embed this entity as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is reused until the entity is notified (or the
    /// cached bounds / text style change). Caching requires a definite size:
    /// a cached view is laid out from `style` and is *not* measured from its
    /// contents. Use [`ViewElement::new`] (or `.child(entity)`) for the
    /// uncached case.
    #[track_caller]
    pub fn cached(self, style: StyleRefinement) -> ViewElement<Entity<T>> {
        let view = AnyView::from(self.clone()).downgrade();
        ViewElement::with_type_name(self, type_name::<T>()).cached(style, view)
    }

    /// Embed this entity as a cached [`ViewElement`] laid out at the size of its contents. See
    /// [`AnyView::retained`].
    #[track_caller]
    pub fn retained(self) -> ViewElement<Entity<T>> {
        let view = AnyView::from(self.clone()).downgrade();
        ViewElement::with_type_name(self, type_name::<T>()).retained(view)
    }
}

/// The element type for [`View`] implementations. Wraps a `View` and hooks it
/// into layout, prepaint, and paint. Constructed via [`ViewElement::new`].
#[doc(hidden)]
pub struct ViewElement<V: View> {
    view: Option<V>,
    entity_id: Option<EntityId>,
    caching: Caching,
    kept: KeptWith,
    #[cfg(feature = "profiler")]
    view_type_name: &'static str,
    #[cfg(debug_assertions)]
    source: &'static core::panic::Location<'static>,
}

/// What a view that keeps its drawing keeps beside it.
#[derive(Default)]
struct KeptWith {
    held: Option<Rc<dyn Any>>,
    /// The view itself, to be rendered again where it stands with nothing around it drawn.
    view: Option<AnyWeakView>,
}

/// What an unchanged view keeps from the last frame.
enum Caching {
    /// Nothing: it is drawn whenever what it lies in is.
    Off,
    /// Its drawing, in a box of the size its composer gives.
    Sized(StyleRefinement),
    /// Its drawing and the layout of its contents, whose size is its own.
    Retained,
}

impl<V: View> ViewElement<V> {
    /// Wrap a [`View`] as an element.
    #[track_caller]
    pub fn new(view: V) -> Self {
        Self::with_type_name(view, type_name::<V>())
    }

    /// Wraps a view whose draw time profiling attributes to `view_type_name`,
    /// such as an entity's type rather than [`Entity`]'s.
    #[track_caller]
    #[cfg_attr(not(feature = "profiler"), expect(unused_variables))]
    pub(crate) fn with_type_name(view: V, view_type_name: &'static str) -> Self {
        let entity_id = view.entity_id();
        ViewElement {
            entity_id,
            caching: Caching::Off,
            kept: KeptWith::default(),
            #[cfg(feature = "profiler")]
            view_type_name,
            view: Some(view),
            #[cfg(debug_assertions)]
            source: core::panic::Location::caller(),
        }
    }

    /// Enable caching of this view's rendered subtree, laid out at `style`.
    /// The composer supplies the layout style because caching skips rendering
    /// the contents to measure them.
    ///
    /// Crate-private on purpose: caching is only sound for entity-backed views,
    /// where [`Context::notify`] is the contract that busts the cache. A stateless
    /// view has no such contract, so a frozen subtree could never be invalidated.
    /// Reach this through [`Entity::cached`] or [`AnyView::cached`], which are
    /// entity-backed by construction.
    fn cached(mut self, style: StyleRefinement, view: AnyWeakView) -> Self {
        self.caching = Caching::Sized(style);
        self.kept.view = Some(view);
        self
    }

    /// Enable caching of this view's rendered subtree and of the layout of its contents. Crate-private
    /// for the reason [`Self::cached`] is.
    fn retained(mut self, view: AnyWeakView) -> Self {
        self.caching = Caching::Retained;
        self.kept.view = Some(view);
        self
    }

    /// Holds `held` for as long as this cached view's drawing is kept: through the frames it is
    /// reused in, and gone with the frame it is no longer in.
    pub fn holding(mut self, held: Rc<dyn Any>) -> Self {
        self.kept.held = Some(held);
        self
    }
}

/// What a cached view keeps from the frame it was last in. A view holds it boxed while it draws the
/// views in it, since the stack a tree takes grows with its depth.
#[derive(Default)]
pub(crate) struct ViewElementState {
    layout: Option<ViewLayout>,
    pub(crate) prepainted: Option<Prepainted>,
    pub(crate) painted: Option<Painted>,
    /// What it was drawn from, but for what the views in it that keep their own drawings were.
    pub(crate) reads: Option<Reads>,
    pub(crate) stands: Option<Box<Stands>>,
    laid_within: Option<Box<LaidWithin>>,
    kept: KeptWith,
}

impl ViewElementState {
    /// The view, while anything holds it.
    pub(crate) fn view(&self) -> Option<AnyView> {
        self.kept.view.as_ref()?.upgrade()
    }

    pub(crate) fn layout_root(&self) -> Option<LayoutId> {
        Some(self.layout.as_ref()?.kept.root())
    }

    pub(crate) fn has_come_apart(&self) -> bool {
        (self.layout.as_ref()).is_some_and(|layout| layout.kept.has_come_apart())
    }

    /// The view between the layout it has, made for `element`, and its prepaint.
    pub(crate) fn laid_out(
        &self,
        element: AnyElement,
        element_states: Vec<Number>,
    ) -> Option<LaidOutView> {
        let layout = self.layout.as_ref()?;
        let accessed = self.reads.as_ref().map(Reads::entities);
        let fresh = FreshLayout {
            layout: ViewLayout {
                kept: layout.kept.clone(),
                inputs: layout.inputs.clone(),
            },
            accessed: accessed.unwrap_or_default(),
            element_states,
        };
        Some(LaidOutView {
            element: Some(element),
            fresh: Some(fresh),
        })
    }
}

struct ViewLayout {
    kept: Rc<KeptLayout>,
    inputs: Box<LayoutInputs>,
}

/// A view between its layout and its prepaint.
#[doc(hidden)]
#[derive(Default)]
pub struct LaidOutView {
    element: Option<AnyElement>,
    /// Set when the view was rendered to be laid out in its contents' size.
    fresh: Option<FreshLayout>,
}

impl LaidOutView {
    pub(crate) fn is_laid_out_by(&self, inputs: &LayoutInputs) -> bool {
        (self.fresh.as_ref()).is_some_and(|fresh| *fresh.layout.inputs == *inputs)
    }
}

struct FreshLayout {
    layout: ViewLayout,
    accessed: FxHashSet<EntityId>,
    element_states: Vec<Number>,
}

/// A view between its prepaint and its paint.
#[doc(hidden)]
pub enum PrepaintedView {
    /// Nothing of it is kept for the next frame.
    Uncached(AnyElement),
    Drawn(AnyElement),
    /// Its last drawing stands.
    Replayed(Option<Box<LastPaint>>),
}

#[cfg(not(gpui_hot_reload))]
#[inline]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    view.render(window, cx).into_any_element()
}

/// Every view and component render passes through this hot-patchable boundary, so the
/// patched code for that render and everything it calls runs on the next frame.
#[cfg(gpui_hot_reload)]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    #[inline(never)]
    fn render_view_impl<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
        view.render(window, cx).into_any_element()
    }

    subsecond::HotFn::current(render_view_impl::<V>).call((view, window, cx))
}

impl<V: View> Element for ViewElement<V> {
    type RequestLayoutState = LaidOutView;
    type PrepaintState = PrepaintedView;

    fn id(&self) -> Option<ElementId> {
        self.entity_id.map(ElementId::View)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.source);

        #[cfg(not(debug_assertions))]
        return None;
    }

    fn moves_along(&self) -> bool {
        true
    }

    /// One laid out at the size its composer gives lays its contents out in that size.
    fn shows(&self) -> Shows {
        match self.caching {
            Caching::Sized(_) => Shows::Box,
            Caching::Off | Caching::Retained => Shows::Nothing,
        }
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path: create a reactive boundary.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let view = &mut self.view;
            let layout = request_layout_view(
                entity_id,
                global_id,
                &self.caching,
                window,
                cx,
                &mut |window, cx| render_view(view.take().unwrap(), window, cx),
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::RequestLayout,
            );
            layout
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            request_layout_component(type_name::<V>(), window, cx, &mut |window, cx| {
                render_view(self.view.take().unwrap(), window, cx)
            })
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid_out: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> PrepaintedView {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let prepainted = prepaint_view(
                entity_id,
                global_id,
                bounds,
                laid_out,
                std::mem::take(&mut self.kept),
                window,
                cx,
                &mut |window, cx| render_view(self.view.take().unwrap(), window, cx),
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Prepaint,
            );
            prepainted
        } else {
            // Stateless path: just prepaint the element.
            prepaint_component(type_name::<V>(), laid_out, window, cx)
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepainted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            paint_view(entity_id, global_id, prepainted, window, cx);
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Paint,
            );
        } else {
            // Stateless path: just paint the element.
            paint_component(std::any::type_name::<V>(), prepainted, window, cx);
        }
    }
}

/// A view that renders nothing
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[inline(never)]
fn request_layout_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    caching: &Caching,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, LaidOutView) {
    window.with_rendered_view(entity_id, |window| match caching {
        Caching::Sized(style) if !window.is_inspector_picking(cx) => {
            let mut root_style = Style::default();
            root_style.refine(style);
            let layout_id = window.request_layout(root_style, None, cx);
            (layout_id, LaidOutView::default())
        }
        Caching::Retained if !window.is_inspector_picking(cx) => {
            request_kept_layout(entity_id, global_id.unwrap(), window, cx, render)
        }
        _ => {
            window.drawing_now(entity_id);
            let mut element = render(window, cx);
            let layout_id = element.request_layout(window, cx);
            let laid_out = LaidOutView {
                element: Some(element),
                fresh: None,
            };
            (layout_id, laid_out)
        }
    })
}

/// Places the layout an unchanged view has, or renders the view and keeps the layout it asks for. One
/// that changed has its layout placed too where the elements around it take over theirs, as those of a
/// view that only moved do: it is rendered into that at its prepaint, or comes apart there.
fn request_kept_layout(
    entity_id: EntityId,
    global_id: &GlobalElementId,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, LaidOutView) {
    let inputs = window.layout_inputs();
    if let Some(laid_out) = window.laid_aside(entity_id, global_id, &inputs)
        && let Some(fresh) = &laid_out.fresh
    {
        return (window.place_layout(&fresh.layout.kept), laid_out);
    }
    let lies_as_it_did = !window.must_draw(entity_id) || window.hands_a_layout_over();
    if !lies_as_it_did && window.draws_alone() {
        let state = window.element_state_mut::<Box<ViewElementState>>(global_id);
        let kept = state
            .and_then(|state| state.layout.as_ref())
            .filter(|layout| layout.inputs == inputs && !layout.kept.has_come_apart())
            .map(|layout| layout.kept.clone());
        if let Some(kept) = kept {
            return request_layout_again(entity_id, global_id, kept, inputs, window, cx, render);
        }
    }
    if let Some(state) = window.element_state_mut::<Box<ViewElementState>>(global_id) {
        let kept = state
            .layout
            .take_if(|layout| !lies_as_it_did || layout.inputs != inputs);
        drop(kept);
        if let Some(layout) = &state.layout {
            let kept = layout.kept.clone();
            return (window.place_layout(&kept), LaidOutView::default());
        }
    }

    window.drawing_now(entity_id);
    let states = window.begin_layout_states();
    let began = window.begin_view_layout();
    let ((element, root), accessed) = cx.detect_accessed_entities(true, |cx| {
        let mut element = render(window, cx);
        let root = element.request_layout(window, cx);
        (element, root)
    });
    let kept = window.end_view_layout(began, root);
    let fresh = FreshLayout {
        layout: ViewLayout { kept, inputs },
        accessed,
        element_states: window.end_layout_states(states),
    };
    let laid_out = LaidOutView {
        element: Some(element),
        fresh: Some(fresh),
    };
    (root, laid_out)
}

/// Renders a view that changed into the place of the layout it has, where a part of the window drawn
/// alone holds it: what lies around it in that part then keeps its own layout too.
fn request_layout_again(
    entity_id: EntityId,
    global_id: &GlobalElementId,
    kept: Rc<KeptLayout>,
    inputs: Box<LayoutInputs>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, LaidOutView) {
    window.drawing_now(entity_id);
    let states = window.begin_layout_states();
    let began = window.begin_layout_again(kept);
    let ((element, root), accessed) = cx.detect_accessed_entities(true, |cx| {
        let mut element = render(window, cx);
        let root = element.request_layout(window, cx);
        (element, root)
    });
    let kept = window.end_layout_again(began, root, cx);
    if let Some(state) = window.element_state_mut::<Box<ViewElementState>>(global_id) {
        state.layout = Some(ViewLayout {
            kept: kept.clone(),
            inputs: inputs.clone(),
        });
    }
    let fresh = FreshLayout {
        layout: ViewLayout { kept, inputs },
        accessed,
        element_states: window.end_layout_states(states),
    };
    let laid_out = LaidOutView {
        element: Some(element),
        fresh: Some(fresh),
    };
    (root, laid_out)
}

#[inline(never)]
fn request_layout_component(
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, LaidOutView) {
    window.with_id(ElementId::from(name), |window| {
        let mut element = render(window, cx);
        let layout_id = element.request_layout(window, cx);
        let laid_out = LaidOutView {
            element: Some(element),
            fresh: None,
        };
        (layout_id, laid_out)
    })
}

/// Renders and prepaints a view that keeps its drawing at the bounds it was last drawn at, in the
/// layout it has.
pub(crate) fn prepaint_again(
    view: AnyView,
    global_id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> PrepaintedView {
    let entity_id = view.entity_id();
    let kept = match window.element_state_mut::<Box<ViewElementState>>(global_id) {
        Some(state) => std::mem::take(&mut state.kept),
        None => KeptWith::default(),
    };
    let mut view = Some(view);
    prepaint_view(
        entity_id,
        Some(global_id),
        bounds,
        &mut LaidOutView::default(),
        kept,
        window,
        cx,
        &mut |window, cx| render_view(view.take().unwrap(), window, cx),
    )
}

#[inline(never)]
fn prepaint_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    bounds: Bounds<Pixels>,
    laid_out: &mut LaidOutView,
    kept: KeptWith,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> PrepaintedView {
    window.set_view_id(entity_id);
    window.with_rendered_view(entity_id, |window| {
        let laid_out = std::mem::take(laid_out);
        if laid_out.fresh.is_none()
            && let Some(mut element) = laid_out.element
        {
            element.prepaint(window, cx);
            return PrepaintedView::Uncached(element);
        }

        let global_id = global_id.unwrap();
        window.keeps_drawing(global_id);
        window.with_element_state::<Box<ViewElementState>, _>(global_id, |state, window| {
            let mut state = state.unwrap_or_default();
            state.kept = kept;
            let layout = laid_out.fresh.as_ref().map(|fresh| &fresh.layout);
            let layout = layout.or(state.layout.as_ref());
            let layout = layout.map(|layout| &*layout.kept);
            let stands = window.stands(bounds.origin, layout, state.stands.take());
            state.stands = Some(stands);
            let inputs = window.prepaint_inputs(bounds, state.stands.as_deref());
            let fresh = laid_out.fresh.is_some();
            let inputs = match replay_or_begin(entity_id, &mut state, inputs, fresh, window, cx) {
                Ok(last) => return (PrepaintedView::Replayed(Some(last)), state),
                Err(inputs) => inputs,
            };
            let around = window.begin_within(state.laid_within.take());
            let element = match laid_out.fresh.zip(laid_out.element) {
                Some((fresh, mut element)) => {
                    window.hold_element_states(fresh.element_states);
                    let (_, accessed) =
                        cx.detect_accessed_entities(true, |cx| element.prepaint(window, cx));
                    state.layout = Some(fresh.layout);
                    let mut reads = window.reads(fresh.accessed);
                    reads.take_in(accessed);
                    state.reads = Some(reads);
                    element
                }
                None => {
                    window.drawing_now(entity_id);
                    let kept = state.layout.as_ref().map(|layout| layout.kept.clone());
                    let stands = state.stands.as_deref();
                    let ((element, kept), accessed) = cx.detect_accessed_entities(true, |cx| {
                        let element = render(window, cx);
                        prepaint_rendered(entity_id, element, kept, stands, bounds, window, cx)
                    });
                    if let Some((layout, kept)) = state.layout.as_mut().zip(kept) {
                        layout.kept = kept;
                    }
                    state.reads = Some(window.reads(accessed));
                    element
                }
            };
            state.laid_within = window.end_within(around);
            state.prepainted = Some(window.end_drawing(entity_id, inputs));
            (PrepaintedView::Drawn(element), state)
        })
    })
}

/// Takes the view's last drawing where it stands, or gives its inputs back and begins a new one.
#[inline(never)]
fn replay_or_begin(
    entity_id: EntityId,
    state: &mut ViewElementState,
    inputs: Box<PrepaintInputs>,
    fresh: bool,
    window: &mut Window,
    cx: &mut App,
) -> Result<Box<LastPaint>, Box<PrepaintInputs>> {
    let (prepainted, painted) = (state.prepainted.take(), state.painted.take());
    let mut last = window.last_drawing(entity_id, prepainted, painted);
    let layout = state.layout.as_ref().map(|layout| &*layout.kept);
    let stands = !fresh
        && !window.must_draw(entity_id)
        && (last.as_mut()).is_some_and(|last| window.can_replay(entity_id, last, &inputs, layout));

    if stands && let Some(last) = last.take() {
        let (prepainted, paint) = window.replay_prepaint(entity_id, last, &inputs, cx);
        state.prepainted = Some(prepainted);
        return Ok(Box::new(paint));
    }

    window.begin_drawing(entity_id, &inputs, last.as_ref());
    Err(inputs)
}

/// Lays out and prepaints a view rendered only now, where it was given `bounds`: in the layout it
/// kept, or in one of its own. Answers the layout that took the place of the one it kept, if one did.
fn prepaint_rendered(
    entity_id: EntityId,
    mut element: AnyElement,
    kept: Option<Rc<KeptLayout>>,
    stands: Option<&Stands>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, Option<Rc<KeptLayout>>) {
    if let Some(kept) = kept {
        if window.is_the_part(entity_id) {
            let began = window.begin_layout_again(kept);
            let root = element.request_layout(window, cx);
            let kept = window.end_layout_again(began, root, cx);
            if window.fits_where_it_lay(&kept, stands, cx) {
                element.prepaint(window, cx);
            }
            return (element, Some(kept));
        }
        let began = window.begin_adoption(kept.clone());
        let root = element.request_layout(window, cx);
        if window.end_adoption(began, root, cx) {
            element.prepaint(window, cx);
            return (element, None);
        }
        kept.comes_apart();
        window.draw_again(entity_id);
        if window.draws_alone() {
            return (element, None);
        }
    }
    element.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
    if !window.is_the_part(entity_id) || window.holds_all_it_draws() {
        element.prepaint_at(bounds.origin, window, cx);
    }
    (element, None)
}

#[inline(never)]
fn prepaint_component(
    name: &'static str,
    laid_out: &mut LaidOutView,
    window: &mut Window,
    cx: &mut App,
) -> PrepaintedView {
    let mut element = laid_out.element.take().unwrap();
    window.with_id(ElementId::from(name), |window| {
        element.prepaint(window, cx);
    });
    PrepaintedView::Uncached(element)
}

#[inline(never)]
pub(crate) fn paint_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    prepainted: &mut PrepaintedView,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| {
        if let PrepaintedView::Uncached(element) = prepainted {
            element.paint(window, cx);
            return;
        }

        window.with_element_state::<Box<ViewElementState>, _>(
            global_id.unwrap(),
            |state, window| {
                let mut state = state.unwrap_or_default();
                state.painted = match prepainted {
                    PrepaintedView::Drawn(element) => {
                        let is_whole = (state.prepainted.as_ref())
                            .is_some_and(|prepainted| prepainted.is_drawn_whole());
                        let began = window.begin_painting(entity_id, is_whole, cx);
                        let ((), accessed) =
                            cx.detect_accessed_entities(true, |cx| element.paint(window, cx));
                        if let Some(reads) = &mut state.reads {
                            reads.take_in(accessed);
                        }
                        Some(window.end_painting(entity_id, began, cx))
                    }
                    PrepaintedView::Replayed(last) => {
                        (last.take()).map(|last| window.replay_paint(entity_id, *last, cx))
                    }
                    PrepaintedView::Uncached(_) => None,
                };
                ((), state)
            },
        )
    });
}

#[inline(never)]
fn paint_component(
    name: &'static str,
    prepainted: &mut PrepaintedView,
    window: &mut Window,
    cx: &mut App,
) {
    if let PrepaintedView::Uncached(element) = prepainted {
        window.with_id(ElementId::Name(name.into()), |window| {
            element.paint(window, cx);
        });
    }
}

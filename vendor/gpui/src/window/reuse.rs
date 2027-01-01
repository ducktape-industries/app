//! How a window reuses what a cached view drew in the last frame. A view's records lie at an offset
//! from those of the view around it, so they stay found when the outer view is taken whole; what the
//! reuse of a view turns out to have got wrong is drawn again before the frame is shown. The drawing
//! of a view that a scroll or the layout took elsewhere stands there, moved, as long as nothing tells
//! it from one drawn there, and what goes by its place is drawn again. A view that fits in what clips
//! it is painted whole, with that clip kept apart, so its drawing is one for wherever an edge cuts it.

use super::{
    AnyImageCache, ContentMask, Frame, GaveUp, HitTest, Hitbox, HitboxId, PaintIndex, Pixels,
    PrepaintStateIndex, Window,
    a11y::A11yMark,
    around::{Inner, PrepaintedAround, PrepaintedInner},
    fit::{LaidBox, Shows, Taking},
    moves::NextMoves,
    reads::{Reads, Shown},
};
use crate::{
    Along, App, Axis, Bounds, Corners, Decorations, Edges, ElementId, EntityId, FocusId,
    GlobalElementId, GroupHitboxes, IsZero, LayoutId, MouseMoveEvent, Point, ScaledPixels,
    ScrollEvent, ScrollTargetId, SharedString, Size, TextStyle, TouchEvent, TransformationMatrix,
    WindowControls,
    key_dispatch::Clip,
    numbered::Number,
    px,
    scene::{NowAt, Placed, Refit, Way},
    taffy::{KeptLayout, LaidAt, LaidWithin, LayingAgain, LayingOut, LayoutScopes},
    view::{LaidOutView, ViewElementState},
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    mem,
    ops::Range,
    rc::Rc,
};

/// What a view's layout depends on beside its own state.
#[derive(Clone, PartialEq)]
pub(crate) struct LayoutInputs {
    text_style: Rc<TextStyle>,
    rem_size: Pixels,
}

/// What a view's drawing depends on beside its own state, as far as its prepaint can tell.
#[derive(Clone)]
pub(crate) struct PrepaintInputs {
    pub(super) at: Point<Pixels>,
    /// A scroll of what is around the view takes the clips in that along. Of a drawing that was
    /// taken since, these are the clips it was taken in last.
    pub(super) clip: Clip,
    laid: Laid,
    pub(super) around: Surroundings,
}

/// Where the layout has a view, wherever the scrolls around it have taken it since.
#[derive(Clone, Copy, PartialEq)]
struct Laid {
    at: Point<Pixels>,
    /// How far into a device pixel that is: the edges in the view are snapped by it.
    into_pixel: Point<f32>,
}

/// What a view takes from around it that no move of what it lies in changes.
#[derive(Clone, PartialEq)]
pub(super) struct Surroundings {
    pub(super) size: Size<Pixels>,
    pub(super) text_style: Rc<TextStyle>,
    pub(super) rem_size: Pixels,
    pub(super) pose: Pose,
}

/// What everything painted now is painted through.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub(super) opacity: f32,
    transformation: TransformationMatrix,
}

impl Pose {
    /// Where what is laid out at `laid` shows in the window.
    fn shown(&self, laid: Bounds<Pixels>, scale_factor: f32) -> Bounds<Pixels> {
        through(self.transformation, laid, scale_factor)
    }

    /// Where what shows at `shown` is laid out.
    fn laid(&self, shown: Bounds<Pixels>, scale_factor: f32) -> Bounds<Pixels> {
        through(self.transformation.inverse(), shown, scale_factor)
    }
}

fn through(
    transformation: TransformationMatrix,
    bounds: Bounds<Pixels>,
    scale_factor: f32,
) -> Bounds<Pixels> {
    if transformation == TransformationMatrix::unit() {
        return bounds;
    }
    let bounds = transformation.transform_bounds(bounds.scale(scale_factor));
    bounds.map(|side| px(side.0 / scale_factor))
}

/// What an element is painted through, and the clip that is behind.
pub(super) type PaintedThrough = (TransformationMatrix, ContentMask<ScaledPixels>);

/// What a window answered a view that asked it something as it was drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Answer {
    Focused(Option<FocusId>),
    IsFocused(FocusId, bool),
    ContainsFocused(FocusId, bool),
    WithinFocused(FocusId, bool),
    Active(bool),
    Hovered(bool),
    Keyboard(bool),
    Touch(bool),
    Fullscreen(bool),
    Maximized(bool),
    Decorations(Decorations),
    Controls(WindowControls),
    SafeArea(Edges<Pixels>),
    SoftKeyboard(Edges<Pixels>),
    DisplayCorners(Corners<Pixels>),
    VisualViewport(Bounds<Pixels>),
    FullyVisible(Bounds<Pixels>),
    HoldsPointer(HitboxId),
    IsPointerHeld(bool),
    /// Whether the pointer is on the hitbox. The hit test of each draw tells who was answered
    /// otherwise by the one before ([`Frame::painted_by`]).
    IsOver(HitboxId),
    /// None that can change: some of the view is drawn by this one.
    DrawnIn(EntityId),
    /// None that can change: a scroller of the view is a stop of the Tab key only while none lies in
    /// it, which whatever is drawn in it tells.
    GoesByStops,
    /// None that can change: a scroller of the view shows a control in it that the keys come to.
    ShowsWhatKeysReach,
    /// None that can change: something in the view scrolls to what asks for it within
    /// ([`Window::request_autoscroll`]).
    TakesScrolls,
}

/// What a frame's views were answered.
pub(super) type Answers = RefCell<FxHashMap<EntityId, FxHashSet<Answer>>>;

/// The views in sight that stand elsewhere than they were drawn, with the box each reaches there and
/// what is heard in it.
pub(super) type Moved = FxHashMap<EntityId, (Bounds<Pixels>, Hears)>;

/// The kinds of pointer event that something in a view listens to. A scroll and a finger's own events
/// come once a frame while a list goes by, so they are told from the rest.
#[derive(Clone, Copy, Default)]
pub(super) struct Hears(u8);

/// The clip of what nothing clips.
pub(super) const UNCLIPPED: ContentMask<Pixels> = ContentMask {
    bounds: Bounds {
        origin: Point {
            x: px(-1e7),
            y: px(-1e7),
        },
        size: Size {
            width: px(2e7),
            height: px(2e7),
        },
    },
};

/// A cached view that is drawn now, and all that clips it from around it.
#[derive(Clone, Copy)]
pub(super) struct ClippedView {
    pub(super) view: EntityId,
    pub(super) by: ContentMask<Pixels>,
    /// It is drawn whole in something painted through a transformation, whose clip is kept apart with
    /// the rest while it is.
    pub(super) is_lifted: bool,
}

/// What a view's records lie in: their places count from where its own begin.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Around {
    Window,
    View(EntityId),
    /// A deferred element, drawn apart from the view that deferred it.
    Deferred(DeferredId),
}

/// One drawing of a deferred element, by which what lies in it names it. It stands for as long as
/// that drawing is taken whole, and the next drawing of the element is another.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct DeferredId(u64);

/// Where an element was drawn, for whoever keeps that past the frame it was drawn in. A scroll may
/// have taken it on since without a drawing.
#[derive(Clone, Copy, Debug)]
pub struct DrawnBounds {
    view: EntityId,
    bounds: Bounds<Pixels>,
    /// How far that is from where the layout had it.
    offset: Point<Pixels>,
    /// Set where that is all of the element's box, which follows the size its view is given.
    element: Option<LayoutId>,
    /// What clips it inside the cached view it is in, and that view.
    clip: ContentMask<Pixels>,
    clipped_in: Option<EntityId>,
}

/// What cut a view's drawing, inside the view around it.
#[derive(Clone, Copy, Default)]
pub(super) struct DrawnIn {
    clip: ContentMask<Pixels>,
    /// It is drawn as if nothing around it clipped it.
    is_whole: bool,
}

/// What a view comes to as it is prepainted: itself, or with the views in it that keep their drawings.
#[derive(Clone, Copy, Default)]
pub(super) struct Reach {
    /// The box around its own place and that of every element and hitbox in it, where it was drawn.
    bounds: Bounds<Pixels>,
    /// Something in it does not move along with it ([`Element::moves_along`]).
    stays: bool,
    /// Something in it goes by how much of it is in sight ([`Window::content_mask`]).
    asks_sight: bool,
    /// Something in it goes by where the layout has it ([`Window::laid_at`]).
    asks_place: bool,
    /// An edge in it lies at other than whole device pixels from where the layout has the view, along
    /// each axis.
    between_pixels: Point<bool>,
}

/// What a view comes to as it is painted.
#[derive(Clone, Copy, Default)]
pub(super) struct PaintReach {
    /// The box around everything painted, what was clipped away too. What is kept of a view has it
    /// where the view is laid out, before what it is painted through.
    pub(super) bounds: Bounds<Pixels>,
    /// Something painted goes by how much of it is in sight.
    pub(super) asks_sight: bool,
    pub(super) hears: Hears,
}

#[derive(Clone)]
pub(crate) struct Prepainted {
    pub(super) within: Around,
    pub(super) range: Range<PrepaintStateIndex>,
    pub(super) inputs: Box<PrepaintInputs>,
    pub(super) reach: Reach,
    /// What it comes to without the views in it.
    pub(super) own: Reach,
    pub(super) scrolled: Point<Pixels>,
    /// The layout has it elsewhere than where it was drawn, and all that was laid out in it, which was
    /// told nothing of that.
    pub(super) is_laid_elsewhere: bool,
    /// What clips it is elsewhere than what cut its drawing, and all that lies in it.
    pub(super) is_cut_elsewhere: bool,
    /// It was given another size since it was drawn, and what lies in it may have been too.
    is_fitted: bool,
    pub(super) drawn_in: DrawnIn,
    /// The states of the views that lie right in it.
    pub(super) holds: Vec<Number>,
}

#[derive(Clone)]
pub(crate) struct Painted {
    pub(super) range: Range<PaintIndex>,
    /// What it painted, where the view around it holds that.
    pub(super) placed: Placed,
    /// What it was painted through, wherever that has changed to since ([`Way`]).
    pub(super) pose: Pose,
    pub(super) clip: Clip,
    pub(super) drawn_in: DrawnIn,
    pub(super) through: Option<PaintedThrough>,
    pub(super) reach: PaintReach,
    /// What it comes to without the views in it.
    pub(super) own: PaintReach,
    /// The groups whose hover or press it painted by, and which was around it, if any.
    pub(super) groups: Vec<(SharedString, Option<HitboxId>)>,
}

/// What a view stands in beside its inputs: what it takes when it is drawn with nothing around it
/// drawn. The groups, image caches, scrollers and what is provided are those between it and the view
/// around it that keeps its drawing, whose own are its own to keep.
pub(crate) struct Stands {
    /// The offset it was given, from its own place: a scroll takes both along.
    pub(super) offset: Point<Pixels>,
    /// How far what is between the view around it and it moved it.
    pub(super) offset_within: Point<Pixels>,
    pub(super) through: Option<PaintedThrough>,
    pub(super) laid_at: Option<LaidAt>,
    pub(super) groups: Vec<(SharedString, HitboxId)>,
    pub(super) image_caches: Vec<AnyImageCache>,
    pub(super) scrollers: Vec<ScrollTargetId>,
    /// The node of the accessibility tree it is in.
    pub(super) node: Option<accesskit::NodeId>,
    pub(super) provided: Vec<Rc<dyn Any>>,
}

/// How much of what an element stands in was around a view when it began to be prepainted.
#[derive(Clone, Copy, Default)]
struct StoodIn {
    groups: usize,
    image_caches: usize,
    scrollers: usize,
    provided: usize,
}

/// A cached view's drawing in the last frame, at its places there.
pub(crate) struct LastDrawing {
    pub(super) prepaint: Range<PrepaintStateIndex>,
    pub(super) paint: Range<PaintIndex>,
    pub(super) painted: Painted,
    pub(super) inputs: Box<PrepaintInputs>,
    pub(super) reach: Reach,
    pub(super) own: Reach,
    /// How far from where it was drawn the last frame had it.
    pub(super) scrolled: Point<Pixels>,
    pub(super) drawn_in: DrawnIn,
    pub(super) holds: Vec<Number>,
    is_fitted: bool,
    /// How it is taken into this frame.
    pub(super) taking: Taking,
    /// The views in it, where it is taken around them: what it comes to is of itself alone then.
    pub(super) inner: Vec<Inner>,
}

/// What [`Window::fit`] changes of a drawing.
#[derive(Clone, Copy)]
struct Stood {
    at: Point<Pixels>,
    laid: Laid,
    size: Size<Pixels>,
    reach: Reach,
    own: Reach,
    is_fitted: bool,
}

/// What a view that stands painted in the last frame, and how far from there this one has it.
pub struct LastPaint {
    range: Range<PaintIndex>,
    painted: Painted,
    moved: Point<Pixels>,
    /// How far it is from where it was drawn.
    scrolled: Point<Pixels>,
    /// Where the boxes are whose ground does not go along.
    grounds: FxHashMap<LayoutId, Bounds<Pixels>>,
    is_fitted: bool,
    /// The views in it, where it is taken around them.
    inner: Vec<PrepaintedInner>,
}

/// Where a view's records began in the last frame, and how far that frame had it from where it was
/// drawn.
type LastBegan = (PrepaintStateIndex, PaintIndex, Point<Pixels>);

pub(super) struct Drawing {
    of: Around,
    /// Set when its records in the last frame can be counted on.
    last: Option<LastBegan>,
    pub(super) start: PrepaintStateIndex,
    /// What it comes to so far without the views in it, and what those do.
    pub(super) own: Reach,
    pub(super) inner: Option<Reach>,
    pub(super) into_pixel: Point<f32>,
    pub(super) drawn_in: DrawnIn,
    /// The offset it was given.
    pub(super) offset: Point<Pixels>,
    stood_in: StoodIn,
    pub(super) holds: Vec<Number>,
}

pub(crate) struct PaintBegan {
    start: PaintIndex,
    drawn_in: DrawnIn,
    around: PaintedAround,
    groups_read: usize,
}

/// What was painted of a view by when one in it began to be.
pub(super) struct PaintedAround {
    reach: Bounds<ScaledPixels>,
    asks_sight: bool,
    hears: Hears,
    inner: PaintReach,
}

/// What was laid out of a part that does not fit where it stood, for what is drawn in its stead.
pub(super) struct LaidAside {
    pub(super) id: GlobalElementId,
    pub(super) laid_out: LaidOutView,
    pub(super) answers: Answers,
    pub(super) moves: NextMoves,
}

pub(crate) struct RollBack {
    prepainted: usize,
    replayed: usize,
    held: usize,
    a11y: A11yMark,
}

#[derive(Default)]
pub(crate) struct ViewReuse {
    next_deferred: DeferredId,
    /// The cached views and deferred elements now being prepainted, outermost first.
    pub(super) prepainting: Vec<Drawing>,
    /// Where the cached views and deferred elements now being painted began, outermost first.
    pub(super) painting: Vec<PaintIndex>,
    /// The cached views prepainted in this draw.
    pub(super) prepainted: Vec<EntityId>,
    /// The views whose last drawing was taken in this draw.
    pub(super) replayed: Vec<EntityId>,
    pub(super) first_hitbox: HitboxId,
    /// The groups the elements now being prepainted are in, innermost last.
    pub(super) groups: Vec<(SharedString, HitboxId)>,
    /// What the elements now being prepainted are given, innermost last.
    pub(super) provided: Vec<Rc<dyn Any>>,
    /// The cached views now being drawn, innermost last. The clips inside the last one are those of
    /// the window's stack.
    pub(super) clips: Vec<ClippedView>,
    /// Whether anything drawn since the view now drawn began went by what is in sight.
    pub(super) asks_sight: Cell<bool>,
    /// Whether anything prepainted since then went by where the layout has it.
    asks_place: Cell<bool>,
    /// What listeners were painted since then.
    pub(super) hears: Cell<Hears>,
    /// What the views come to that were painted in it since then.
    pub(super) painted_in: PaintReach,
    /// How much of its box the element now drawn has shown.
    pub(super) shows: Cell<Shows>,
    /// The pointer event that views are drawn in place for.
    told: Hears,
    /// Whether the part drawn alone was drawn whole. It stands in the same clip either way.
    pub(super) part_is_whole: bool,
    /// The views whose last drawing cannot be taken, nor that of any view in them.
    pub(super) again: FxHashSet<EntityId>,
    pub(super) redraw: bool,
    /// Whether each view in sight is drawn where it stands in this draw.
    in_place: bool,
    in_place_while: Vec<Rc<dyn Fn(&App) -> bool>>,
    /// What the frame shown was drawn from.
    pub(super) shown: Shown,
    /// What the last whole draw read in no view that keeps its drawing.
    pub(super) read_unkept: Option<Reads>,
    /// The views that draw some of others ([`Window::drawn_in`]), in the last frame or in this one.
    pub(super) draws_for: RefCell<FxHashSet<EntityId>>,
    /// The views the next draw is for.
    pub(super) marked: Vec<EntityId>,
    /// The view now drawn with nothing around it drawn.
    pub(super) alone: Option<EntityId>,
    /// The layout nodes around the part drawn alone that no longer lie as they were drawn, where it
    /// does not fit where it stood.
    pub(super) moved: Option<Vec<LayoutId>>,
    /// Whether something laid out in that part defers its drawing.
    pub(super) defers: bool,
    /// Why that part was laid out and not prepainted, where it was found not to fit by then.
    pub(super) unfit: Option<GaveUp>,
    /// The view the last part drawn is drawn along with.
    pub(super) along: Option<EntityId>,
    pub(super) laid_aside: Option<LaidAside>,
    /// The focus that had asked to be seen before the part now drawn.
    pub(super) seen_focus: u64,
    marks_seen: usize,
}

impl Drawing {
    fn window() -> Self {
        Self {
            of: Around::Window,
            last: Some(Default::default()),
            start: PrepaintStateIndex::default(),
            own: Reach::default(),
            inner: None,
            into_pixel: Point::default(),
            drawn_in: DrawnIn::default(),
            offset: Point::default(),
            stood_in: StoodIn::default(),
            holds: Vec::new(),
        }
    }

    pub(super) fn reach(&self) -> Reach {
        let mut reach = self.own;
        if let Some(inner) = self.inner {
            reach.takes_in(inner);
        }
        reach
    }
}

impl PaintReach {
    pub(super) fn takes_in(&mut self, inner: Self) {
        self.bounds = self.bounds.join(&inner.bounds);
        self.asks_sight |= inner.asks_sight;
        self.hears = self.hears.and(inner.hears);
    }

    /// What a view comes to in the window, where it is laid out as `pose` paints it.
    fn laid(self, pose: &Pose, scale_factor: f32) -> Self {
        Self {
            bounds: pose.laid(self.bounds, scale_factor),
            ..self
        }
    }

    /// What a view that `pose` paints comes to where it is laid out, in the window.
    fn shown(self, pose: &Pose, scale_factor: f32) -> Self {
        Self {
            bounds: pose.shown(self.bounds, scale_factor),
            ..self
        }
    }

    /// This, taken so far.
    pub(super) fn taken(self, by: Point<Pixels>) -> Self {
        Self {
            bounds: self.bounds + by,
            ..self
        }
    }
}

impl Hears {
    pub(super) fn of(event: TypeId) -> Self {
        let told_apart = [TypeId::of::<ScrollEvent>(), TypeId::of::<TouchEvent>()];
        let kind = told_apart.iter().position(|kind| *kind == event);
        Self(1 << kind.unwrap_or(told_apart.len()))
    }

    pub(super) fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn any_of(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Whether what holds the pointer is alone told of this.
    fn is_the_holders(self) -> bool {
        self.0 == Self::of(TypeId::of::<MouseMoveEvent>()).0
    }
}

impl Reach {
    pub(super) fn of(bounds: Bounds<Pixels>) -> Self {
        Self {
            bounds,
            ..Self::default()
        }
    }

    /// What this was before it was taken this far.
    pub(super) fn before(self, taken: Point<Pixels>) -> Self {
        Self {
            bounds: self.bounds - taken,
            ..self
        }
    }

    pub(super) fn takes_in(&mut self, inner: Self) {
        self.bounds = self.bounds.union(&inner.bounds);
        self.stays |= inner.stays;
        self.asks_sight |= inner.asks_sight;
        self.asks_place |= inner.asks_place;
        self.takes_in_between(inner.between_pixels);
    }

    fn takes_in_between(&mut self, inner: Point<bool>) {
        self.between_pixels.x |= inner.x;
        self.between_pixels.y |= inner.y;
    }
}

impl Painted {
    /// What it comes to, where `outer` that holds it is laid out.
    pub(super) fn reach_in(&self, outer: &Self, scale_factor: f32) -> PaintReach {
        let shown = self.reach.shown(&self.pose, scale_factor);
        shown.laid(&outer.pose, scale_factor)
    }
}

impl Prepainted {
    pub(crate) fn is_drawn_whole(&self) -> bool {
        self.drawn_in.is_whole()
    }
}

impl DrawnIn {
    pub(super) fn is_whole(&self) -> bool {
        self.is_whole
    }

    /// Whether nothing of a drawing that reaches `reach` was cut away.
    fn holds_all(&self, reach: &Bounds<Pixels>) -> bool {
        let clip = &self.clip.bounds;
        let across = clip.left() <= reach.left() && reach.right() <= clip.right();
        let down = clip.top() <= reach.top() && reach.bottom() <= clip.bottom();
        self.is_whole || reach.is_empty() || (across && down)
    }

    /// Whether `now` is what cut the drawing, taken `by` from there.
    fn stands_in(&self, now: ContentMask<Pixels>, by: Point<Pixels>) -> bool {
        self.is_whole || self.clip.moved(by) == now
    }

    /// Whether `now` cuts a drawing that reaches `reach`, taken `by` from there, as it would cut one
    /// drawn there. Along each axis, what cut the drawing took nothing from it or went as far as it
    /// did.
    fn cuts_as(&self, now: ContentMask<Pixels>, reach: &Bounds<Pixels>, by: Point<Pixels>) -> bool {
        let (was, went, is) = (self.clip.bounds, self.clip.bounds + by, now.bounds);
        let across = (was.left() <= reach.left() && reach.right() <= was.right())
            || (went.left() == is.left() && went.right() == is.right());
        let down = (was.top() <= reach.top() && reach.bottom() <= was.bottom())
            || (went.top() == is.top() && went.bottom() == is.bottom());
        self.is_whole || (across && down)
    }

    /// Whether neither it nor `now` lets anything through of a view that passed over `passed`.
    fn hides_as(&self, now: ContentMask<Pixels>, passed: &Bounds<Pixels>) -> bool {
        !self.is_whole && !passed.intersects(&self.clip.bounds) && !passed.intersects(&now.bounds)
    }
}

impl PrepaintStateIndex {
    /// Where this is once what was `was` long before it is `is` long.
    pub(super) fn resized(&self, was: &Self, is: &Self) -> Self {
        self.after(is).since(was)
    }

    /// Where a view begins, before it named the state it keeps its drawing in.
    pub(super) fn before_its_state(&self) -> Self {
        Self {
            accessed_element_states_index: self.accessed_element_states_index - 1,
            ..self.clone()
        }
    }

    pub(super) fn since(&self, start: &Self) -> Self {
        Self {
            hitboxes_index: self.hitboxes_index - start.hitboxes_index,
            tooltips_index: self.tooltips_index - start.tooltips_index,
            deferred_draws_index: self.deferred_draws_index - start.deferred_draws_index,
            dispatch_tree_index: self.dispatch_tree_index - start.dispatch_tree_index,
            accessed_element_states_index: self.accessed_element_states_index
                - start.accessed_element_states_index,
            line_layout_index: self.line_layout_index.since(&start.line_layout_index),
            a11y_nodes_index: self.a11y_nodes_index - start.a11y_nodes_index,
        }
    }

    pub(super) fn after(&self, start: &Self) -> Self {
        Self {
            hitboxes_index: self.hitboxes_index + start.hitboxes_index,
            tooltips_index: self.tooltips_index + start.tooltips_index,
            deferred_draws_index: self.deferred_draws_index + start.deferred_draws_index,
            dispatch_tree_index: self.dispatch_tree_index + start.dispatch_tree_index,
            accessed_element_states_index: self.accessed_element_states_index
                + start.accessed_element_states_index,
            line_layout_index: self.line_layout_index.after(&start.line_layout_index),
            a11y_nodes_index: self.a11y_nodes_index + start.a11y_nodes_index,
        }
    }
}

impl PaintIndex {
    /// Where this is once what was `was` long before it is `is` long.
    pub(super) fn resized(&self, was: &Self, is: &Self) -> Self {
        self.after(is).since(was)
    }

    /// Where a view begins, before it named the state it keeps its drawing in.
    pub(super) fn before_its_state(&self) -> Self {
        Self {
            accessed_element_states_index: self.accessed_element_states_index - 1,
            ..self.clone()
        }
    }

    /// Where this is, counted from where the window's paint begins, once what was prepainted `was`
    /// long is `is` long.
    pub(super) fn after_prepaint(&self, was: &PrepaintStateIndex, is: &PrepaintStateIndex) -> Self {
        Self {
            accessed_element_states_index: self.accessed_element_states_index
                + is.accessed_element_states_index
                - was.accessed_element_states_index,
            line_layout_index: (self.line_layout_index.after(&is.line_layout_index))
                .since(&was.line_layout_index),
            ..self.clone()
        }
    }

    pub(super) fn since(&self, start: &Self) -> Self {
        Self {
            #[cfg(any(test, feature = "test-support"))]
            debug_bounds_index: self.debug_bounds_index - start.debug_bounds_index,
            mouse_listeners_index: self.mouse_listeners_index - start.mouse_listeners_index,
            input_handlers_index: self.input_handlers_index - start.input_handlers_index,
            cursor_styles_index: self.cursor_styles_index - start.cursor_styles_index,
            accessed_element_states_index: self.accessed_element_states_index
                - start.accessed_element_states_index,
            tab_handle_index: self.tab_handle_index - start.tab_handle_index,
            line_layout_index: self.line_layout_index.since(&start.line_layout_index),
            painted_images_index: self.painted_images_index - start.painted_images_index,
        }
    }

    pub(super) fn after(&self, start: &Self) -> Self {
        Self {
            #[cfg(any(test, feature = "test-support"))]
            debug_bounds_index: self.debug_bounds_index + start.debug_bounds_index,
            mouse_listeners_index: self.mouse_listeners_index + start.mouse_listeners_index,
            input_handlers_index: self.input_handlers_index + start.input_handlers_index,
            cursor_styles_index: self.cursor_styles_index + start.cursor_styles_index,
            accessed_element_states_index: self.accessed_element_states_index
                + start.accessed_element_states_index,
            tab_handle_index: self.tab_handle_index + start.tab_handle_index,
            line_layout_index: self.line_layout_index.after(&start.line_layout_index),
            painted_images_index: self.painted_images_index + start.painted_images_index,
        }
    }
}

impl PrepaintInputs {
    /// How far the view is from where the layout has it.
    pub(super) fn offset(&self) -> Point<Pixels> {
        self.at - self.laid.at
    }

    pub(super) fn into_pixel(&self) -> Point<f32> {
        self.laid.into_pixel
    }
}

/// The drawing of a view that is given another size ([`Window::fit`]).
impl LastDrawing {
    pub(super) fn first_node(&self) -> usize {
        self.prepaint.start.dispatch_tree_index
    }

    /// Its nodes, in runs: each but the last ends at the element of the next of the views it is taken
    /// around.
    pub(super) fn nodes(&self) -> Vec<Range<usize>> {
        let mut from = self.first_node();
        let mut runs = Vec::with_capacity(self.inner.len() + 1);
        for inner in &self.inner {
            runs.push(from..inner.prepaint.start.dispatch_tree_index);
            from = inner.prepaint.end.dispatch_tree_index;
        }
        runs.push(from..self.prepaint.end.dispatch_tree_index);
        runs
    }

    fn stood(&self) -> Stood {
        Stood {
            at: self.inputs.at,
            laid: self.inputs.laid,
            size: self.inputs.around.size,
            reach: self.reach,
            own: self.own,
            is_fitted: self.is_fitted,
        }
    }

    fn stands_again(&mut self, stood: Stood) {
        self.inputs.at = stood.at;
        self.inputs.laid = stood.laid;
        self.inputs.around.size = stood.size;
        self.reach = stood.reach;
        self.own = stood.own;
        self.is_fitted = stood.is_fitted;
        self.taking = Taking::default();
    }

    /// Whether nothing of what `count` counts is its own, beside that of the views it is taken around.
    pub(super) fn has_none_itself(&self, count: impl Fn(&PrepaintStateIndex) -> usize) -> bool {
        let of = |range: &Range<PrepaintStateIndex>| count(&range.end) - count(&range.start);
        let of_inner: usize = self.inner.iter().map(|inner| of(&inner.prepaint)).sum();
        of_inner == of(&self.prepaint)
    }

    /// The same, of what is counted as it is painted.
    fn painted_none_itself(&self, count: impl Fn(&PaintIndex) -> usize) -> bool {
        let of = |range: &Range<PaintIndex>| count(&range.end) - count(&range.start);
        let of_inner: usize = self.inner.iter().map(|inner| of(&inner.paint)).sum();
        of_inner == of(&self.paint)
    }

    /// Where the last frame has the view, as far as it was taken along whole since it was drawn.
    pub(super) fn stood_at(&self) -> Bounds<Pixels> {
        Bounds::new(self.inputs.at + self.scrolled, self.inputs.around.size)
    }

    pub(super) fn has_the_size_of(&self, now: &PrepaintInputs) -> bool {
        self.inputs.around.size == now.around.size
    }

    /// Whether something in it goes by where it is, or by where the boxes in it are.
    pub(super) fn goes_by_its_place(&self) -> bool {
        self.reach.asks_place || self.reach.stays
    }

    pub(super) fn takes_in_between(&mut self, between: Point<bool>) {
        self.reach.takes_in_between(between);
        self.own.takes_in_between(between);
    }

    /// Becomes the drawing of the view as it would be drawn at the size it has `now`, in the place from
    /// which what it shows is taken to where it is now. `boxes` are those that did not go along, and what
    /// lies over the boxes in the view `reaches` so far now.
    pub(super) fn takes(
        &mut self,
        by: Point<Pixels>,
        boxes: Vec<Option<Bounds<Pixels>>>,
        reaches: Option<Bounds<Pixels>>,
        now: &PrepaintInputs,
    ) {
        let scrolled = self.scrolled + by;
        for reach in [&mut self.reach, &mut self.own] {
            let reaches = reaches.map(|reaches| reach.bounds.union(&(reaches - scrolled)));
            reach.bounds = reaches.unwrap_or(reach.bounds);
        }
        self.inputs.at = now.at - scrolled;
        self.inputs.laid = now.laid;
        self.inputs.around.size = now.around.size;
        self.is_fitted = true;
        self.taking.boxes = boxes;
    }

    /// Whether the last frame had the view at another size than this one has it.
    fn is_refitted(&self) -> bool {
        self.taking.boxes.iter().any(Option::is_some)
    }
}

impl LastDrawing {
    /// Whether `now` has the view as it was drawn, where it was.
    fn stands_in(&self, now: &PrepaintInputs) -> bool {
        let was = &self.inputs;
        let is_there = was.at == now.at && self.is_laid_alike(now) && !self.is_refitted();
        is_there && was.clip == now.clip && was.around == now.around
    }

    /// Whether the view only moved from where it was drawn to where `now` has it, and nothing outside
    /// it goes by its place: what it deferred, which is drawn over all that clips the view, or the
    /// platform, which asks the input handler it registered where its words are.
    fn moves_to(&self, now: &PrepaintInputs) -> bool {
        let goes_by_its_clip = self.goes_by_sight() || self.reach.stays;
        self.is_all_in_its_place()
            && now.around.pose.transformation == TransformationMatrix::unit()
            && self.inputs.around == now.around
            && self.is_laid_alike(now)
            && (!goes_by_its_clip || self.inputs.clip == now.clip)
    }

    /// Whether `now` paints the view through another transformation than it was painted through, and
    /// its drawing is the one it would have there, taken that way. Where nothing transforms it, it is
    /// painted anew: an edge is drawn sharp and a letter in its own pixels there. So it is where
    /// something of it was cut, as another box shows through a transformation, or goes by that box.
    /// Of a view that was out of sight there was nothing to cut, and there is nothing now while none
    /// of it is in `sight`, which is that box where the view is laid out.
    fn is_shown_through(&self, now: &PrepaintInputs, sight: &Bounds<Pixels>) -> bool {
        let (was, is) = (&self.inputs.around, &now.around);
        let (from, to) = (self.painted.pose.transformation, is.pose.transformation);
        let is_through_another = from != to && to != TransformationMatrix::unit();
        let was_held = self.drawn_in.holds_all(&self.reach.bounds)
            && self.painted.drawn_in.holds_all(&self.painted.reach.bounds);
        let [drawn, _, here] = self.reaches(now);
        let in_sight = ContentMask { bounds: *sight };
        let is_hidden = (self.painted.drawn_in).hides_as(in_sight, &drawn.union(&here));
        is_through_another
            && Way::between(from, to, Point::default()).is_some()
            && (was.size == is.size && was.text_style == is.text_style)
            && (was.rem_size == is.rem_size && was.pose.opacity == is.pose.opacity)
            && self.is_laid_alike(now)
            && !self.is_refitted()
            && self.inner.is_empty()
            && self.is_all_in_its_place()
            && !(self.goes_by_sight() || self.reach.stays)
            && (was_held || is_hidden)
            && self.painted.placed.is_all_transformed()
    }

    /// Whether nothing of it is drawn or asked for by its place from outside it.
    pub(super) fn is_all_in_its_place(&self) -> bool {
        self.has_none_itself(|index| index.deferred_draws_index)
            && self.painted_none_itself(|index| index.input_handlers_index)
    }

    /// Whether what is in the view is laid out the same where the layout has it `now`.
    pub(super) fn is_laid_alike(&self, now: &PrepaintInputs) -> bool {
        let (was, now) = (&self.inputs.laid, &now.laid);
        let between = self.reach.between_pixels;
        let is_snapped_alike = |axis: Axis| {
            was.into_pixel.along(axis) == now.into_pixel.along(axis) || !between.along(axis)
        };
        let stands = was.at == now.at || !self.reach.asks_place;
        stands && is_snapped_alike(Axis::Horizontal) && is_snapped_alike(Axis::Vertical)
    }

    pub(super) fn goes_by_sight(&self) -> bool {
        self.reach.asks_sight | self.painted.reach.asks_sight
    }

    /// How far from where the last frame had it `now` has it.
    fn moves_by(&self, now: &PrepaintInputs) -> Point<Pixels> {
        now.at - self.inputs.at - self.scrolled
    }

    /// The boxes it reaches where it was drawn, where the last frame had it and where `now` has it.
    fn reaches(&self, now: &PrepaintInputs) -> [Bounds<Pixels>; 3] {
        let reach = self.reach.bounds;
        let scrolled = now.at - self.inputs.at;
        [reach, reach + self.scrolled, reach + scrolled]
    }

    /// Whether nothing of it is in sight where it was drawn, where `now` has it or in between. Every
    /// place its records tell then stays one that nobody sees or points at, on the side of the view
    /// it left by. One that was not drawn whole holds what its own clip left of it, so it has to be
    /// out of that, as it was drawn and as it is now: the view around it may be cut there now and come
    /// in sight with no drawing.
    fn is_unseen(&self, now: &PrepaintInputs) -> bool {
        let [drawn, _, here] = self.reaches(now);
        let passed = drawn.union(&here);
        match self.drawn_in.is_whole {
            true => !passed.intersects(&now.clip.within.bounds),
            false => self.drawn_in.hides_as(now.clip.own, &passed),
        }
    }

    /// Whether all of `reach` lies in `clip`, along each way that it was taken.
    fn lies_in(
        &self,
        clip: ContentMask<Pixels>,
        reach: &Bounds<Pixels>,
        now: &PrepaintInputs,
    ) -> bool {
        let scrolled = now.at - self.inputs.at;
        let mask = clip.bounds;
        let across = mask.left() <= reach.left() && reach.right() <= mask.right();
        let down = mask.top() <= reach.top() && reach.bottom() <= mask.bottom();
        (across || scrolled.x.is_zero()) && (down || scrolled.y.is_zero())
    }

    /// Whether its drawing holds all that would be drawn where `now` has it, so that it can be clipped
    /// there: what cut it as it was drawn cut it as `now` does, and nothing in it goes by what is in
    /// sight. A view that goes by that has to be all in sight where the last frame had it and where
    /// `now` has it.
    fn holds_all(&self, now: &PrepaintInputs) -> bool {
        let [drawn, last, here] = self.reaches(now);
        let Clip { own, within } = now.clip;
        match self.goes_by_sight() {
            false => (self.drawn_in).cuts_as(own, &drawn, now.at - self.inputs.at),
            true => self.lies_in(within, &last, now) && self.lies_in(within, &here, now),
        }
    }

    fn asks_for_a_tooltip(&self) -> bool {
        !self.has_none_itself(|index| index.tooltips_index)
    }
}

/// When a view is drawn, and when its last drawing stands.
impl Window {
    /// Whether `view` changed since it was last drawn. What was notified since this draw began
    /// counts, for the views it has not come to yet.
    pub(crate) fn must_draw(&mut self, view: EntityId) -> bool {
        let marks = self.invalidator.update_count();
        if self.reuse.marks_seen != marks {
            self.reuse.marks_seen = marks;
            for view in self.invalidator.marked_views() {
                self.mark_view_dirty(view);
            }
        }
        self.refreshing.is_some()
            || self.dirty_views.contains(&view)
            || self.reuse.again.contains(&view)
    }

    /// `view` renders from its state as it is now, so a change made to it earlier in this draw is
    /// not kept for the next.
    pub(crate) fn drawing_now(&mut self, view: EntityId) {
        self.views_drawn += 1;
        self.invalidator.forget_view(view);
    }

    /// Has `view` drawn in this draw, which has not come to it yet.
    pub(crate) fn draw_now(&mut self, view: EntityId) {
        self.dirty_views.insert(view);
    }

    /// Tells the parts made where the element tree now stands apart.
    pub(crate) fn next_part_id(&mut self) -> ElementId {
        let path = self.element_id_stack.hash();
        let made = self.next_frame.parts.entry(path).or_default();
        *made += 1;
        ElementId::Integer(*made)
    }

    /// What this draw took of `view`'s last drawing is wrong: it draws once more, with everything
    /// in `view` anew, before anything is shown.
    pub(crate) fn draw_again(&mut self, view: EntityId) {
        self.reuse.again.insert(view);
        self.reuse.redraw = true;
    }

    /// Whether a part of the window is drawn now, with nothing around it drawn.
    pub(crate) fn draws_alone(&self) -> bool {
        self.reuse.alone.is_some()
    }

    /// Whether `view` is the part drawn now.
    pub(crate) fn is_the_part(&self, view: EntityId) -> bool {
        self.reuse.alone == Some(view)
    }

    /// Says that the view now prepainted keeps its drawing in the element state at `id`.
    pub(crate) fn keeps_drawing(&mut self, id: &GlobalElementId) {
        let state = self.number_of_state(id, TypeId::of::<Box<ViewElementState>>());
        (self.next_frame.dispatch_tree).set_kept(id.clone());
        self.held_here().push(state);
    }

    /// The states of the views prepainted right in what is prepainted now.
    fn held_here(&mut self) -> &mut Vec<Number> {
        match self.reuse.prepainting.last_mut() {
            Some(drawing) => &mut drawing.holds,
            None => &mut self.next_frame.holds,
        }
    }

    pub(super) fn begin_reuse(&mut self, cx: &App) {
        self.mark_answered_otherwise(cx);
        self.reuse.prepainted.clear();
        self.reuse.replayed.clear();
        self.reuse.provided.clear();
        self.reuse.first_hitbox = self.next_hitbox_id;
        self.reuse.in_place = self.draws_in_place(cx);
        self.reuse.marks_seen = self.invalidator.update_count();
    }

    /// Whether the frame just drawn has to be drawn once more. It ends: each time a view that no
    /// longer reuses anything is added.
    pub(super) fn redraws(&mut self) -> bool {
        if !std::mem::take(&mut self.reuse.redraw) {
            self.reuse.again.clear();
            return false;
        }
        for view in self.reuse.again.iter().copied().collect::<Vec<_>>() {
            self.mark_view_dirty(view);
            self.reuse.marked.push(view);
        }
        true
    }

    /// Takes the hit test of the elements now laid out. A view whose last drawing was taken was
    /// painted by the test before it, so one the pointer came to or left is drawn again.
    pub(super) fn settle_hit_test(&mut self) {
        let now = (self.next_frame).hit_test(self.mouse_position, self.captured_hitbox);
        let moved = self.hover_moved(&now);
        self.mouse_hit_test = now;
        for view in self.taken_painted_by(&moved) {
            self.draw_again(view);
        }
    }

    /// The hitboxes of the last frame that the pointer comes to or leaves as the hit test is `now`.
    pub(super) fn hover_moved(&self, now: &HitTest) -> Vec<HitboxId> {
        let hovered = |ids: &[HitboxId], id: &HitboxId| ids.contains(id);
        let (was, now) = (self.mouse_hit_test.hovered(), now.hovered());
        (was.iter().filter(|id| !hovered(now, id)))
            .chain(now.iter().filter(|id| !hovered(was, id)))
            .filter(|id| id.0 < self.reuse.first_hitbox.0)
            .copied()
            .collect()
    }

    /// The views whose last drawing was taken and that were painted by whether the pointer is on any
    /// of `hitboxes`.
    pub(super) fn taken_painted_by(&self, hitboxes: &[HitboxId]) -> Vec<EntityId> {
        let mut views = self.next_frame.painted_by(hitboxes);
        if !views.is_empty() {
            let taken = (self.reuse.replayed.iter().copied()).collect::<FxHashSet<_>>();
            let is_drawn =
                |view: &EntityId| self.reuse.prepainted.contains(view) && !taken.contains(view);
            views.retain(|view| !is_drawn(view));
        }
        views
    }

    pub(super) fn begin_transaction(&mut self) -> RollBack {
        RollBack {
            held: self.held_here().len(),
            prepainted: self.reuse.prepainted.len(),
            replayed: self.reuse.replayed.len(),
            a11y: self.a11y.nodes.mark(),
        }
    }

    /// Takes back what was prepainted since `began`. The views in it moved their records out of the
    /// last frame, or wrote down places in this one, so none of them has a last drawing any more.
    pub(super) fn roll_back(&mut self, began: RollBack) {
        self.held_here().truncate(began.held);
        self.reuse.replayed.truncate(began.replayed);
        let undone = self.reuse.prepainted.split_off(began.prepainted);
        self.reuse.again.extend(undone);
        self.a11y.nodes.rewind(began.a11y);
    }
}

/// What a view asks the window as it is drawn.
impl Window {
    pub(super) fn answer(&self, answer: Answer) {
        if let Some(view) = self.rendered_entity_stack.last() {
            let mut answers = self.next_frame.answers.borrow_mut();
            answers.entry(*view).or_default().insert(answer);
        }
    }

    /// Something the window answers views may be otherwise now: it draws, and in it the views that
    /// would be answered otherwise.
    pub(super) fn ask_again(&mut self) {
        if self.invalidator.not_drawing() {
            self.invalidator.set_dirty(true);
        }
    }

    /// The platform said how the window is, which may be as it was: it draws only where that has a
    /// view answered otherwise.
    pub(super) fn ask_again_where_otherwise(&mut self, cx: &App) {
        let is_otherwise = (self.rendered_frame.answers.borrow().values().flatten())
            .any(|answer| !self.still_answers(answer, cx));
        if is_otherwise {
            self.ask_again();
        }
    }

    fn mark_answered_otherwise(&mut self, cx: &App) {
        let answers = std::mem::take(self.rendered_frame.answers.get_mut());
        let drawn_in = answers
            .values()
            .flatten()
            .filter_map(|answer| match answer {
                Answer::DrawnIn(view) => Some(*view),
                _ => None,
            });
        self.reuse.draws_for = RefCell::new(drawn_in.collect());
        for (view, answers) in &answers {
            if !answers.iter().all(|answer| self.still_answers(answer, cx)) {
                self.mark_view_dirty(*view);
                self.reuse.marked.push(*view);
            }
        }
        *self.rendered_frame.answers.get_mut() = answers;
    }

    fn still_answers(&self, answer: &Answer, cx: &App) -> bool {
        match *answer {
            Answer::Focused(focus) => self.focus == focus,
            Answer::IsFocused(id, was) => id.is_focused(self) == was,
            Answer::ContainsFocused(id, was) => id.contains_focused(self, cx) == was,
            Answer::WithinFocused(id, was) => id.within_focused(self, cx) == was,
            Answer::Active(was) => self.is_window_active() == was,
            Answer::Hovered(was) => self.is_window_hovered() == was,
            Answer::Keyboard(was) => self.last_input_was_keyboard() == was,
            Answer::Touch(was) => self.last_input_was_touch() == was,
            Answer::Fullscreen(was) => self.is_fullscreen() == was,
            Answer::Maximized(was) => self.is_maximized() == was,
            Answer::Decorations(was) => self.window_decorations() == was,
            Answer::Controls(was) => self.window_controls() == was,
            Answer::SafeArea(was) => self.insets().safe_area == was,
            Answer::SoftKeyboard(was) => self.insets().ime == was,
            Answer::DisplayCorners(was) => self.insets().corner_radii == was,
            Answer::VisualViewport(was) => self.visual_viewport_bounds() == was,
            Answer::FullyVisible(was) => self.fully_visible_bounds() == was,
            Answer::HoldsPointer(hitbox) => self.captured_hitbox == Some(hitbox),
            Answer::IsPointerHeld(was) => self.captured_hitbox.is_some() == was,
            Answer::IsOver(_)
            | Answer::DrawnIn(_)
            | Answer::GoesByStops
            | Answer::ShowsWhatKeysReach
            | Answer::TakesScrolls => true,
        }
    }

    /// The views at `nodes` of the last frame are taken as they were drawn, by the answers they had,
    /// and move when they would have.
    pub(super) fn keep_answers(&mut self, nodes: Range<usize>) {
        let (last, next) = (&mut self.rendered_frame, &mut self.next_frame);
        for view in last.dispatch_tree.views_in(nodes) {
            let last = (&mut last.answers, &mut last.moves, &mut last.moved);
            keep_answers_of(view, last, next);
        }
    }
}

impl Frame {
    /// Takes what the views in this frame were answered. One that was laid out for its size alone, as
    /// a list's rows out of sight are, is in no frame, and what it was answered goes with it.
    pub(super) fn take_answers(&mut self, answers: &mut Answers) {
        let tree = &self.dispatch_tree;
        let given = answers.get_mut().drain();
        let of_drawn = given.filter(|(view, _)| tree.draws(*view));
        self.answers.get_mut().extend(of_drawn);
    }

    /// The views that were painted by whether the pointer is on any of `hitboxes`.
    pub(super) fn painted_by(&self, hitboxes: &[HitboxId]) -> Vec<EntityId> {
        if hitboxes.is_empty() {
            return Vec::new();
        }
        let goes_by = |answers: &FxHashSet<Answer>| {
            let mut hitboxes = hitboxes.iter();
            hitboxes.any(|hitbox| answers.contains(&Answer::IsOver(*hitbox)))
        };
        (self.answers.borrow().iter())
            .filter(|(_, answers)| goes_by(answers))
            .map(|(view, _)| *view)
            .collect()
    }

    /// Whether any view was drawn by `hitbox` holding the pointer.
    pub(super) fn shows_as_held(&self, hitbox: HitboxId) -> bool {
        let by_it = [Answer::HoldsPointer(hitbox), Answer::IsPointerHeld(true)];
        let answers = self.answers.borrow();
        let mut answers = answers.values().flatten();
        answers.any(|answer| by_it.contains(answer))
    }
}

fn keep_answers_of(
    view: EntityId,
    last: (&mut Answers, &mut NextMoves, &mut Moved),
    next: &mut Frame,
) {
    let (answers, moves, moved) = last;
    next.moved.extend(moved.remove_entry(&view));
    if let Some(answers) = answers.get_mut().remove(&view) {
        next.answers
            .get_mut()
            .entry(view)
            .or_default()
            .extend(answers);
    }
    if let Some(at) = moves.remove(&view) {
        let next = next.moves.entry(view).or_insert(at);
        *next = at.min(*next);
    }
}

/// Where a view's elements stand, for what goes by that from outside the view or after its frame.
impl Window {
    /// Whether `last` may be taken where it moved to `now`, with nothing to tell it from a view
    /// drawn there. What it hears a pointer by tells places as they were, so it is drawn before it
    /// hears any ([`Window::draw_moved_at_pointer`]), and none moves while something goes by the
    /// places of any of them ([`Window::draw_in_place_while`]).
    fn moves_along(&self, last: &LastDrawing, now: &PrepaintInputs) -> bool {
        let [drawn, _, here] = last.reaches(now);
        !self.reuse.in_place
            && !last.reach.stays
            && !last.asks_for_a_tooltip()
            && last.holds_all(now)
            && !self.has_the_pointers_holder(last)
            && !self.hears_what_is_told(last.painted.reach.hears, &[drawn, here])
    }

    /// Whether something in the view was painted by whether the pointer is on it, and a scroll that
    /// takes the view from where the last frame had it to where `now` has it brings the pointer to it
    /// or away. The hit test would tell that too, but only once everything beside it was prepainted,
    /// which is then all drawn again. In a part drawn alone what it tells is drawn alone after it. While
    /// a hitbox holds the pointer it is on nothing else.
    fn moves_at_pointer(&self, last: &LastDrawing, now: &PrepaintInputs) -> bool {
        if self.draws_alone() {
            return false;
        }
        let [_, was, here] = last.reaches(now);
        let (at, by) = (&self.mouse_position, last.moves_by(now));
        let passes = was.contains(at) || here.contains(at);
        if by.is_zero() || !passes || !now.clip.within.bounds.contains(at) {
            return false;
        }
        if self.is_the_pointer_kept() {
            return false;
        }
        let is_at = |hitbox: &Hitbox, by: Point<Pixels>| {
            (hitbox.bounds + by).contains(at) && hitbox.clip.moved(by).bounds.contains(at)
        };
        let held = last.prepaint.start.hitboxes_index..last.prepaint.end.hitboxes_index;
        let met = (self.rendered_frame.hitboxes[held].iter())
            .filter(|hitbox| is_at(hitbox, Point::default()) != is_at(hitbox, by))
            .map(|hitbox| hitbox.id)
            .collect::<Vec<_>>();
        !self.rendered_frame.painted_by(&met).is_empty()
    }

    /// Whether what listens for the pointer event about to be told is where the pointer is, in any
    /// of `boxes`. While a hitbox holds the pointer nothing that moved hears of it, but for a scroll:
    /// the view the holder is in is drawn where it stands.
    fn hears_what_is_told(&self, hears: Hears, boxes: &[Bounds<Pixels>]) -> bool {
        hears.any_of(self.reuse.told)
            && (boxes.iter()).any(|reach| reach.contains(&self.mouse_position))
            && !(self.reuse.told.is_the_holders() && self.is_the_pointer_kept())
    }

    /// Whether a hitbox of this frame or the last holds the pointer.
    fn is_the_pointer_kept(&self) -> bool {
        self.captured_hitbox.is_some_and(|holder| {
            let (now, last) = (&self.next_frame.hitboxes, &self.rendered_frame.hitboxes);
            now.iter().chain(last).any(|hitbox| hitbox.id == holder)
        })
    }

    fn has_the_pointers_holder(&self, last: &LastDrawing) -> bool {
        self.captured_hitbox.is_some_and(|holder| {
            let held = last.prepaint.start.hitboxes_index..last.prepaint.end.hitboxes_index;
            let mut hitboxes = self.rendered_frame.hitboxes[held].iter();
            hitboxes.any(|hitbox| hitbox.id == holder)
        })
    }

    /// Has each view in sight drawn where it stands for as long as `lasts` says, where something goes
    /// by the places of many views, as a drag does, which gpui knows of itself.
    pub fn draw_in_place_while(&mut self, lasts: impl Fn(&App) -> bool + 'static) {
        self.reuse.in_place_while.push(Rc::new(lasts));
    }

    fn draws_in_place(&self, cx: &App) -> bool {
        let lasts = |lasts: &Rc<dyn Fn(&App) -> bool>| lasts(cx);
        cx.has_active_drag() || self.reuse.in_place_while.iter().any(lasts)
    }

    /// Draws where it stands what the pointer comes to of the views that were taken from where they
    /// were drawn and that hear such an `event`, and all of them once something goes by their
    /// places, before any hears of it. While something holds the pointer it comes to none.
    pub(super) fn draw_moved_at_pointer(&mut self, event: &dyn Any, cx: &mut App) {
        if self.rendered_frame.moved.is_empty() || !self.invalidator.not_drawing() {
            return;
        }
        self.reuse.told = Hears::of(event.type_id());
        let all = self.draws_in_place(cx);
        let tree = &self.rendered_frame.dispatch_tree;
        let comes_to = |(view, (drawn, hears)): &(&EntityId, &(Bounds<Pixels>, Hears))| {
            let here = *drawn + tree.scrolled(**view).unwrap_or_default();
            all || self.hears_what_is_told(*hears, &[*drawn, here])
        };
        let moved = (self.rendered_frame.moved.iter())
            .filter(comes_to)
            .map(|(view, _)| *view)
            .collect::<Vec<_>>();
        if !moved.is_empty() {
            for view in moved {
                self.invalidator.mark_view(view);
            }
            self.draw(cx).clear(cx);
        }
        self.reuse.told = Hears::default();
    }

    /// Keeps where an element of the view now drawn is.
    pub fn drawn_bounds(&self, bounds: Bounds<Pixels>) -> DrawnBounds {
        let laid = self.next_frame.dispatch_tree.laid_now();
        DrawnBounds {
            view: self.current_view(),
            bounds,
            offset: laid.map(LaidBox::offset).unwrap_or_default(),
            element: (laid.filter(|laid| laid.bounds == bounds)).map(|laid| laid.id),
            clip: self.clip_in_view(),
            clipped_in: self.reuse.clips.last().map(|around| around.view),
        }
    }

    /// How far from where it was drawn the frame drawn last had `view`.
    fn was_scrolled(&self, view: EntityId) -> Point<Pixels> {
        let scrolled = self.rendered_frame.dispatch_tree.scrolled(view);
        scrolled.unwrap_or_default()
    }

    /// An element of the view that is being prepainted does not move along with it.
    pub(crate) fn stays(&mut self) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.own.stays = true;
        }
    }
}

impl DrawnBounds {
    /// Where the element was as it was drawn.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Where the element stands in the frame drawn last, or in the one now drawn, once its view has
    /// come up in it.
    pub fn now(&self, window: &Window) -> Bounds<Pixels> {
        let has_it = |frame: &&Frame| frame.dispatch_tree.scrolled(self.view).is_some();
        let frames = [&window.next_frame, &window.rendered_frame];
        let frame = frames.into_iter().find(has_it);
        frame.map_or(self.bounds, |frame| self.in_frame(frame))
    }

    /// Where `frame` has the element.
    fn in_frame(&self, frame: &Frame) -> Bounds<Pixels> {
        let tree = &frame.dispatch_tree;
        let refitted = (self.element).and_then(|element| tree.refitted(self.view, element));
        refitted.unwrap_or_else(|| self.bounds + tree.scrolled(self.view).unwrap_or_default())
    }

    /// Where the frame drawn last had it, for what is drawn next by that.
    pub fn was(&self, window: &Window) -> Bounds<Pixels> {
        self.in_frame(&window.rendered_frame)
    }

    /// Where the layout had it in the frame drawn last, wherever the scrolls around it had taken it by
    /// then. Unlike [`Window::laid_at`] it asks nothing of the view it is in, which only moves along
    /// once the layout has that elsewhere.
    pub fn was_laid_at(&self, window: &Window) -> Point<Pixels> {
        let tree = &window.rendered_frame.dispatch_tree;
        let laid = (self.element).and_then(|element| tree.box_of(self.view, element));
        let laid = laid.map(|laid| laid.bounds.origin - laid.offset());
        window.pixel_snap_point(laid.unwrap_or(self.bounds.origin - self.offset))
    }

    /// Whether the frame drawn last has its view drawn again without the element.
    pub fn was_dropped(&self, window: &Window) -> bool {
        let tree = &window.rendered_frame.dispatch_tree;
        let has_its_view = tree.scrolled(self.view).is_some();
        let is_missing = |element| tree.box_of(self.view, element).is_none();
        has_its_view && self.element.is_some_and(is_missing)
    }

    /// How far from where it was drawn it stands there.
    pub fn scrolled(&self, window: &Window) -> Point<Pixels> {
        let scrolled = |frame: &Frame| frame.dispatch_tree.scrolled(self.view);
        let scrolled = scrolled(&window.next_frame).or_else(|| scrolled(&window.rendered_frame));
        scrolled.unwrap_or_default()
    }

    /// Whether the frame drawn last has any of it in sight, for what is drawn next by that.
    pub fn was_in_sight(&self, window: &Window) -> bool {
        let (here, clip) = self.stood(window);
        !clip.is_empty() && here.intersects(&clip)
    }

    /// All that clips it in the frame drawn last.
    pub fn was_clipped_by(&self, window: &Window) -> Bounds<Pixels> {
        self.stood(window).1
    }

    /// What of it the frame drawn last shows, where a scroll had it by then.
    pub fn was_shown(&self, window: &Window) -> Bounds<Pixels> {
        let (here, clip) = self.stood(window);
        here.intersect(&clip)
    }

    /// Where the frame drawn last had it, and all that clipped it there.
    fn stood(&self, window: &Window) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let views = &window.rendered_frame.dispatch_tree;
        let by = window.was_scrolled(self.view);
        let clip = self.clip.moved(by);
        let around = self.clipped_in.and_then(|view| views.clip(view));
        let clip = around.map_or(clip, |around| clip.intersect(&around.within));
        (self.was(window), clip.bounds)
    }
}

/// The records of a view, frame by frame.
impl Window {
    #[inline(never)]
    pub(crate) fn prepaint_inputs(
        &self,
        bounds: Bounds<Pixels>,
        stands: Option<&Stands>,
    ) -> Box<PrepaintInputs> {
        let laid_at = stands.and_then(|stands| stands.laid_at);
        Box::new(PrepaintInputs {
            at: bounds.origin,
            clip: self.clips_here(),
            laid: Laid {
                at: self.place_in_layout(bounds),
                into_pixel: laid_at.map_or_else(Point::default, LaidAt::into_pixel),
            },
            around: Surroundings {
                size: bounds.size,
                text_style: self.shared_text_style(),
                rem_size: self.rem_size(),
                pose: self.pose(),
            },
        })
    }

    /// Where the layout put an element that is being prepainted at `bounds`, wherever the scrolls
    /// around it have taken it since. The view it is in is drawn again once the layout has that
    /// elsewhere.
    pub fn laid_at(&self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        self.reuse.asks_place.set(true);
        self.place_in_layout(bounds)
    }

    fn place_in_layout(&self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        self.pixel_snap_point(bounds.origin - self.pixel_snap_point(self.element_offset()))
    }

    /// Tells the view now prepainted of an element in it whose edges the layout has at other than
    /// whole device pixels from its own.
    pub(super) fn takes_in_edges(&mut self, id: LayoutId) {
        let drawing = self.reuse.prepainting.last_mut();
        if let Some((drawing, laid)) = drawing.zip(self.layout_engine.as_ref()) {
            let between = laid.is_between_pixels(id, drawing.into_pixel);
            drawing.own.takes_in_between(between);
        }
    }

    /// Counts the box of an element or a hitbox in what the view it is in reaches, one with no area
    /// too: it can hear that it came in sight.
    pub(crate) fn reaches(&mut self, bounds: Bounds<Pixels>) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.own.takes_in(Reach::of(bounds));
        }
    }

    /// Counts what a view comes to in what the view around it does.
    fn takes_in(&mut self, inner: Reach) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            (drawing.inner.get_or_insert(inner)).takes_in(inner);
        }
    }

    /// Counts the box of a letter that is not painted, as it stands outside the content mask, in
    /// what the view it is in reaches.
    pub(crate) fn reaches_unpainted(&mut self, letter: Bounds<Pixels>) {
        let letter = letter.scale(self.scale_factor());
        let letter = (self.element_transformation()).transform_bounds(letter);
        let reach = &mut self.next_frame.scene.reach;
        *reach = reach.join(&letter);
    }

    pub(super) fn pose(&self) -> Pose {
        Pose {
            opacity: self.element_opacity,
            transformation: self.element_transformation(),
        }
    }

    /// Where the last frame holds what `view` drew, if it drew all of it in the view it is in now.
    pub(crate) fn last_drawing(
        &self,
        view: EntityId,
        prepainted: Option<Prepainted>,
        painted: Option<Painted>,
    ) -> Option<LastDrawing> {
        let (prepainted, painted) = prepainted.zip(painted)?;
        let window = Drawing::window();
        let around = self.reuse.prepainting.last().unwrap_or(&window);
        if self.reuse.again.contains(&view) {
            return None;
        }
        let (prepaint, paint, scrolled) = match (prepainted.within, around.of) {
            (Around::Deferred(last), Around::Deferred(_)) => {
                let (prepaint, paint) = self.deferred_began(last)?;
                (prepaint, paint, Point::default())
            }
            (within, of) if within == of => {
                let (prepaint, paint, scrolled) = around.last.as_ref()?;
                (prepaint, paint, *scrolled)
            }
            _ => return None,
        };
        let with_painted = |mut reach: Reach, painted: PaintReach| {
            if !painted.bounds.is_empty() {
                reach.bounds = reach.bounds.union(&painted.bounds);
            }
            reach
        };
        Some(LastDrawing {
            prepaint: prepainted.range.start.after(prepaint)..prepainted.range.end.after(prepaint),
            paint: painted.range.start.after(paint)..painted.range.end.after(paint),
            inputs: prepainted.inputs,
            reach: with_painted(prepainted.reach, painted.reach),
            own: with_painted(prepainted.own, painted.own),
            scrolled: prepainted.scrolled + scrolled,
            drawn_in: prepainted.drawn_in,
            holds: prepainted.holds,
            is_fitted: prepainted.is_fitted,
            taking: Taking::default(),
            inner: Vec::new(),
            painted,
        })
    }

    /// Where the last frame's records of a deferred element begin.
    pub(super) fn deferred_began(
        &self,
        id: DeferredId,
    ) -> Option<(&PrepaintStateIndex, &PaintIndex)> {
        let mut deferred = self.rendered_frame.deferred_draws.iter();
        let last = deferred.find(|deferred| deferred.id == id)?;
        Some((&last.prepaint_range.start, &last.paint_range.start))
    }

    /// Whether the last drawing of `view` stands where `inputs` have it, or what is its own of that,
    /// around the views in it. An element that was asked for another size since it was laid out in what
    /// was `kept` is drawn by what it answers then.
    pub(crate) fn can_replay(
        &mut self,
        view: EntityId,
        last: &mut LastDrawing,
        inputs: &PrepaintInputs,
        kept: Option<&KeptLayout>,
    ) -> bool {
        let layout = self.layout_engine.as_ref().zip(kept);
        if layout.is_some_and(|(layout, kept)| layout.asked_itself(kept)) {
            return false;
        }
        let is_asked_again = layout.is_some_and(|(layout, kept)| layout.asked_again(kept));
        let stood = last.stood();
        if !is_asked_again && self.can_take(last, inputs) {
            return true;
        }
        last.stands_again(stood);
        self.goes_around(view, last) && self.can_take(last, inputs)
    }

    fn can_take(&mut self, last: &mut LastDrawing, inputs: &PrepaintInputs) -> bool {
        if !self.fit(last, inputs) {
            return false;
        }
        let nodes = last.prepaint.start.a11y_nodes_index..last.prepaint.end.a11y_nodes_index;
        let is_in_its_groups = (last.painted.groups.iter()).all(|(group, hitbox)| {
            let mut groups = self.reuse.groups.iter().rev();
            groups.find(|(name, _)| name == group).map(|(_, id)| *id) == *hitbox
        });
        let stands = is_in_its_groups && last.stands_in(inputs);
        let moves = || {
            let moves_along = is_in_its_groups && self.moves_along(last, inputs);
            last.moves_to(inputs) && (moves_along || last.is_unseen(inputs))
        };
        let is_shown_through = || {
            let moves_along = is_in_its_groups && self.moves_along(last, inputs);
            let sight = self.sight_here(&inputs.around.pose);
            last.is_shown_through(inputs, &sight) && (moves_along || last.is_unseen(inputs))
        };
        (stands || moves() || is_shown_through())
            && !self.moves_at_pointer(last, inputs)
            && self.a11y.can_replay(nodes)
    }

    /// Takes a view's last drawing for this frame, which has it where `now` says.
    pub(crate) fn replay_prepaint(
        &mut self,
        view: EntityId,
        mut last: LastDrawing,
        now: &PrepaintInputs,
        cx: &mut App,
    ) -> (Prepainted, LastPaint) {
        let scrolled = now.at - last.inputs.at;
        let moved = last.moves_by(now);
        let start = self.prepaint_index();
        let (before, next) = (&mut self.rendered_frame, &mut self.next_frame);
        let kept = (&mut before.answers, &mut before.moves, &mut before.moved);
        keep_answers_of(view, kept, next);
        let clip = now.clip;
        let within = clip.within;
        self.next_frame.dispatch_tree.set_clip(clip);
        let taking = Taking {
            by: moved,
            ..mem::take(&mut last.taking)
        };
        let here = last.reach.bounds + scrolled;
        let PrepaintedAround {
            refitted,
            inner,
            holds,
            reach,
        } = match last.inner.is_empty() {
            true => PrepaintedAround {
                refitted: self.reuse_prepaint(last.prepaint.clone(), &taking, within),
                inner: Vec::new(),
                holds: mem::take(&mut last.holds),
                reach: last.reach,
            },
            false => self.prepaint_around(view, &mut last, &taking, now, cx),
        };
        // Each view it is taken around was prepainted where it is laid now.
        let was_told = !inner.is_empty();
        self.next_frame.dispatch_tree.set_scrolled(scrolled);
        self.next_frame.dispatch_tree.set_fitted(last.is_fitted);
        self.next_frame.moved.remove(&view);
        let stands = scrolled.is_zero() && !last.is_fitted;
        if !stands && here.intersects(&within.bounds) {
            let heard = (last.reach.bounds, last.painted.reach.hears);
            self.next_frame.moved.insert(view, heard);
        }
        let end = self.prepaint_index();
        self.reuse.replayed.push(view);
        self.takes_in(reach.before(-scrolled));
        let records = start..end;
        let mut inputs = last.inputs;
        inputs.clip = clip;
        let prepainted = Prepainted {
            scrolled,
            is_laid_elsewhere: !was_told && (last.is_fitted || inputs.laid != now.laid),
            is_fitted: last.is_fitted,
            is_cut_elsewhere: !last.drawn_in.stands_in(clip.own, scrolled),
            drawn_in: last.drawn_in,
            own: last.own,
            holds,
            ..self.prepainted(view, records, inputs, reach)
        };
        let paint = LastPaint {
            range: last.paint,
            painted: last.painted,
            moved,
            scrolled,
            grounds: refitted.grounds,
            is_fitted: last.is_fitted,
            inner,
        };
        (prepainted, paint)
    }

    pub(crate) fn begin_drawing(
        &mut self,
        view: EntityId,
        inputs: &PrepaintInputs,
        last: Option<&LastDrawing>,
    ) {
        let last = last.map(|last| {
            let (prepaint, paint) = (&last.prepaint.start, &last.paint.start);
            (prepaint.clone(), paint.clone(), last.scrolled)
        });
        let bounds = Bounds::new(inputs.at, inputs.around.size);
        let is_whole = match self.is_the_part(view) {
            true => self.reuse.part_is_whole,
            false => self.draws_whole(bounds, inputs),
        };
        let clip = inputs.clip;
        self.next_frame.dispatch_tree.set_clip(clip);
        self.begin(Around::View(view), last, Reach::of(bounds));
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.drawn_in = DrawnIn {
                clip: clip.own,
                is_whole,
            };
            drawing.into_pixel = inputs.laid.into_pixel;
        }
        self.enter_clip(view, clip.within, is_whole);
    }

    #[inline(never)]
    pub(crate) fn end_drawing(
        &mut self,
        view: EntityId,
        inputs: Box<PrepaintInputs>,
    ) -> Prepainted {
        self.leave_clip();
        self.takes_in_what_was_asked();
        let drawing = self.reuse.prepainting.pop();
        let drawing = drawing.expect("a view ends where it began");
        let reach = drawing.reach();
        let Drawing {
            start,
            own,
            drawn_in,
            holds,
            ..
        } = drawing;
        let end = self.prepaint_index();
        self.takes_in(reach);
        Prepainted {
            own,
            drawn_in,
            holds,
            ..self.prepainted(view, start..end, inputs, reach)
        }
    }

    pub(super) fn next_deferred_id(&mut self) -> DeferredId {
        self.reuse.next_deferred.0 += 1;
        self.reuse.next_deferred
    }

    pub(super) fn begin_deferred(&mut self, id: DeferredId) {
        self.begin(Around::Deferred(id), None, Reach::default());
    }

    /// The states of the views that lie right in the deferred element prepainted.
    pub(super) fn end_deferred(&mut self) -> Vec<Number> {
        self.takes_in_what_was_asked();
        let drawing = self.reuse.prepainting.pop();
        drawing
            .expect("a deferred element ends where it began")
            .holds
    }

    pub(super) fn begin_deferred_paint(&mut self) {
        let start = self.paint_index();
        self.reuse.painting.push(start);
    }

    pub(super) fn end_deferred_paint(&mut self) {
        self.reuse.painting.pop();
    }

    pub(super) fn begin(&mut self, of: Around, last: Option<LastBegan>, own: Reach) {
        self.takes_in_what_was_asked();
        let start = self.prepaint_index();
        let stood_in = StoodIn {
            groups: self.reuse.groups.len(),
            image_caches: self.image_cache_stack.len(),
            scrollers: self.scrollers.len(),
            provided: self.reuse.provided.len(),
        };
        self.reuse.prepainting.push(Drawing {
            of,
            last,
            start,
            own,
            inner: None,
            into_pixel: Point::default(),
            drawn_in: DrawnIn::default(),
            offset: self.element_offset(),
            stood_in,
            holds: Vec::new(),
        });
    }

    /// What the view now prepainted `at` its place, whose layout is `kept` if it keeps one, stands
    /// in. It lies where it lay when it is drawn alone, as it `stood`.
    #[inline(never)]
    pub(crate) fn stands(
        &self,
        at: Point<Pixels>,
        kept: Option<&KeptLayout>,
        stood: Option<Box<Stands>>,
    ) -> Box<Stands> {
        let window = Drawing::window();
        let around = self.reuse.prepainting.last().unwrap_or(&window);
        let StoodIn {
            groups,
            image_caches,
            scrollers,
            provided,
        } = around.stood_in;
        let laid_at = kept.and_then(|kept| self.layout_engine.as_ref()?.laid_at(kept));
        Box::new(Stands {
            offset: self.element_offset() - at,
            offset_within: self.element_offset() - around.offset,
            through: self.element_transform_stack.last().cloned(),
            laid_at: laid_at.or_else(|| stood?.laid_at),
            groups: self.reuse.groups[groups..].to_vec(),
            image_caches: self.image_cache_stack[image_caches..].to_vec(),
            scrollers: self.scrollers[scrollers..].to_vec(),
            node: self.a11y.innermost(),
            provided: self.reuse.provided[provided..].to_vec(),
        })
    }

    /// Whether the view drawn alone, whose layout is `kept` now, moves nothing around it and holds
    /// nothing that is drawn elsewhere. It then lies where it stands.
    pub(crate) fn fits_where_it_lay(
        &mut self,
        kept: &KeptLayout,
        stands: Option<&Stands>,
        cx: &mut App,
    ) -> bool {
        let mut layout_engine = self.layout_engine.take().unwrap();
        let moved = layout_engine.settle_around(kept, self, cx);
        if let Some(at) = stands.and_then(|stands| stands.laid_at) {
            layout_engine.lay_at(kept, at);
        }
        self.layout_engine = Some(layout_engine);
        if self.holds_all_it_draws() && moved.is_some() {
            self.reuse.unfit = Some(GaveUp::Moved);
        }
        self.reuse.moved = moved;
        self.reuse.unfit.is_none()
    }

    /// Has `root`, laid out by itself as the view that `stands` here came apart from the layout around
    /// it, lie where that has the view. What is in it is then where it is in place, by
    /// [`Self::laid_at`] too. False for a view no layout around it was asked the place of.
    pub(crate) fn lays_apart(&mut self, root: LayoutId, stands: Option<&Stands>) -> bool {
        let scale_factor = self.scale_factor();
        let at = stands.and_then(|stands| stands.laid_at);
        let Some((layout, at)) = self.layout_engine.as_mut().zip(at) else {
            return false;
        };
        layout.lay_apart_at(root, at, scale_factor);
        true
    }

    /// Whether nothing that was laid out of the view drawn alone is drawn elsewhere.
    pub(crate) fn holds_all_it_draws(&mut self) -> bool {
        let along = (self.reuse.alone)
            .and_then(|part| self.drawn_outside(part, self.next_frame.answers.borrow().values()));
        self.reuse.unfit = match along {
            _ if self.reuse.defers => Some(GaveUp::OfTheWindow),
            Some(_) => Some(GaveUp::DrawnIn),
            None => None,
        };
        self.reuse.along = along;
        self.reuse.unfit.is_none()
    }

    fn prepainted(
        &mut self,
        view: EntityId,
        range: Range<PrepaintStateIndex>,
        inputs: Box<PrepaintInputs>,
        reach: Reach,
    ) -> Prepainted {
        self.reuse.prepainted.push(view);
        let window = Drawing::window();
        let around = self.reuse.prepainting.last().unwrap_or(&window);
        Prepainted {
            within: around.of,
            range: range.start.since(&around.start)..range.end.since(&around.start),
            inputs,
            reach,
            own: reach,
            scrolled: Point::default(),
            is_laid_elsewhere: false,
            is_cut_elsewhere: false,
            is_fitted: false,
            drawn_in: DrawnIn::default(),
            holds: Vec::new(),
        }
    }

    #[inline(never)]
    pub(crate) fn begin_painting(
        &mut self,
        view: EntityId,
        is_whole: bool,
        cx: &mut App,
    ) -> PaintBegan {
        let within = self.clip();
        let drawn_in = DrawnIn {
            clip: self.clip_in_view(),
            is_whole,
        };
        if !self.is_the_part(view) {
            let clip = self.snapped_content_mask();
            self.next_frame.scene.begin_painting(Some(clip));
        }
        self.enter_clip(view, within, is_whole);
        let start = self.paint_index();
        self.reuse.painting.push(start.clone());
        PaintBegan {
            start,
            drawn_in,
            around: self.begin_paint_reach(),
            groups_read: GroupHitboxes::reads(cx),
        }
    }

    /// Begins to tell what one view comes to as it is painted.
    pub(super) fn begin_paint_reach(&mut self) -> PaintedAround {
        PaintedAround {
            reach: mem::take(&mut self.next_frame.scene.reach),
            asks_sight: self.reuse.asks_sight.take(),
            hears: self.reuse.hears.take(),
            inner: mem::take(&mut self.reuse.painted_in),
        }
    }

    /// What it came to itself, and what the views in it did.
    pub(super) fn end_paint_reach(&mut self, around: PaintedAround) -> (PaintReach, PaintReach) {
        let reach = mem::replace(&mut self.next_frame.scene.reach, around.reach);
        let scale_factor = self.scale_factor();
        let own = PaintReach {
            bounds: reach.map(|side| px(side.0 / scale_factor)),
            asks_sight: self.reuse.asks_sight.replace(around.asks_sight),
            hears: self.reuse.hears.replace(around.hears),
        };
        let inner = mem::replace(&mut self.reuse.painted_in, around.inner);
        (own, inner)
    }

    #[inline(never)]
    pub(crate) fn end_painting(
        &mut self,
        view: EntityId,
        began: PaintBegan,
        cx: &mut App,
    ) -> Painted {
        self.reuse.painting.pop();
        let end = self.paint_index();
        self.leave_clip();
        let placed = match self.is_the_part(view) {
            true => Placed::default(),
            false => self.next_frame.scene.end_painting(),
        };
        let (own, inner) = self.end_paint_reach(began.around);
        let mut reach = own;
        reach.takes_in(inner);
        self.reuse.painted_in.takes_in(reach);
        let (pose, scale_factor) = (self.pose(), self.scale_factor());
        Painted {
            range: self.in_painting(began.start..end),
            placed,
            pose,
            clip: self.clips_here(),
            drawn_in: began.drawn_in,
            through: self.element_transform_stack.last().cloned(),
            reach: reach.laid(&pose, scale_factor),
            own: own.laid(&pose, scale_factor),
            groups: GroupHitboxes::read_around(began.groups_read, cx),
        }
    }

    /// Paints `view` as it was painted last. An element that changes how all its children are
    /// painted, and did not do so at its prepaint, is only seen here.
    pub(crate) fn replay_paint(
        &mut self,
        view: EntityId,
        last: LastPaint,
        cx: &mut App,
    ) -> Painted {
        let LastPaint {
            range,
            mut painted,
            moved,
            scrolled,
            grounds,
            is_fitted,
            inner,
        } = last;
        debug_assert!(!self.is_the_part(view), "a part is drawn, never taken");
        let start = self.paint_index();
        let clip = Some(self.snapped_content_mask());
        let pose = self.pose();
        let by = self.snapped(scrolled);
        let way = match pose == painted.pose {
            true => None,
            false => Way::between(painted.pose.transformation, pose.transformation, by),
        };
        let placed = match way {
            Some(way) => painted.placed.taken_to(way, clip),
            None => painted.placed.scrolled_to(by, clip),
        };
        let is_whole = inner.is_empty();
        let inner = match is_whole {
            true => {
                self.reuse_paint(range, moved);
                PaintReach::default()
            }
            false => {
                let (inner, groups) = self.paint_around(view, &placed, range, moved, inner, cx);
                for (name, hitbox) in groups {
                    if !painted.groups.iter().any(|(known, _)| *known == name) {
                        painted.groups.push((name, hitbox));
                    }
                }
                inner
            }
        };
        let end = self.paint_index();
        let (drawn, scale_factor) = (painted.pose, self.scale_factor());
        let as_laid = |shown: Bounds<ScaledPixels>| {
            let shown = shown.map(|side| Pixels(side.0 / scale_factor));
            drawn.laid(shown, scale_factor)
        };
        if !grounds.is_empty() {
            let boxes = self.refit(grounds);
            match is_whole {
                true => placed.refit(&boxes),
                false => {
                    let shown = as_laid(placed.refit_its_own(&boxes));
                    painted.own.bounds = painted.own.bounds.join(&shown);
                }
            }
        }
        if !is_whole {
            painted.reach = painted.own;
            let inner = inner.laid(&pose, scale_factor);
            painted.reach.takes_in(inner.taken(-scrolled));
        } else if is_fitted {
            let shown = as_laid(placed.drawn_box());
            painted.reach.bounds = painted.reach.bounds.join(&shown);
            painted.own.bounds = painted.own.bounds.join(&shown);
        }
        self.next_frame.scene.place(placed.clone());
        let reach = painted.reach.taken(scrolled);
        (self.reuse.painted_in).takes_in(reach.shown(&pose, scale_factor));
        let clip = self.clips_here();
        let taken = if is_whole { painted.reach } else { painted.own };
        let is_cut_alike = match taken.asks_sight {
            true => clip == painted.clip,
            false => {
                let (drawn_in, reach) = (painted.drawn_in, taken.bounds);
                reach.is_empty()
                    || drawn_in.cuts_as(clip.own, &reach, scrolled)
                    || drawn_in.hides_as(clip.own, &reach.union(&(reach + scrolled)))
            }
        };
        let is_posed_alike = pose == painted.pose || {
            let is_resting = pose.transformation == TransformationMatrix::unit();
            let is_all_taken = way.is_some() && placed.is_all_transformed();
            is_all_taken && !is_resting && pose.opacity == painted.pose.opacity
        };
        if !is_posed_alike || !is_cut_alike {
            self.draw_again(view);
        }
        GroupHitboxes::read_again(&painted.groups, cx);
        Painted {
            range: self.in_painting(start..end),
            placed,
            clip,
            through: self.element_transform_stack.last().cloned(),
            ..painted
        }
    }

    /// What is painted over the boxes that are now where `grounds` says.
    fn refit(&self, grounds: FxHashMap<LayoutId, Bounds<Pixels>>) -> Refit {
        let now = grounds.into_iter().map(|(of, bounds)| {
            let (size, painted) = (bounds.size, self.snap_bounds(bounds));
            (of, NowAt { size, painted })
        });
        Refit {
            now: now.collect(),
            scale_factor: self.scale_factor,
        }
    }

    fn in_painting(&self, range: Range<PaintIndex>) -> Range<PaintIndex> {
        let start = self.reuse.painting.last().cloned().unwrap_or_default();
        range.start.since(&start)..range.end.since(&start)
    }
}

/// What clips a cached view from around it, kept apart from what is painted in it.
impl Window {
    /// What clips what is drawn now inside the view it is in.
    pub(super) fn clip_in_view(&self) -> ContentMask<Pixels> {
        let clip = self.content_mask_stack.last().copied();
        clip.unwrap_or_else(|| ContentMask {
            bounds: Bounds::new(Point::default(), self.viewport_size),
        })
    }

    /// All that clips what is drawn now.
    pub(super) fn clip(&self) -> ContentMask<Pixels> {
        let clip = self.clip_in_view();
        let around = self.reuse.clips.last();
        around.map_or(clip, |around| clip.intersect(&around.by))
    }

    fn clips_here(&self) -> Clip {
        Clip {
            own: self.clip_in_view(),
            within: self.clip(),
        }
    }

    /// What clips what is drawn now, for whoever goes by it past this drawing, wherever a scroll has
    /// taken the view by then. An edge of it may come to cut the view with no drawing.
    pub fn clipped_by(&self) -> Bounds<Pixels> {
        self.invalidator.debug_assert_paint_or_prepaint();
        self.clip().bounds
    }

    /// The box that everything which can come in sight of what is painted now lies in, for as long as
    /// this drawing stands. It reaches past the edges that cut the view now.
    pub fn paints_within(&self) -> Bounds<Pixels> {
        self.invalidator.debug_assert_paint_or_prepaint();
        self.clip_in_view().bounds
    }

    pub(super) fn goes_by_what_is_in_sight(&self) {
        self.reuse.asks_sight.set(true);
    }

    pub(super) fn takes_in_what_was_asked(&mut self) {
        let (sight, place) = (self.reuse.asks_sight.take(), self.reuse.asks_place.take());
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.own.asks_sight |= sight;
            drawing.own.asks_place |= place;
        }
    }

    /// What can be in sight of what is laid out here and painted as `pose` has it. What is painted
    /// through a transformation is cut where that shows it, and the clips that are kept as it is
    /// prepainted tell nothing of that.
    fn sight_here(&self, pose: &Pose) -> Bounds<Pixels> {
        let scale_factor = self.scale_factor();
        match self.element_transform_stack.last() {
            Some((_, screen)) => {
                let shown = screen.bounds.map(|side| px(side.0 / scale_factor));
                pose.laid(shown, scale_factor)
            }
            None => self.clip_in_view().bounds,
        }
    }

    /// Whether the view at `bounds` is drawn as if nothing clipped it. It fits in what does, and is
    /// no further from it than it is long, so what is painted out of sight is never more than twice
    /// what can be in it.
    fn draws_whole(&self, bounds: Bounds<Pixels>, inputs: &PrepaintInputs) -> bool {
        let pose = &inputs.around.pose;
        let clip = self.sight_here(pose);
        let fits = bounds.size.width <= clip.size.width && bounds.size.height <= clip.size.height;
        let near = Bounds {
            origin: clip.origin - Point::new(clip.size.width, clip.size.height),
            size: clip.size.map(|side| side * 3.),
        };
        let is_near = near.left() <= bounds.right()
            && bounds.left() <= near.right()
            && near.top() <= bounds.bottom()
            && bounds.top() <= near.bottom();
        fits && is_near && pose.transformation.upright_scale().is_some()
    }

    pub(super) fn enter_clip(
        &mut self,
        view: EntityId,
        within: ContentMask<Pixels>,
        is_whole: bool,
    ) {
        let clip = match is_whole {
            true => UNCLIPPED,
            false => self.clip_in_view(),
        };
        self.content_mask_stack.push(clip);
        let through = self.element_transform_stack.last().copied();
        let lifted = through.filter(|_| is_whole).map(|(transformation, _)| {
            let unclipped = UNCLIPPED.scale(self.scale_factor());
            (transformation, unclipped)
        });
        let is_lifted = lifted.is_some();
        self.element_transform_stack.extend(lifted);
        self.reuse.clips.push(ClippedView {
            view,
            by: within,
            is_lifted,
        });
    }

    pub(super) fn leave_clip(&mut self) {
        let left = self.reuse.clips.pop();
        if left.is_some_and(|left| left.is_lifted) {
            self.element_transform_stack.pop();
        }
        self.content_mask_stack.pop();
    }
}

/// The layout and the element states of a view.
impl Window {
    #[inline(never)]
    pub(crate) fn layout_inputs(&self) -> Box<LayoutInputs> {
        Box::new(LayoutInputs {
            text_style: self.shared_text_style(),
            rem_size: self.rem_size(),
        })
    }

    pub(crate) fn begin_view_layout(&mut self) -> LayingOut {
        self.layout_engine.as_mut().unwrap().begin_view()
    }

    pub(crate) fn end_view_layout(&mut self, began: LayingOut, root: LayoutId) -> Rc<KeptLayout> {
        self.layout_engine.as_mut().unwrap().end_view(began, root)
    }

    pub(crate) fn place_layout(&mut self, kept: &Rc<KeptLayout>) -> LayoutId {
        self.layout_engine.as_mut().unwrap().place(kept)
    }

    pub(crate) fn hands_a_layout_over(&self) -> bool {
        self.layout_engine.as_ref().unwrap().hands_a_layout_over()
    }

    pub(crate) fn begin_adoption(&mut self, kept: Rc<KeptLayout>) -> LayingOut {
        self.layout_engine.as_mut().unwrap().begin_adoption(kept)
    }

    pub(crate) fn begin_layout_again(&mut self, kept: Rc<KeptLayout>) -> LayingAgain {
        self.layout_engine.as_mut().unwrap().begin_again(kept)
    }

    pub(crate) fn end_layout_again(&mut self, began: LayingAgain, root: LayoutId, cx: &mut App) {
        let mut layout_engine = self.layout_engine.take().unwrap();
        layout_engine.end_again(began, root, self, cx);
        self.layout_engine = Some(layout_engine);
    }

    pub(crate) fn end_adoption(&mut self, began: LayingOut, root: LayoutId, cx: &mut App) -> bool {
        let mut layout_engine = self.layout_engine.take().unwrap();
        let same = layout_engine.end_adoption(began, root, self, cx);
        self.layout_engine = Some(layout_engine);
        same
    }

    /// The state of an element, looked at without its being drawn.
    pub(crate) fn element_state_mut<S: 'static>(&mut self, id: &GlobalElementId) -> Option<&mut S> {
        let key = (id.clone(), TypeId::of::<S>());
        let number = self.element_states.number(&key)?;
        self.element_state_at(number)
    }

    /// The state kept under `number`, looked at without its element's being drawn.
    pub(super) fn element_state_at<S: 'static>(&mut self, number: Number) -> Option<&mut S> {
        let state = self.element_states.get_mut(number)?.as_mut()?;
        state.inner.downcast_mut::<Option<S>>()?.as_mut()
    }

    pub(crate) fn begin_within(&mut self, last: Option<Box<LaidWithin>>) -> LayoutScopes {
        self.layout_engine.as_mut().unwrap().begin_within(last)
    }

    pub(crate) fn end_within(&mut self, around: LayoutScopes) -> Option<Box<LaidWithin>> {
        self.layout_engine.as_mut().unwrap().end_within(around)
    }

    /// What was laid out of `view` as a part that did not fit, while it would be laid out the same.
    pub(crate) fn laid_aside(
        &mut self,
        view: EntityId,
        id: &GlobalElementId,
        inputs: &LayoutInputs,
    ) -> Option<LaidOutView> {
        let aside = (self.reuse.laid_aside).take_if(|aside| aside.id == *id)?;
        let tree = &self.rendered_frame.dispatch_tree;
        let mut marked = self.invalidator.marked_views().into_iter();
        let changed = self.refreshing.is_some()
            || marked.any(|marked| marked == view || tree.is_within(marked, view));
        if changed || !aside.laid_out.is_laid_out_by(inputs) {
            return None;
        }
        let answers = self.next_frame.answers.get_mut();
        for (view, given) in aside.answers.into_inner() {
            answers.entry(view).or_default().extend(given);
        }
        self.next_frame.moves.extend(aside.moves);
        Some(aside.laid_out)
    }

    pub(crate) fn begin_layout_states(&self) -> usize {
        self.next_frame.accessed_element_states.len()
    }

    /// Takes the element states a view used at its layout out of the records, where they would stand
    /// outside the view's own and stay once it is drawn alone without them.
    pub(crate) fn end_layout_states(&mut self, began: usize) -> Vec<Number> {
        let records = &mut self.next_frame.accessed_element_states;
        let used = records[began..].to_vec();
        self.element_states.cut(records, began);
        used
    }

    /// Counts the element states a view used at its layout among its records, which hold only what
    /// comes at its prepaint.
    pub(crate) fn hold_element_states(&mut self, states: Vec<Number>) {
        self.element_states
            .record(&mut self.next_frame.accessed_element_states, &states);
    }
}

/// What an element gives to all that is drawn in it, and hands to what is drawn elsewhere.
impl Window {
    /// Has everything drawn in `f` find `value` by its type, up to where another is provided. A view
    /// in it that is drawn with nothing around it drawn finds what it was prepainted with, so what
    /// an element's children go by is provided, never kept beside the window for as long as they
    /// are drawn. What is deferred in `f` is drawn after it and finds nothing.
    pub fn provide<T: 'static, R>(&mut self, value: T, f: impl FnOnce(&mut Self) -> R) -> R {
        let around = self.reuse.provided.len();
        self.reuse.provided.push(Rc::new(value));
        let result = f(self);
        self.reuse.provided.truncate(around);
        result
    }

    /// What the nearest element around what is drawn now provides of this type.
    pub fn provided<T: 'static>(&self) -> Option<Rc<T>> {
        let mut provided = self.reuse.provided.iter().rev();
        provided.find_map(|value| value.clone().downcast().ok())
    }

    /// Some of what is drawn now is drawn by `view`, in a place of its own: the two are drawn in the
    /// same frame, whenever this one is, and once more when it hands nothing over any longer. Said
    /// as an element is laid out, it costs what is beside that element no last drawing.
    pub fn drawn_in(&self, view: EntityId) {
        self.answer(Answer::DrawnIn(view));
        self.reuse.draws_for.borrow_mut().insert(view);
    }

    /// The view drawn now has a scroller that keys move, a stop of the Tab key while none lies in it.
    pub(crate) fn goes_by_stops(&self) {
        self.answer(Answer::GoesByStops);
    }

    /// What asks to be seen in the scroller now drawn, which shows it.
    pub(crate) fn take_to_be_seen(&mut self) -> Option<Bounds<Pixels>> {
        self.answer(Answer::ShowsWhatKeysReach);
        self.to_be_seen.take()
    }
}

/// The groups elements are in, as their prepaint knows them.
impl Window {
    pub(crate) fn with_group<R>(
        &mut self,
        group: Option<(SharedString, HitboxId)>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let around = self.reuse.groups.len();
        self.reuse.groups.extend(group);
        let result = f(self);
        self.reuse.groups.truncate(around);
        result
    }
}

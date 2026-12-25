//! How a window reuses what a cached view drew in the last frame. A view's records lie at an offset
//! from those of the view around it, so they stay found when the outer view is taken whole; what the
//! reuse of a view turns out to have got wrong is drawn again before the frame is shown. The drawing
//! of a view that a scroll took elsewhere stands there, moved, as long as nothing tells it from one
//! drawn there: all of it is in sight or nothing is, and what goes by its place is drawn again.

use super::{
    AnyImageCache, ContentMask, Frame, HitTest, HitboxId, PaintIndex, Pixels, PrepaintStateIndex,
    Window, a11y::A11yMark, moves::NextMoves,
};
use crate::{
    App, Bounds, ElementId, EntityId, FocusId, GlobalElementId, GroupHitboxes, IsZero, LayoutId,
    Point, ScaledPixels, ScrollTargetId, SharedString, Size, TextStyle, TransformationMatrix, px,
    taffy::{KeptLayout, LaidAt, LayingOut},
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use std::{
    any::{Any, TypeId},
    cell::RefCell,
    ops::Range,
    rc::Rc,
};

/// What a view's layout depends on beside its own state.
#[derive(Clone, PartialEq)]
pub(crate) struct LayoutInputs {
    text_style: TextStyle,
    rem_size: Pixels,
}

/// What a view's drawing depends on beside its own state, as far as its prepaint can tell.
#[derive(Clone, PartialEq)]
pub(crate) struct PrepaintInputs {
    pub(super) at: Point<Pixels>,
    pub(super) around: Surroundings,
}

/// What a view takes from around it that no scroll of what it lies in changes.
#[derive(Clone, PartialEq)]
pub(super) struct Surroundings {
    laid_at: Point<Pixels>,
    pub(super) size: Size<Pixels>,
    pub(super) content_mask: ContentMask<Pixels>,
    pub(super) text_style: TextStyle,
    pub(super) rem_size: Pixels,
    pub(super) pose: Pose,
}

/// What everything painted now is painted through.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub(super) opacity: f32,
    transformation: TransformationMatrix,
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
    HoldsPointer(HitboxId),
    /// None that can change: some of the view is drawn by this one.
    DrawnIn(EntityId),
}

/// What a frame's views were answered.
pub(super) type Answers = RefCell<FxHashMap<EntityId, FxHashSet<Answer>>>;

/// The views in sight that a scroll took from where they were drawn, with the box each reaches there.
pub(super) type Moved = FxHashMap<EntityId, Bounds<Pixels>>;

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
}

/// What a view comes to as it is prepainted.
#[derive(Clone, Copy, Default)]
pub(super) struct Reach {
    /// The box around its own place and that of every element and hitbox in it, where it was drawn.
    bounds: Bounds<Pixels>,
    /// Something outside it goes by where it is drawn.
    on_each_scroll: bool,
    /// Something in it does not move along with it ([`Element::moves_along`]).
    stays: bool,
}

#[derive(Clone)]
pub(crate) struct Prepainted {
    pub(super) within: Around,
    pub(super) range: Range<PrepaintStateIndex>,
    pub(super) inputs: Box<PrepaintInputs>,
    pub(super) reach: Reach,
    pub(super) scrolled: Point<Pixels>,
}

#[derive(Clone)]
pub(crate) struct Painted {
    pub(super) range: Range<PaintIndex>,
    pub(super) pose: Pose,
    pub(super) content_mask: ContentMask<Pixels>,
    pub(super) through: Option<PaintedThrough>,
    /// The box around everything it painted, what was clipped away too.
    pub(super) reach: Bounds<Pixels>,
    /// The groups whose hover or press it painted by, and which was around it, if any.
    pub(super) groups: Vec<(SharedString, Option<HitboxId>)>,
}

/// What a view stands in beside its inputs: what it takes when it is drawn with nothing around it
/// drawn. The groups, image caches, scrollers and what is provided are those between it and the view
/// around it that keeps its drawing, whose own are its own to keep.
pub(crate) struct Stands {
    /// The offset it was last given, where a scroll had it since it was drawn too.
    pub(super) offset: Point<Pixels>,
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
    prepaint: Range<PrepaintStateIndex>,
    paint: Range<PaintIndex>,
    painted: Painted,
    inputs: Box<PrepaintInputs>,
    reach: Reach,
    /// How far from where it was drawn the last frame had it.
    scrolled: Point<Pixels>,
}

/// What a view that stands painted in the last frame, and how far from there this one has it.
pub struct LastPaint {
    range: Range<PaintIndex>,
    painted: Painted,
    moved: Point<Pixels>,
}

/// Where a view's records began in the last frame, and how far that frame had it from where it was
/// drawn.
type LastBegan = (PrepaintStateIndex, PaintIndex, Point<Pixels>);

pub(super) struct Drawing {
    of: Around,
    /// Set when its records in the last frame can be counted on.
    last: Option<LastBegan>,
    pub(super) start: PrepaintStateIndex,
    pub(super) reach: Reach,
    stood_in: StoodIn,
}

pub(crate) struct PaintBegan {
    start: PaintIndex,
    reach_around: Bounds<ScaledPixels>,
    groups_read: usize,
}

pub(crate) struct LayoutStates {
    from: usize,
    inner: usize,
}

pub(crate) struct RollBack {
    prepainted: usize,
    replayed: usize,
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
    /// The views whose hitboxes of the last frame were taken in this draw.
    pub(super) replayed: Vec<(EntityId, Range<usize>)>,
    pub(super) first_hitbox: HitboxId,
    /// The groups the elements now being prepainted are in, innermost last.
    pub(super) groups: Vec<(SharedString, HitboxId)>,
    /// What the elements now being prepainted are given, innermost last.
    pub(super) provided: Vec<Rc<dyn Any>>,
    /// The views whose last drawing cannot be taken, nor that of any view in them.
    pub(super) again: FxHashSet<EntityId>,
    pub(super) redraw: bool,
    /// Whether each view in sight is drawn where it stands in this draw.
    in_place: bool,
    in_place_while: Vec<Rc<dyn Fn(&App) -> bool>>,
    /// What the last whole draw read in no view that keeps its drawing.
    pub(super) read_unkept: FxHashSet<EntityId>,
    /// The views the next draw is for.
    pub(super) marked: Vec<EntityId>,
    /// The view now drawn with nothing around it drawn.
    pub(super) alone: Option<EntityId>,
    /// The layout nodes around the part drawn alone that no longer lie as they were drawn, where it
    /// does not fit where it stood.
    pub(super) moved: Option<Vec<LayoutId>>,
    /// The view that draws some of the last part drawn.
    pub(super) along: Option<EntityId>,
    /// The focus that had asked to be seen before the part now drawn.
    pub(super) seen_focus: u64,
    marks_seen: usize,
    /// The element states used at the layout of the views in the one now laid out.
    pub(super) laid_out: Vec<Range<usize>>,
}

impl Drawing {
    fn window() -> Self {
        Self {
            of: Around::Window,
            last: Some(Default::default()),
            start: PrepaintStateIndex::default(),
            reach: Reach::default(),
            stood_in: StoodIn::default(),
        }
    }
}

impl Reach {
    pub(super) fn of(bounds: Bounds<Pixels>) -> Self {
        Self {
            bounds,
            ..Self::default()
        }
    }

    pub(super) fn takes_in(&mut self, inner: Self) {
        self.bounds = self.bounds.union(&inner.bounds);
        self.on_each_scroll |= inner.on_each_scroll;
        self.stays |= inner.stays;
    }
}

impl PrepaintStateIndex {
    /// Where this is once what was `was` long before it is `is` long.
    pub(super) fn resized(&self, was: &Self, is: &Self) -> Self {
        self.after(is).since(was)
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
            scene_index: self.scene_index - start.scene_index,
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
            scene_index: self.scene_index + start.scene_index,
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

impl LastDrawing {
    /// Whether a scroll alone took the view from where it was drawn to where `now` has it, and
    /// nothing outside it goes by its place: what it deferred, which is drawn over all that clips
    /// the view, the platform, which asks the input handler it registered where its words are, or
    /// what `Window::draw_on_each_scroll` was called for.
    fn scrolls_to(&self, now: &PrepaintInputs) -> bool {
        let deferred = |index: &PrepaintStateIndex| index.deferred_draws_index;
        let typed_into = |index: &PaintIndex| index.input_handlers_index;
        !self.reach.on_each_scroll
            && deferred(&self.prepaint.start) == deferred(&self.prepaint.end)
            && typed_into(&self.paint.start) == typed_into(&self.paint.end)
            && now.around.pose.transformation == TransformationMatrix::unit()
            && self.inputs.around == now.around
    }

    /// The boxes it reaches where it was drawn, where the last frame had it and where `now` has it.
    fn reaches(&self, now: &PrepaintInputs) -> [Bounds<Pixels>; 3] {
        let reach = self.reach.bounds;
        let scrolled = now.at - self.inputs.at;
        [reach, reach + self.scrolled, reach + scrolled]
    }

    /// Whether nothing of it is in sight where it was drawn, where `now` has it or in between. Every
    /// place its records tell then stays one that nobody sees or points at, on the side of the view
    /// it left by.
    fn is_unseen(&self, now: &PrepaintInputs) -> bool {
        let [drawn, _, here] = self.reaches(now);
        let passed = drawn.union(&here);
        !passed.intersects(&now.around.content_mask.bounds)
    }

    /// Whether all of it is in sight, along each way it was scrolled, where the last frame had it and
    /// where `now` has it. What clips it from outside then took nothing from what it painted, and
    /// takes nothing here.
    fn is_whole_in_sight(&self, now: &PrepaintInputs) -> bool {
        let scrolled = now.at - self.inputs.at;
        let mask = now.around.content_mask.bounds;
        let [_, last, here] = self.reaches(now);
        [last, here].iter().all(|reach| {
            let across = mask.left() <= reach.left() && reach.right() <= mask.right();
            let down = mask.top() <= reach.top() && reach.bottom() <= mask.bottom();
            (across || scrolled.x.is_zero()) && (down || scrolled.y.is_zero())
        })
    }

    fn asks_for_a_tooltip(&self) -> bool {
        self.prepaint.start.tooltips_index != self.prepaint.end.tooltips_index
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
        self.refreshing || self.dirty_views.contains(&view) || self.reuse.again.contains(&view)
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
        self.next_frame.dispatch_tree.set_kept(id.clone());
    }

    pub(super) fn begin_reuse(&mut self, cx: &App) {
        self.mark_answered_otherwise(cx);
        self.reuse.prepainted.clear();
        self.reuse.replayed.clear();
        self.reuse.laid_out.clear();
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
        let now = self.next_frame.hit_test(self.mouse_position);
        let moved = self.hover_moved(&now);
        self.mouse_hit_test = now;
        self.draw_hovered_again(&moved);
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

    /// Has each view whose last drawing was taken, with one of `moved` in it, drawn again.
    pub(super) fn draw_hovered_again(&mut self, moved: &[HitboxId]) {
        let painted_by = |hitbox: &HitboxId| {
            let place =
                (self.next_frame.hitboxes.iter()).position(|placed| placed.id == *hitbox)?;
            let mut replayed = self.reuse.replayed.iter();
            replayed.find_map(|(view, hitboxes)| hitboxes.contains(&place).then_some(*view))
        };
        for view in moved.iter().filter_map(painted_by).collect::<Vec<_>>() {
            self.draw_again(view);
        }
    }

    pub(super) fn begin_transaction(&self) -> RollBack {
        RollBack {
            prepainted: self.reuse.prepainted.len(),
            replayed: self.reuse.replayed.len(),
            a11y: self.a11y.nodes.mark(),
        }
    }

    /// Takes back what was prepainted since `began`. The views in it moved their records out of the
    /// last frame, or wrote down places in this one, so none of them has a last drawing any more.
    pub(super) fn roll_back(&mut self, began: RollBack) {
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

    fn mark_answered_otherwise(&mut self, cx: &App) {
        let answers = std::mem::take(self.rendered_frame.answers.get_mut());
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
            Answer::HoldsPointer(hitbox) => self.captured_hitbox == Some(hitbox),
            Answer::DrawnIn(_) => true,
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
    /// Whether `last` may be taken where a scroll has it `now`, in sight, with nothing to tell it
    /// from a view drawn there. What it hears a pointer by tells places as they were, so it is drawn
    /// where the pointer comes to either of them, and none moves while something goes by the places
    /// of any of them ([`Window::draw_in_place_while`]).
    fn moves_along(&self, last: &LastDrawing, now: &PrepaintInputs) -> bool {
        let [drawn, _, here] = last.reaches(now);
        !self.reuse.in_place
            && !last.reach.stays
            && !last.asks_for_a_tooltip()
            && last.is_whole_in_sight(now)
            && !drawn.contains(&self.mouse_position)
            && !here.contains(&self.mouse_position)
    }

    /// Has each view in sight drawn where it stands for as long as `lasts` says, where something goes
    /// by the places of many views, as a drag does, which gpui knows of itself.
    pub fn draw_in_place_while(&mut self, lasts: impl Fn(&App) -> bool + 'static) {
        self.reuse.in_place_while.push(Rc::new(lasts));
    }

    fn draws_in_place(&self, cx: &App) -> bool {
        let lasts = |lasts: &Rc<dyn Fn(&App) -> bool>| lasts(cx);
        cx.has_active_drag()
            || self.captured_hitbox.is_some()
            || self.reuse.in_place_while.iter().any(lasts)
    }

    /// Draws where it stands what the pointer comes to of the views that a scroll took from where
    /// they were drawn, and all of them once something goes by their places, before any hears of it.
    pub(super) fn draw_moved_at_pointer(&mut self, cx: &mut App) {
        if self.rendered_frame.moved.is_empty() || !self.invalidator.not_drawing() {
            return;
        }
        let (at, all) = (self.mouse_position, self.draws_in_place(cx));
        let tree = &self.rendered_frame.dispatch_tree;
        let comes_to = |(view, drawn): &(&EntityId, &Bounds<Pixels>)| {
            let here = **drawn + tree.scrolled(**view).unwrap_or_default();
            all || drawn.contains(&at) || here.contains(&at)
        };
        let moved = (self.rendered_frame.moved.iter())
            .filter(comes_to)
            .map(|(view, _)| *view)
            .collect::<Vec<_>>();
        if moved.is_empty() {
            return;
        }
        for view in moved {
            self.invalidator.mark_view(view);
        }
        self.draw(cx).clear(cx);
    }

    /// Keeps where an element of the view now drawn is.
    pub fn drawn_bounds(&self, bounds: Bounds<Pixels>) -> DrawnBounds {
        let view = self.current_view();
        DrawnBounds { view, bounds }
    }

    /// How far from where it was drawn the frame drawn last had `view`, for what goes by where that
    /// frame had something as the next one is drawn.
    pub fn was_scrolled(&self, view: EntityId) -> Point<Pixels> {
        let scrolled = self.rendered_frame.dispatch_tree.scrolled(view);
        scrolled.unwrap_or_default()
    }

    /// Something outside the view that is being prepainted goes by where it is drawn, so it is drawn
    /// wherever a scroll takes it, also where nothing of it can be seen.
    pub fn draw_on_each_scroll(&mut self) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.reach.on_each_scroll = true;
        }
    }

    /// An element of the view that is being prepainted does not move along with it.
    pub(crate) fn stays(&mut self) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.reach.stays = true;
        }
    }
}

impl DrawnBounds {
    /// Where the element stands in the frame drawn last, or in the one now drawn, once its view has
    /// come up in it.
    pub fn now(&self, window: &Window) -> Bounds<Pixels> {
        self.bounds + self.scrolled(window)
    }

    /// How far from where it was drawn it stands there.
    pub fn scrolled(&self, window: &Window) -> Point<Pixels> {
        let scrolled = |frame: &Frame| frame.dispatch_tree.scrolled(self.view);
        let scrolled = scrolled(&window.next_frame).or_else(|| scrolled(&window.rendered_frame));
        scrolled.unwrap_or_default()
    }
}

/// The records of a view, frame by frame.
impl Window {
    #[inline(never)]
    pub(crate) fn prepaint_inputs(&self, bounds: Bounds<Pixels>) -> Box<PrepaintInputs> {
        Box::new(PrepaintInputs {
            at: bounds.origin,
            around: Surroundings {
                laid_at: self.laid_at(bounds),
                size: bounds.size,
                content_mask: self.content_mask(),
                text_style: self.text_style(),
                rem_size: self.rem_size(),
                pose: self.pose(),
            },
        })
    }

    /// Where the layout put an element that is being prepainted at `bounds`, wherever the scrolls
    /// around it have taken it since.
    pub fn laid_at(&self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        self.pixel_snap_point(bounds.origin - self.pixel_snap_point(self.element_offset()))
    }

    /// Counts the box of an element or a hitbox in what the view it is in reaches, one with no area
    /// too: it can hear that it came in sight.
    pub(crate) fn reaches(&mut self, bounds: Bounds<Pixels>) {
        self.takes_in(Reach::of(bounds));
    }

    fn takes_in(&mut self, inner: Reach) {
        if let Some(drawing) = self.reuse.prepainting.last_mut() {
            drawing.reach.takes_in(inner);
        }
    }

    /// Counts the box of a letter that is not painted, as it stands outside the content mask, in
    /// what the view it is in reaches.
    pub(crate) fn reaches_unpainted(&mut self, letter: Bounds<Pixels>) {
        let letter = letter.scale(self.scale_factor());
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
        let mut reach = prepainted.reach;
        if !painted.reach.is_empty() {
            reach.bounds = reach.bounds.union(&painted.reach);
        }
        Some(LastDrawing {
            prepaint: prepainted.range.start.after(prepaint)..prepainted.range.end.after(prepaint),
            paint: painted.range.start.after(paint)..painted.range.end.after(paint),
            inputs: prepainted.inputs,
            reach,
            scrolled: prepainted.scrolled + scrolled,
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

    pub(crate) fn can_replay(&self, last: &LastDrawing, inputs: &PrepaintInputs) -> bool {
        let nodes = last.prepaint.start.a11y_nodes_index..last.prepaint.end.a11y_nodes_index;
        let is_in_its_groups = (last.painted.groups.iter()).all(|(group, hitbox)| {
            let mut groups = self.reuse.groups.iter().rev();
            groups.find(|(name, _)| name == group).map(|(_, id)| *id) == *hitbox
        });
        let stands = is_in_its_groups && *last.inputs == *inputs;
        let scrolls = || {
            let moves_along = is_in_its_groups && self.moves_along(last, inputs);
            last.scrolls_to(inputs) && (moves_along || last.is_unseen(inputs))
        };
        (stands || scrolls()) && self.a11y.can_replay(nodes)
    }

    /// Takes a view's last drawing for this frame, which has it where `now` says.
    pub(crate) fn replay_prepaint(
        &mut self,
        view: EntityId,
        last: LastDrawing,
        now: &PrepaintInputs,
    ) -> (Prepainted, LastPaint) {
        let scrolled = now.at - last.inputs.at;
        let moved = scrolled - last.scrolled;
        let start = self.prepaint_index();
        let (before, next) = (&mut self.rendered_frame, &mut self.next_frame);
        let kept = (&mut before.answers, &mut before.moves, &mut before.moved);
        keep_answers_of(view, kept, next);
        let here = last.reach.bounds + scrolled;
        let clip = &now.around.content_mask.bounds;
        let is_in_sight = here.intersects(clip);
        self.reuse_prepaint(last.prepaint, moved, is_in_sight.then_some(clip));
        self.next_frame.dispatch_tree.set_scrolled(scrolled);
        self.next_frame.moved.remove(&view);
        if !scrolled.is_zero() && is_in_sight {
            self.next_frame.moved.insert(view, last.reach.bounds);
        }
        let end = self.prepaint_index();
        self.replayed(view, &start, &end);
        self.takes_in(Reach {
            bounds: here,
            ..last.reach
        });
        let prepainted = self.prepainted(view, start..end, last.inputs, last.reach, scrolled);
        let paint = LastPaint {
            range: last.paint,
            painted: last.painted,
            moved,
        };
        (prepainted, paint)
    }

    pub(super) fn replayed(
        &mut self,
        view: EntityId,
        start: &PrepaintStateIndex,
        end: &PrepaintStateIndex,
    ) {
        let hitboxes = start.hitboxes_index..end.hitboxes_index;
        self.reuse.replayed.push((view, hitboxes));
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
        let reach = Reach::of(Bounds::new(inputs.at, inputs.around.size));
        self.begin(Around::View(view), last, reach);
    }

    #[inline(never)]
    pub(crate) fn end_drawing(
        &mut self,
        view: EntityId,
        inputs: Box<PrepaintInputs>,
    ) -> Prepainted {
        let drawing = self.reuse.prepainting.pop();
        let Drawing { start, reach, .. } = drawing.expect("a view ends where it began");
        let end = self.prepaint_index();
        self.takes_in(reach);
        self.prepainted(view, start..end, inputs, reach, Point::default())
    }

    pub(super) fn next_deferred_id(&mut self) -> DeferredId {
        self.reuse.next_deferred.0 += 1;
        self.reuse.next_deferred
    }

    pub(super) fn begin_deferred(&mut self, id: DeferredId) {
        self.begin(Around::Deferred(id), None, Reach::default());
    }

    pub(super) fn end_deferred(&mut self) {
        self.reuse.prepainting.pop();
    }

    pub(super) fn begin_deferred_paint(&mut self) {
        let start = self.paint_index();
        self.reuse.painting.push(start);
    }

    pub(super) fn end_deferred_paint(&mut self) {
        self.reuse.painting.pop();
    }

    pub(super) fn begin(&mut self, of: Around, last: Option<LastBegan>, reach: Reach) {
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
            reach,
            stood_in,
        });
    }

    /// What the view now prepainted, whose layout is `kept` if it keeps one, stands in. It lies
    /// where it lay when it is drawn alone, as it `stood`.
    #[inline(never)]
    pub(crate) fn stands(
        &self,
        kept: Option<&KeptLayout>,
        stood: Option<Box<Stands>>,
    ) -> Box<Stands> {
        let window = Drawing::window();
        let StoodIn {
            groups,
            image_caches,
            scrollers,
            provided,
        } = (self.reuse.prepainting.last().unwrap_or(&window)).stood_in;
        let laid_at = kept.and_then(|kept| self.layout_engine.as_ref()?.laid_at(kept));
        Box::new(Stands {
            offset: self.element_offset(),
            through: self.element_transform_stack.last().cloned(),
            laid_at: laid_at.or_else(|| stood?.laid_at),
            groups: self.reuse.groups[groups..].to_vec(),
            image_caches: self.image_cache_stack[image_caches..].to_vec(),
            scrollers: self.scrollers[scrollers..].to_vec(),
            node: self.a11y.innermost(),
            provided: self.reuse.provided[provided..].to_vec(),
        })
    }

    /// Whether the view drawn alone, whose layout is `kept` now, moves nothing around it. It then
    /// lies where it stands.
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
        self.reuse.moved = moved;
        self.reuse.moved.is_none()
    }

    fn prepainted(
        &mut self,
        view: EntityId,
        range: Range<PrepaintStateIndex>,
        inputs: Box<PrepaintInputs>,
        reach: Reach,
        scrolled: Point<Pixels>,
    ) -> Prepainted {
        self.reuse.prepainted.push(view);
        let window = Drawing::window();
        let around = self.reuse.prepainting.last().unwrap_or(&window);
        Prepainted {
            within: around.of,
            range: range.start.since(&around.start)..range.end.since(&around.start),
            inputs,
            reach,
            scrolled,
        }
    }

    #[inline(never)]
    pub(crate) fn begin_painting(&mut self, cx: &mut App) -> PaintBegan {
        let start = self.paint_index();
        self.reuse.painting.push(start.clone());
        PaintBegan {
            start,
            reach_around: std::mem::take(&mut self.next_frame.scene.reach),
            groups_read: GroupHitboxes::reads(cx),
        }
    }

    #[inline(never)]
    pub(crate) fn end_painting(&mut self, began: PaintBegan, cx: &mut App) -> Painted {
        self.reuse.painting.pop();
        let end = self.paint_index();
        let reach = &mut self.next_frame.scene.reach;
        let own = std::mem::replace(reach, reach.join(&began.reach_around));
        let scale_factor = self.scale_factor();
        Painted {
            range: self.in_painting(began.start..end),
            pose: self.pose(),
            content_mask: self.content_mask(),
            through: self.element_transform_stack.last().cloned(),
            reach: own.map(|side| px(side.0 / scale_factor)),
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
            painted,
            moved,
        } = last;
        let operations = range.end.scene_index - range.start.scene_index;
        let start = self.paint_index();
        self.reuse_paint(range, moved);
        let end = self.paint_index();
        let (pose, content_mask) = (self.pose(), self.content_mask());
        if (pose, content_mask) != (painted.pose, painted.content_mask)
            || end.scene_index - start.scene_index != operations
        {
            self.draw_again(view);
        }
        GroupHitboxes::read_again(&painted.groups, cx);
        Painted {
            range: self.in_painting(start..end),
            pose,
            content_mask,
            through: self.element_transform_stack.last().cloned(),
            ..painted
        }
    }

    fn in_painting(&self, range: Range<PaintIndex>) -> Range<PaintIndex> {
        let start = self.reuse.painting.last().cloned().unwrap_or_default();
        range.start.since(&start)..range.end.since(&start)
    }
}

/// The layout and the element states of a view.
impl Window {
    #[inline(never)]
    pub(crate) fn layout_inputs(&self) -> Box<LayoutInputs> {
        Box::new(LayoutInputs {
            text_style: self.text_style(),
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

    pub(crate) fn asked_again(&self, kept: &KeptLayout) -> bool {
        self.layout_engine.as_ref().unwrap().asked_again(kept)
    }

    pub(crate) fn begin_adoption(&mut self, kept: Rc<KeptLayout>, changed: bool) -> LayingOut {
        (self.layout_engine.as_mut().unwrap()).begin_adoption(kept, changed)
    }

    pub(crate) fn begin_layout_again(&mut self, kept: Rc<KeptLayout>) -> LayingOut {
        self.layout_engine.as_mut().unwrap().begin_again(kept)
    }

    pub(crate) fn end_layout_again(
        &mut self,
        began: LayingOut,
        root: LayoutId,
        cx: &mut App,
    ) -> Rc<KeptLayout> {
        let mut layout_engine = self.layout_engine.take().unwrap();
        let kept = layout_engine.end_again(began, root, self, cx);
        self.layout_engine = Some(layout_engine);
        kept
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
        let state = match self.next_frame.element_states.get_mut(&key) {
            Some(state) => state,
            None => self.rendered_frame.element_states.get_mut(&key)?,
        };
        state.inner.downcast_mut::<Option<S>>()?.as_mut()
    }

    pub(crate) fn begin_layout_states(&self) -> LayoutStates {
        LayoutStates {
            from: self.next_frame.accessed_element_states.len(),
            inner: self.reuse.laid_out.len(),
        }
    }

    /// The element states a view used at its layout, but for those of the cached views in it, which
    /// answer for their own.
    pub(crate) fn end_layout_states(&mut self, began: LayoutStates) -> Vec<Range<usize>> {
        let end = self.next_frame.accessed_element_states.len();
        let mut own = Vec::new();
        let mut from = began.from;
        for inner in self.reuse.laid_out.drain(began.inner..) {
            own.push(from..inner.start);
            from = inner.end;
        }
        own.push(from..end);
        own.retain(|states| !states.is_empty());
        self.reuse.laid_out.push(began.from..end);
        own
    }

    /// Counts the element states a view used at its layout among its records, which hold only what
    /// comes at its prepaint.
    pub(crate) fn hold_element_states(&mut self, states: Vec<Range<usize>>) {
        for states in states {
            self.next_frame
                .accessed_element_states
                .extend_from_within(states);
        }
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
    /// same frame, whenever this one is, and once more when it hands nothing over any longer.
    pub fn drawn_in(&self, view: EntityId) {
        self.answer(Answer::DrawnIn(view));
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

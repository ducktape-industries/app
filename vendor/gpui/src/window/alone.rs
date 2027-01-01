//! A part of the window drawn with nothing around it drawn. A view that keeps its drawing is such a
//! part: when something in it changed it renders, is laid out and is painted into a frame of its own,
//! which takes the place of what it drew last in the frame that stands, and only its box is shown
//! again. What does not fit where the part stood is for the view around it that holds all it moved, and
//! in the end the window, which is always drawn right. That one takes the part as it was laid out.

use super::{
    DrawPhase, GaveUp, HitTest, PaintIndex, PrepaintStateIndex, Whole, Window,
    reads::Reads,
    reuse::{Answer, Around, ClippedView, LaidAside, Painted, Prepainted, Reach},
};
use crate::{
    AnyView, App, Bounds, EntityId, GlobalElementId, GroupHitboxes, IsZero, LayoutId, Pixels,
    Point, ScaledPixels, Size, add_apart,
    key_dispatch::{Clip, GraftedNodes},
    numbered::Number,
    scene::Placed,
    text_system::Graft,
    view::{PrepaintedView, ViewElementState, paint_view, prepaint_again},
};
use gpui_util::collections::FxHashSet;
use std::{any::TypeId, mem, ops::Range};

/// What the window has other than when it was last shown.
#[derive(Debug)]
pub(super) enum Changed {
    Parts(Vec<Bounds<ScaledPixels>>),
    /// All of it, or what only the whole window can show.
    Whole,
}

impl Default for Changed {
    fn default() -> Self {
        Self::Parts(Vec::new())
    }
}

impl Changed {
    pub(super) fn add(&mut self, part: Option<Bounds<ScaledPixels>>) {
        match (self, part) {
            (Self::Parts(parts), Some(part)) if !part.is_empty() => parts.push(part),
            (Self::Parts(_) | Self::Whole, Some(_)) => {}
            (changed, None) => *changed = Self::Whole,
        }
    }

    /// The boxes to show in a window of `size`, in whole pixels, none over another, with one to
    /// spare for what is smoothed at their edges. None where it is all of the window.
    pub(super) fn boxes(self, size: Size<ScaledPixels>) -> Option<Vec<Bounds<ScaledPixels>>> {
        let Self::Parts(parts) = self else {
            return None;
        };
        let window = Bounds::new(Point::default(), size);
        let mut boxes: Vec<Bounds<ScaledPixels>> = Vec::new();
        for part in parts {
            let from = part.origin.map(|at| ScaledPixels(at.0.floor() - 1.));
            let to = part.bottom_right().map(|at| ScaledPixels(at.0.ceil() + 1.));
            add_apart(
                &mut boxes,
                Bounds::from_corners(from, to).intersect(&window),
            );
        }
        (!boxes.contains(&window)).then_some(boxes)
    }
}

/// What the whole window was drawn by, beside what each view answers for. A part is drawn alone only
/// into a window drawn by the same.
pub(super) struct DrawnBy {
    /// The keys going elsewhere, and what they come to asking to be shown.
    focus: u64,
    is_active: bool,
    is_read_aloud: bool,
    fonts: usize,
    viewport_size: Size<Pixels>,
    rem_size: Pixels,
    scale_factor: f32,
}

impl DrawnBy {
    fn unlike(&self, now: &Self) -> Option<Whole> {
        let Self {
            focus,
            is_active,
            is_read_aloud,
            fonts,
            viewport_size,
            rem_size,
            scale_factor,
        } = self;
        let is_as_large = *viewport_size == now.viewport_size
            && *rem_size == now.rem_size
            && *scale_factor == now.scale_factor;
        let stands = [
            (*focus == now.focus, Whole::Focus),
            (*is_active == now.is_active, Whole::Active),
            (*is_read_aloud == now.is_read_aloud, Whole::ReadAloud),
            (*fonts == now.fonts, Whole::Fonts),
            (is_as_large, Whole::Size),
        ];
        let moved = stands.into_iter().find(|(stands, _)| !stands);
        moved.map(|(_, what)| what)
    }
}

/// What a part is drawn by: where its records are in the last frame, and what it lies in.
struct Place {
    view: AnyView,
    id: GlobalElementId,
    /// The views around it that keep their drawing, the nearest first.
    around: Vec<Outer>,
    /// What the outermost of them lies in.
    root: Around,
    /// Where the records of what it lies in begin.
    began: (PrepaintStateIndex, PaintIndex),
    prepaint: Range<PrepaintStateIndex>,
    paint: Range<PaintIndex>,
    prepainted: Prepainted,
    painted: Painted,
    /// What clips what it paints.
    clip: Clip,
    /// What it read as it was drawn last.
    reads: Option<Reads>,
    /// How far what is around it was taken, and it along, since it was drawn.
    taken: Point<Pixels>,
}

/// A view around a part that keeps its drawing.
struct Outer {
    view: EntityId,
    id: GlobalElementId,
    /// The nodes a reader is told of in it, by their places in the last frame.
    nodes: Range<usize>,
    /// How far from where it was drawn the last frame had it.
    taken: Point<Pixels>,
    /// What it painted, where the last frame holds it.
    placed: Placed,
}

/// What came of drawing a part alone.
enum DrawnAlone {
    Drawn {
        /// The views with something in them that the pointer comes to or leaves by the part.
        pointed: Vec<EntityId>,
    },
    /// Something it took from the last frame was wrong, and is now known.
    Again,
    /// It does not fit where it stood.
    Outgrew,
    /// It drew what only the window holds.
    OfTheWindow,
}

/// The views the pointer came to or left as parts were drawn. Each stands painted by the hit test
/// before that.
#[derive(Default)]
struct Pointed {
    waiting: FxHashSet<EntityId>,
    drawn: FxHashSet<EntityId>,
}

/// How long the records of a part were, and are.
struct Resized {
    prepaint: (PrepaintStateIndex, PrepaintStateIndex),
    paint: (PaintIndex, PaintIndex),
}

impl Resized {
    fn is_as_it_was(&self) -> bool {
        self.prepaint.0 == self.prepaint.1 && self.paint.0 == self.paint.1
    }

    fn prepaint(&self, at: &mut PrepaintStateIndex) {
        let (was, is) = &self.prepaint;
        *at = at.resized(was, is);
    }

    fn paint(&self, at: &mut PaintIndex) {
        let (was, is) = &self.paint;
        *at = at.resized(was, is);
    }

    /// Moves records whose places count from where the paint of the window begins, which is where
    /// all that was prepainted ends.
    fn after_prepaint(&self, range: &mut Range<PaintIndex>) {
        let (was, is) = &self.prepaint;
        range.start = range.start.after_prepaint(was, is);
        range.end = range.end.after_prepaint(was, is);
    }
}

/// Where the records of what `state` is of begin, in what it lies in.
fn started(state: &mut ViewElementState) -> Option<(usize, usize)> {
    let (prepainted, painted) = state.prepainted.as_ref().zip(state.painted.as_ref())?;
    Some((
        prepainted.range.start.accessed_element_states_index,
        painted.range.start.accessed_element_states_index,
    ))
}

impl Place {
    fn bounds(&self) -> Bounds<Pixels> {
        let at = self.prepainted.inputs.at + self.prepainted.scrolled + self.taken;
        Bounds::new(at, self.prepainted.inputs.around.size)
    }

    fn holds_only_its_own(&self) -> bool {
        let Range { start, end } = &self.prepaint;
        start.deferred_draws_index == end.deferred_draws_index
            && start.tooltips_index == end.tooltips_index
    }
}

impl Window {
    pub(super) fn draws_by(&self) -> DrawnBy {
        DrawnBy {
            focus: self.focus_generation,
            is_active: self.active.get(),
            is_read_aloud: self.a11y.is_active(),
            fonts: self.text_system.font_generation(),
            viewport_size: self.viewport_size,
            rem_size: self.rem_size,
            scale_factor: self.scale_factor,
        }
    }

    fn drawn_otherwise(&self) -> Option<Whole> {
        #[cfg(any(feature = "inspector", debug_assertions))]
        if self.inspector.is_some() {
            return Some(Whole::Overlaid);
        }
        #[cfg(feature = "profiler")]
        if self.debug_frame_overlay.mode() != crate::DebugFrameOverlayMode::Hidden {
            return Some(Whole::Overlaid);
        }
        if self.refreshing.is_some() {
            return self.refreshing;
        }
        match &self.drawn_by {
            None => Some(Whole::First),
            Some(drawn_by) => drawn_by.unlike(&self.draws_by()),
        }
    }

    /// Whether no font came since the last frame was drawn, by which every line in it was laid out.
    fn has_the_fonts_drawn_by(&self) -> bool {
        let fonts = self.drawn_by.as_ref().map(|drawn_by| drawn_by.fonts);
        fonts == Some(self.text_system.font_generation())
    }

    pub(super) fn draw_parts(&mut self, marked: Vec<EntityId>, cx: &mut App) -> Result<(), Whole> {
        if let Some(why) = self.drawn_otherwise() {
            return Err(why);
        }
        if marked.is_empty() {
            return Err(Whole::Unmarked);
        }
        let mut parts: Vec<EntityId> = Vec::new();
        for view in marked {
            let tree = &self.rendered_frame.dispatch_tree;
            match tree.kept_around(view) {
                Some(part) => self.add_part(&mut parts, part),
                None if tree.draws(view) || self.is_read_unkept(view) => {
                    return Err(Whole::Unkept);
                }
                None => {}
            }
        }
        let wrong_before = self.reuse.again.clone();
        let mut drawn = FxHashSet::default();
        let mut pointed = Pointed::default();
        while let Some(part) = self.next_part(&mut parts, &mut pointed)? {
            match self.draw_part(part, cx) {
                DrawnAlone::Drawn { pointed: by_part } => {
                    drawn.insert(part);
                    self.reuse.laid_aside = None;
                    self.stands_as_drawn(part, &wrong_before);
                    for view in by_part {
                        self.mark_view_dirty(view);
                        pointed.waiting.insert(view);
                    }
                    if !self.add_marked_since(&mut parts, &drawn) {
                        return Err(Whole::Unkept);
                    }
                }
                DrawnAlone::Again => parts.push(part),
                DrawnAlone::OfTheWindow | DrawnAlone::Outgrew if !self.has_the_fonts_drawn_by() => {
                    self.reuse.laid_aside = None;
                    return Err(Whole::Fonts);
                }
                DrawnAlone::OfTheWindow => return Err(Whole::OfTheWindow),
                DrawnAlone::Outgrew => {
                    let around = self.holds_what_moved(part);
                    self.add_part(&mut parts, around.ok_or(Whole::Outgrew)?);
                }
            }
        }
        self.reuse.again.clear();
        self.layout_engine.as_mut().unwrap().end_parts();
        Ok(())
    }

    /// The nearest view around `part` that keeps its drawing and has all in it that `part` moved, or
    /// that is drawn along with it.
    fn holds_what_moved(&mut self, part: EntityId) -> Option<EntityId> {
        let moved = self.reuse.moved.take().unwrap_or_default();
        let along = self.reuse.along.take();
        let mut around = self.rendered_frame.dispatch_tree.kept_outside(part)?;
        loop {
            let id = self.rendered_frame.dispatch_tree.kept_as(around)?;
            let root = self.kept_view(&id)?.layout_root();
            let tree = &self.rendered_frame.dispatch_tree;
            let holds_along =
                along.is_none_or(|view| view == around || tree.is_within(view, around));
            if holds_along && !root.is_some_and(|root| moved.contains(&root)) {
                return Some(around);
            }
            around = tree.kept_outside(around)?;
        }
    }

    /// Adds the parts that hold what was marked as others were drawn, as a view the window comes to
    /// after it was marked is drawn as it is by then. One that was drawn already waits for the next
    /// frame, and so does what no view draws. False where a view was marked that lies in no part, as
    /// only the whole window draws that one.
    fn add_marked_since(&mut self, parts: &mut Vec<EntityId>, drawn: &FxHashSet<EntityId>) -> bool {
        let mut waiting = self.invalidator.take_views();
        let mut in_parts = true;
        waiting.retain(|view| {
            let tree = &self.rendered_frame.dispatch_tree;
            let Some(part) = tree.kept_around(*view) else {
                in_parts &= !tree.draws(*view);
                return true;
            };
            if drawn.contains(&part) {
                return true;
            }
            self.mark_view_dirty(*view);
            self.add_part(parts, part);
            false
        });
        self.invalidator.replace_views(waiting);
        in_parts
    }

    /// `part` was just drawn as it is now, so what is drawn around it later in this draw takes it as
    /// it stands. The views found wrong before the parts were drawn are still drawn anew each time,
    /// by which the passes of a draw end ([`Self::redraws`]).
    fn stands_as_drawn(&mut self, part: EntityId, wrong_before: &FxHashSet<EntityId>) {
        (self.reuse.again).retain(|view| wrong_before.contains(view));
        let tree = &self.rendered_frame.dispatch_tree;
        (self.dirty_views).retain(|view| *view != part && !tree.is_within(*view, part));
    }

    /// The next part to draw. Those that hold what the pointer came to or left are the last, as a hover
    /// goes by the hit test of the frame shown, which stands once nothing else is left to draw; what
    /// was drawn since the pointer came or left is not drawn for it again. It ends: a view that the
    /// pointer comes to or leaves once more, by how it was drawn for that, has the window drawn.
    fn next_part(
        &self,
        parts: &mut Vec<EntityId>,
        pointed: &mut Pointed,
    ) -> Result<Option<EntityId>, Whole> {
        if parts.is_empty() {
            let stale = |view: &EntityId| self.dirty_views.contains(view);
            for view in pointed.waiting.drain().filter(stale) {
                if !pointed.drawn.insert(view) {
                    return Err(Whole::Pointed);
                }
                let part = self.rendered_frame.dispatch_tree.kept_around(view);
                self.add_part(parts, part.ok_or(Whole::Unkept)?);
            }
        }
        Ok(parts.pop())
    }

    /// Adds a part to those to draw, but for what lies in another.
    fn add_part(&self, parts: &mut Vec<EntityId>, part: EntityId) {
        let tree = &self.rendered_frame.dispatch_tree;
        let held = (parts.iter()).any(|other| *other == part || tree.is_within(part, *other));
        if !held {
            parts.retain(|other| !tree.is_within(*other, part));
            parts.push(part);
        }
    }

    fn is_all_of_the_one_around(&mut self, view: EntityId, place: &Place) -> bool {
        let tree = &self.rendered_frame.dispatch_tree;
        let around = tree.kept_outside(view).and_then(|view| tree.kept_as(view));
        let mut root_of = |id: &GlobalElementId| self.kept_view(id)?.layout_root();
        let root = root_of(&place.id);
        root.is_some() && root == around.and_then(|id| root_of(&id))
    }

    fn draw_part(&mut self, view: EntityId, cx: &mut App) -> DrawnAlone {
        self.reuse.moved = None;
        self.reuse.along = None;
        self.reuse.defers = false;
        self.reuse.unfit = None;
        let Some(place) = self.place_of(view) else {
            return DrawnAlone::Outgrew;
        };
        if !place.holds_only_its_own() {
            return DrawnAlone::OfTheWindow;
        }
        self.reuse.along = self.drawn_outside_before(&place);
        if self.reuse.along.is_some() {
            return DrawnAlone::Outgrew;
        }
        let has_come_apart =
            (self.kept_view(&place.id)).is_some_and(|state| state.has_come_apart());
        if has_come_apart {
            return DrawnAlone::Outgrew;
        }
        if self.is_all_of_the_one_around(view, &place) {
            return DrawnAlone::Outgrew;
        }
        let nodes = place.prepaint.start.a11y_nodes_index..place.prepaint.end.a11y_nodes_index;
        let around = (self.kept_view(&place.id))
            .and_then(|state| state.stands.as_ref())
            .and_then(|stands| stands.node);
        if !self.a11y.begin_part(nodes, around) {
            return DrawnAlone::Outgrew;
        }
        self.reuse.first_hitbox = self.next_hitbox_id;
        self.reuse.alone = Some(view);
        self.reuse.prepainted.clear();
        self.reuse.replayed.clear();
        self.reuse.seen_focus = self.seen_focus;
        self.requested_autoscroll = None;
        self.to_be_seen = None;

        self.tries.begin(self.views_drawn);
        self.invalidator.set_phase(DrawPhase::Prepaint);
        let node = self.next_frame.dispatch_tree.push_node();
        self.step_into(&place);
        let states = self.begin_layout_states();
        let mut prepainted =
            prepaint_again(place.view.clone(), &place.id, place.bounds(), self, cx);
        self.next_frame.dispatch_tree.pop_node();
        let around = self.reuse.prepainting.pop();
        let around = around.expect("a part is prepainted in what it lies in");
        if let Some(why) = self.reuse.unfit {
            self.lay_aside(&place.id, prepainted, states);
            return self.take_back(place, why);
        }

        let is_of_the_window = !self.next_frame.deferred_draws.is_empty()
            || !self.next_frame.tooltip_requests.is_empty();
        if is_of_the_window {
            return self.take_back(place, GaveUp::OfTheWindow);
        }
        let answers = self.next_frame.answers.borrow();
        let along = self.drawn_outside(view, answers.values());
        drop(answers);
        self.reuse.along = along;
        if let Some(why) = self.gave_up_prepainting(&place) {
            return self.take_back(place, why);
        }
        let (hit_test, pointed) = self.hit_test_around(&place);
        let hovered_before = mem::replace(&mut self.mouse_hit_test, hit_test);

        self.invalidator.set_phase(DrawPhase::Paint);
        self.next_frame.dispatch_tree.set_active_node(node);
        let paint_start = self.paint_index();
        self.reuse.painting.push(paint_start.clone());
        self.paint_part(&place, &mut prepainted, cx);
        self.reuse.painting.pop();
        self.step_out();
        let has_other_fonts = !self.has_the_fonts_drawn_by();
        let stops = place.paint.start.tab_handle_index..place.paint.end.tab_handle_index;
        let held_a_stop = self.rendered_frame.tab_stops.holds_a_stop_in(stops);
        let painted = paint_start.tab_handle_index;
        let holds_a_stop = self.next_frame.tab_stops.holds_a_stop_since(painted);
        if held_a_stop != holds_a_stop {
            self.reuse.along = self.nearest_around(view, Answer::GoesByStops);
        }
        let why = if has_other_fonts {
            Some(GaveUp::Fonts)
        } else if self.reuse.along.is_some() {
            Some(GaveUp::Stops)
        } else {
            self.reuse.redraw.then_some(GaveUp::Stale)
        };
        if let Some(why) = why {
            self.mouse_hit_test = hovered_before;
            return self.take_back(place, why);
        }
        self.reuse.alone = None;
        self.next_frame.tell_hovers();
        let reach = around.reach();
        self.graft(place, around.start, paint_start, reach, cx);
        DrawnAlone::Drawn { pointed }
    }

    /// Why the part cannot stand where it stood, now that it is prepainted, and what it is drawn
    /// along with (`ViewReuse::along`): whoever goes by something in the part said so as it was drawn.
    fn gave_up_prepainting(&mut self, place: &Place) -> Option<GaveUp> {
        if self.reuse.along.is_some() {
            return Some(GaveUp::DrawnIn);
        }
        let scrolls = self.requested_autoscroll.is_some();
        let is_seen = self.to_be_seen.is_some();
        for (asks, of, why) in [
            (scrolls, Answer::TakesScrolls, GaveUp::Scrolls),
            (is_seen, Answer::ShowsWhatKeysReach, GaveUp::Seen),
        ] {
            let around = asks.then(|| self.nearest_around(place.view.entity_id(), of));
            self.reuse.along = around.flatten();
            if self.reuse.along.is_some() {
                return Some(why);
            }
        }
        let reached = self.a11y.reached_by_part();
        if !reached.is_empty() {
            let holds = |outer: &&Outer| {
                let mut reached = reached.iter();
                reached.all(|at| at.is_some_and(|at| outer.nodes.contains(&at)))
            };
            self.reuse.along = place.around.iter().find(holds).map(|outer| outer.view);
            return Some(match self.reuse.along {
                Some(_) => GaveUp::ReadAloud,
                None => GaveUp::OfTheWindow,
            });
        }
        self.reuse.redraw.then_some(GaveUp::Stale)
    }

    /// The nearest view around `part` that was given `answer` as it was drawn.
    fn nearest_around(&self, part: EntityId, answer: Answer) -> Option<EntityId> {
        let (tree, answers) = (
            &self.rendered_frame.dispatch_tree,
            self.rendered_frame.answers.borrow(),
        );
        (answers.iter())
            .filter(|(_, answers)| answers.contains(&answer))
            .map(|(view, _)| *view)
            .filter(|view| tree.is_within(part, *view))
            .reduce(|one, other| match tree.is_within(one, other) {
                true => one,
                false => other,
            })
    }

    /// The view that draws some of the part as it was drawn last, where that one is not in the part.
    fn drawn_outside_before(&self, place: &Place) -> Option<EntityId> {
        let Range { start, end } = &place.prepaint;
        let nodes = start.dispatch_tree_index..end.dispatch_tree_index;
        let answers = self.rendered_frame.answers.borrow();
        let views = self.rendered_frame.dispatch_tree.views_in(nodes);
        let views = views.chain([place.view.entity_id()]);
        self.drawn_outside(
            place.view.entity_id(),
            views.filter_map(|view| answers.get(&view)),
        )
    }

    /// The view among those that `answers` name that draws some of the part and is not in it.
    pub(super) fn drawn_outside<'a>(
        &self,
        part: EntityId,
        answers: impl Iterator<Item = &'a FxHashSet<Answer>>,
    ) -> Option<EntityId> {
        let tree = &self.rendered_frame.dispatch_tree;
        answers.flatten().find_map(|answer| match answer {
            Answer::DrawnIn(view) if *view != part && !tree.is_within(*view, part) => Some(*view),
            _ => None,
        })
    }

    /// Where `view` stands in the last frame, if what took it from where it was drawn has all it is
    /// drawn by where it is now. The layout has nothing in a view that it took along where it was
    /// drawn, and what lies in one taken into another clip is cut by the one that was. That view is
    /// drawn in its stead then, and knows its place again.
    fn place_of(&mut self, view: EntityId) -> Option<Place> {
        let id = self.rendered_frame.dispatch_tree.kept_as(view)?;
        let clipped_now = self.rendered_frame.dispatch_tree.clip(view);
        let state = self.kept_view(&id)?;
        let view = state.view()?;
        let prepainted = state.prepainted.clone()?;
        let painted = state.painted.clone()?;
        if painted.placed.is_through_another() {
            return None;
        }
        let reads = state.reads.clone();

        let mut within = prepainted.within;
        let mut around = Vec::new();
        let mut records = Vec::new();
        while let Around::View(outer) = within {
            let id = self.rendered_frame.dispatch_tree.kept_as(outer)?;
            let state = self.kept_view(&id)?;
            let (prepainted, painted) = (state.prepainted.as_ref()?, state.painted.as_ref()?);
            let is_elsewhere = prepainted.is_laid_elsewhere || prepainted.is_cut_elsewhere;
            if is_elsewhere || painted.placed.is_through_another() {
                return None;
            }
            let taken = prepainted.scrolled;
            let placed = painted.placed.clone();
            within = prepainted.within;
            records.push((prepainted.range.clone(), painted.range.start.clone()));
            around.push(Outer {
                view: outer,
                id,
                nodes: 0..0,
                taken,
                placed,
            });
        }
        let from = match within {
            Around::Deferred(id) => {
                let (prepaint, paint) = self.deferred_began(id)?;
                (prepaint.clone(), paint.clone())
            }
            Around::Window | Around::View(_) => Default::default(),
        };
        let mut began = from;
        let mut taken = Point::default();
        for (outer, (prepaint, paint)) in around.iter_mut().zip(records).rev() {
            taken += outer.taken;
            outer.taken = taken;
            let end = prepaint.end.after(&began.0);
            began = (prepaint.start.after(&began.0), paint.after(&began.1));
            outer.nodes = began.0.a11y_nodes_index..end.a11y_nodes_index;
        }
        let (prepaint, paint) = began;
        let moves_with_its_clip =
            painted.clip == prepainted.inputs.clip && painted.through.is_none();
        let clip = match moves_with_its_clip {
            true => clipped_now?,
            false => Some(painted.clip).filter(|_| taken.is_zero())?,
        };
        Some(Place {
            view,
            id,
            around,
            root: within,
            prepaint: prepainted.range.start.after(&prepaint)
                ..prepainted.range.end.after(&prepaint),
            paint: painted.range.start.after(&paint)..painted.range.end.after(&paint),
            began: (prepaint, paint),
            prepainted,
            painted,
            clip,
            reads,
            taken,
        })
    }

    fn is_read_unkept(&self, entity: EntityId) -> bool {
        (self.reuse.read_unkept.as_ref()).is_some_and(|reads| reads.holds(entity))
    }

    pub(super) fn kept_view_at(&mut self, number: Number) -> Option<&mut ViewElementState> {
        self.element_state_at::<Box<ViewElementState>>(number)
            .map(|state| &mut **state)
    }

    pub(super) fn kept_view(&mut self, id: &GlobalElementId) -> Option<&mut ViewElementState> {
        self.element_state_mut::<Box<ViewElementState>>(id)
            .map(|state| &mut **state)
    }

    /// Has the window stand where the part is prepainted, as if what is around it were drawn.
    fn step_into(&mut self, place: &Place) {
        self.element_id_stack.go_to(&place.id);
        for outer in place.around.iter().rev() {
            self.rendered_entity_stack.push(outer.view);
            self.step_where(&outer.id);
        }
        let (prepaint, paint) = place.began.clone();
        let last = Some((prepaint, paint, place.taken));
        let reach = Reach::of(place.bounds());
        self.begin(place.prepainted.within, last, reach);
        self.step_where(&place.id);

        let view = place.view.entity_id();
        self.reuse.part_is_whole = place.prepainted.is_drawn_whole();
        if let Some(clip) = self.rendered_frame.dispatch_tree.clip(view) {
            let by = clip.within;
            self.content_mask_stack.push(clip.own);
            self.reuse.clips.push(ClippedView {
                view,
                by,
                is_lifted: false,
            });
        }
        let inputs = &place.prepainted.inputs.around;
        self.text_style_stack.push(inputs.text_style.clone());
        self.rem_size_override_stack.push(inputs.rem_size);
        self.element_opacity = inputs.pose.opacity;
        let stands = self
            .kept_view(&place.id)
            .and_then(|state| state.stands.as_ref());
        let (offset, through) = stands
            .map(|stands| {
                let offset = stands.offset + place.bounds().origin;
                ((offset, offset - stands.offset_within), stands.through)
            })
            .unzip();
        if let Some(((offset, around), drawing)) = offset.zip(self.reuse.prepainting.last_mut()) {
            drawing.offset = around;
            self.element_offset_stack.push(offset);
        }
        self.element_transform_stack.extend(through.flatten());
    }

    /// Takes on what lies between a view and the one around it that keeps its drawing.
    pub(super) fn step_where(&mut self, id: &GlobalElementId) {
        let stands = self.kept_view(id).and_then(|state| state.stands.as_ref());
        let Some(stands) = stands else {
            return;
        };
        let groups = stands.groups.clone();
        let image_caches = stands.image_caches.clone();
        let scrollers = stands.scrollers.clone();
        let provided = stands.provided.clone();
        self.reuse.groups.extend(groups);
        self.image_cache_stack.extend(image_caches);
        self.scrollers.extend(scrollers);
        self.reuse.provided.extend(provided);
    }

    fn paint_part(&mut self, place: &Place, prepainted: &mut PrepaintedView, cx: &mut App) {
        let painted = &place.painted;
        let view = place.view.entity_id();
        let by = place.clip.within;
        self.content_mask_stack.clear();
        self.content_mask_stack.push(place.clip.own);
        self.reuse.clips.clear();
        self.reuse.clips.push(ClippedView {
            view,
            by,
            is_lifted: false,
        });
        self.element_opacity = painted.pose.opacity;
        self.element_transform_stack.clear();
        self.element_transform_stack.extend(painted.through);
        let groups = self.reuse.groups.clone();
        for (name, hitbox) in &groups {
            GroupHitboxes::push(name.clone(), *hitbox, cx);
        }
        paint_view(view, Some(&place.id), prepainted, self, cx);
        for (name, _) in &groups {
            GroupHitboxes::pop(name, cx);
        }
    }

    fn step_out(&mut self) {
        self.element_id_stack.clear();
        self.rendered_entity_stack.clear();
        self.text_style_stack.clear();
        self.rem_size_override_stack.clear();
        self.content_mask_stack.clear();
        self.reuse.clips.clear();
        self.element_offset_stack.clear();
        self.element_transform_stack.clear();
        self.element_opacity = 1.;
        self.reuse.groups.clear();
        self.reuse.provided.clear();
        self.image_cache_stack.clear();
        self.scrollers.clear();
    }

    /// Holds what was laid out of the part, which does not fit, for what is drawn in its stead. Nothing
    /// in it was prepainted, so its last drawing and those of the views in it can still be taken.
    fn lay_aside(&mut self, id: &GlobalElementId, part: PrepaintedView, states: usize) {
        self.reuse.prepainted.clear();
        let element_states = self.end_layout_states(states);
        let PrepaintedView::Drawn(element) = part else {
            return;
        };
        let state = self.kept_view(id);
        let laid_out = state.and_then(|state| state.laid_out(element, element_states));
        self.reuse.laid_aside = laid_out.map(|laid_out| LaidAside {
            id: id.clone(),
            laid_out,
            answers: mem::take(&mut self.next_frame.answers),
            moves: mem::take(&mut self.next_frame.moves),
        });
    }

    /// Leaves the last frame as it was. The views in the part moved their records out of it, or
    /// wrote down places in the frame that is given up, so none of them has a last drawing.
    fn take_back(&mut self, place: Place, why: GaveUp) -> DrawnAlone {
        self.tries.give_up(why, self.views_drawn);
        self.step_out();
        self.reuse.alone = None;
        self.reuse.redraw = false;
        self.seen_focus = self.reuse.seen_focus;
        self.reuse.painting.clear();
        self.reuse.replayed.clear();
        let prepainted = mem::take(&mut self.reuse.prepainted);
        self.reuse.again.extend(prepainted);

        let (last, next) = (&mut self.rendered_frame, &mut self.next_frame);
        last.take_answers(&mut next.answers);
        last.moves.extend(next.moves.drain());
        last.moved.extend(next.moved.drain());
        next.clear(&mut self.element_states);
        self.text_system.take_back_layouts();
        self.a11y.take_back_part();
        self.layout_engine.as_mut().unwrap().give_up_part();
        if let Some(state) = self.kept_view(&place.id) {
            state.prepainted = Some(place.prepainted);
            state.painted = Some(place.painted);
            state.reads = place.reads;
        }
        match why {
            GaveUp::Stale => DrawnAlone::Again,
            GaveUp::OfTheWindow => DrawnAlone::OfTheWindow,
            _ => DrawnAlone::Outgrew,
        }
    }

    /// The hit test with the part where the last one of it was, and the views painted by the test
    /// before that would look otherwise by it, outside the part or in a view of it whose last drawing
    /// was taken. What the window draws in no view that keeps its drawing is painted by it as well,
    /// and the view it is drawn in says so.
    fn hit_test_around(&self, place: &Place) -> (HitTest, Vec<EntityId>) {
        let was = place.prepaint.start.hitboxes_index..place.prepaint.end.hitboxes_index;
        let before = &self.rendered_frame.hitboxes[..was.start];
        let after = &self.rendered_frame.hitboxes[was.end..];
        let hitboxes = before.iter().chain(&self.next_frame.hitboxes).chain(after);
        let hit_test = HitTest::of(hitboxes, self.mouse_position, self.captured_hitbox);
        let moved = self.hover_moved(&hit_test);
        let tree = &self.rendered_frame.dispatch_tree;
        let part = place.view.entity_id();
        let mut pointed = self.rendered_frame.painted_by(&moved);
        pointed.retain(|view| *view != part && !tree.is_within(*view, part));
        pointed.extend(self.taken_painted_by(&moved));
        (hit_test, pointed)
    }

    /// Puts the part in the last frame, in the place of what it was drawn as there.
    fn graft(
        &mut self,
        place: Place,
        began: PrepaintStateIndex,
        paint_began: PaintIndex,
        reach: Reach,
        cx: &mut App,
    ) {
        let Some(state) = self.kept_view(&place.id) else {
            return;
        };
        let root = state.layout_root();
        let (Some(prepainted), Some(painted)) = (&mut state.prepainted, &mut state.painted) else {
            return;
        };
        let prepaint = prepainted.range.start.after(&began)..prepainted.range.end.after(&began);
        let paint = painted.range.start.after(&paint_began)..painted.range.end.after(&paint_began);
        let resized = Resized {
            prepaint: (
                place.prepaint.end.since(&place.prepaint.start),
                prepaint.end.since(&prepaint.start),
            ),
            paint: (
                place.paint.end.since(&place.paint.start),
                paint.end.since(&paint.start),
            ),
        };
        prepainted.scrolled -= place.taken;
        prepainted.range = place.prepainted.range.clone();
        resized.prepaint(&mut prepainted.range.end);
        painted.range = place.painted.range.clone();
        painted.placed = place.painted.placed.clone();
        resized.paint(&mut painted.range.end);

        let nodes = self.graft_records(&place, root, prepaint, paint);
        if !resized.is_as_it_was() {
            self.make_room(&place, &resized, &nodes);
        }
        self.tell_around(&place, reach);
        if let Some(update) = self.a11y.graft(&self.rendered_frame.hitboxes) {
            self.platform_window.a11y_tree_update(update);
        }
        self.layout_engine.as_mut().unwrap().end_part();
        GroupHitboxes::forget_reads(cx);
        self.next_frame.clear(&mut self.element_states);
        self.forget_what_left();
    }

    /// A view the part holds no longer has no last drawing: its records went with the part's own. What
    /// is drawn after the part may have it again, in the same draw and with the state it had.
    fn forget_what_left(&mut self) {
        for number in self.element_states.unnamed() {
            if let Some(left) = self.kept_view_at(number) {
                left.prepainted = None;
                left.painted = None;
            }
        }
    }

    fn graft_records(
        &mut self,
        place: &Place,
        root: Option<LayoutId>,
        prepaint: Range<PrepaintStateIndex>,
        paint: Range<PaintIndex>,
    ) -> GraftedNodes {
        let (last, next) = (&mut self.rendered_frame, &mut self.next_frame);
        let (was, was_painted) = (&place.prepaint, &place.paint);

        let nodes = was.start.dispatch_tree_index..was.end.dispatch_tree_index;
        let lost_focus =
            (last.focus).is_some_and(|focus| last.dispatch_tree.holds_focus(focus, nodes.clone()));
        last.focus = next.focus.or(last.focus.filter(|_| !lost_focus));
        let views = last.dispatch_tree.views_in(nodes.clone());
        for view in views.chain([place.view.entity_id()]) {
            last.answers.get_mut().remove(&view);
            last.moves.remove(&view);
            last.moved.remove(&view);
        }
        last.moves.extend(next.moves.drain());
        last.moved.extend(next.moved.drain());
        let nodes = last
            .dispatch_tree
            .graft(nodes, root, &mut next.dispatch_tree);
        last.take_answers(&mut next.answers);

        let hitboxes = was.start.hitboxes_index..was.end.hitboxes_index;
        let gone = last
            .hitboxes
            .splice(hitboxes, next.hitboxes.drain(..))
            .map(|hitbox| hitbox.id)
            .collect::<Vec<_>>();
        last.window_control_hitboxes
            .retain(|(_, hitbox)| !gone.contains(&hitbox.id));
        last.window_control_hitboxes
            .append(&mut next.window_control_hitboxes);

        let used = |range: &Range<PaintIndex>| {
            range.start.accessed_element_states_index..range.end.accessed_element_states_index
        };
        self.element_states.graft(
            &mut last.accessed_element_states,
            used(was_painted),
            &next.accessed_element_states[used(&paint)],
        );
        let used = |range: &Range<PrepaintStateIndex>| {
            range.start.accessed_element_states_index..range.end.accessed_element_states_index
        };
        self.element_states.graft(
            &mut last.accessed_element_states,
            used(was),
            &next.accessed_element_states[used(&prepaint)],
        );

        let Range { start, end } = was_painted;
        last.mouse_listeners.splice(
            start.mouse_listeners_index..end.mouse_listeners_index,
            next.mouse_listeners.drain(..),
        );
        last.input_handlers.splice(
            start.input_handlers_index..end.input_handlers_index,
            next.input_handlers.drain(..),
        );
        last.cursor_styles.splice(
            start.cursor_styles_index..end.cursor_styles_index,
            next.cursor_styles.drain(..),
        );
        last.tab_stops.graft(
            start.tab_handle_index..end.tab_handle_index,
            &mut next.tab_stops,
        );
        #[cfg(any(test, feature = "test-support"))]
        last.graft_debug_bounds(start.debug_bounds_index..end.debug_bounds_index, next);
        let images = start.painted_images_index..end.painted_images_index;
        let paints_images = !images.is_empty() || !next.painted_images.is_empty();
        last.painted_images
            .splice(images, next.painted_images.drain(..));
        let floats = (last.deferred_draws.iter())
            .find(|deferred| place.root == Around::Deferred(deferred.id))
            .map(|deferred| deferred.placed.clone());
        let around = place.around.iter().rev().map(|outer| outer.placed.clone());
        let around = floats.into_iter().chain(around).collect::<Vec<_>>();
        let changed = (last.scene).graft(&around, &place.painted.placed, &mut next.scene);
        self.changed.add(changed);

        self.text_system.graft_layouts([
            Graft {
                was: start.line_layout_index.clone()..end.line_layout_index.clone(),
                is: paint.start.line_layout_index..paint.end.line_layout_index,
            },
            Graft {
                was: was.start.line_layout_index.clone()..was.end.line_layout_index.clone(),
                is: prepaint.start.line_layout_index..prepaint.end.line_layout_index,
            },
        ]);
        if paints_images {
            self.image_atlas_cache.finish_frame(
                self.sprite_atlas.as_ref(),
                &self.rendered_frame.painted_images,
            );
        }
        nodes
    }

    /// Moves the records after the part, and the ends of those around it, by as much as it grew. A
    /// view's records count from where those of what it lies in begin, so only what lies right in
    /// something around the part goes by them.
    fn make_room(&mut self, place: &Place, resized: &Resized, nodes: &GraftedNodes) {
        for number in self.rendered_frame.holds.clone() {
            let painted = (self.kept_view_at(number)).and_then(|state| state.painted.as_mut());
            if let Some(painted) = painted {
                resized.after_prepaint(&mut painted.range);
            }
        }
        let around = place.around.iter().map(|outer| &outer.id);
        for (at, holder) in [&place.id].into_iter().chain(around).enumerate() {
            let holder = self.number_of_state(holder, TypeId::of::<Box<ViewElementState>>());
            let beside = self.held_beside(place, at);
            let Some((prepaint_from, paint_from)) = self.kept_view_at(holder).and_then(started)
            else {
                continue;
            };
            for number in beside {
                let Some(state) = self.kept_view_at(number) else {
                    continue;
                };
                let starts = started(state);
                let (Some(prepainted), Some(painted)) = (&mut state.prepainted, &mut state.painted)
                else {
                    continue;
                };
                let (prepaint, paint) = (&mut prepainted.range, &mut painted.range);
                if number == holder {
                    if at > 0 {
                        resized.prepaint(&mut prepaint.end);
                        resized.paint(&mut paint.end);
                    }
                    continue;
                }
                if starts.is_some_and(|(prepaint, _)| prepaint > prepaint_from) {
                    resized.prepaint(&mut prepaint.start);
                    resized.prepaint(&mut prepaint.end);
                }
                if starts.is_some_and(|(_, paint)| paint > paint_from) {
                    resized.paint(&mut paint.start);
                    resized.paint(&mut paint.end);
                }
            }
        }

        let deferred = &mut self.rendered_frame.deferred_draws;
        let from = deferred
            .iter()
            .find(|deferred| place.root == Around::Deferred(deferred.id))
            .map(|deferred| {
                (
                    (deferred.prepaint_range.start).accessed_element_states_index,
                    deferred.paint_range.start.accessed_element_states_index,
                )
            });
        for deferred in deferred {
            deferred.parent_node = nodes.moved(deferred.parent_node);
            let (prepaint, paint) = (&mut deferred.prepaint_range, &mut deferred.paint_range);
            let starts = (
                prepaint.start.accessed_element_states_index,
                paint.start.accessed_element_states_index,
            );
            resized.after_prepaint(paint);
            if place.root == Around::Deferred(deferred.id) {
                resized.prepaint(&mut prepaint.end);
                resized.paint(&mut paint.end);
                continue;
            }
            if from.is_none_or(|(prepaint_from, _)| starts.0 > prepaint_from) {
                resized.prepaint(&mut prepaint.start);
                resized.prepaint(&mut prepaint.end);
            }
            if from.is_none_or(|(_, paint_from)| starts.1 > paint_from) {
                resized.paint(&mut paint.start);
                resized.paint(&mut paint.end);
            }
        }
    }

    /// The states of the views that lie right in what the part lies in, or the one `at` places out
    /// from there.
    fn held_beside(&mut self, place: &Place, at: usize) -> Vec<Number> {
        let Some(outer) = place.around.get(at) else {
            let mut deferred = self.rendered_frame.deferred_draws.iter();
            let deferred = deferred.find(|deferred| place.root == Around::Deferred(deferred.id));
            return match deferred {
                Some(deferred) => deferred.holds.clone(),
                None => self.rendered_frame.holds.clone(),
            };
        };
        let state = self.kept_view(&outer.id);
        let prepainted = state.and_then(|state| state.prepainted.as_ref());
        prepainted.map_or_else(Vec::new, |prepainted| prepainted.holds.clone())
    }

    /// Has the views around the part take in what it reaches and is painted by.
    fn tell_around(&mut self, place: &Place, reach: Reach) {
        let Some(state) = self.kept_view(&place.id) else {
            return;
        };
        let mut inside = state.stands.as_ref().map(|stands| stands.groups.clone());
        let Some(part) = state.painted.clone() else {
            return;
        };
        let scale_factor = self.scale_factor();
        for Outer { id, taken, .. } in &place.around {
            let Some(state) = self.kept_view(id) else {
                return;
            };
            if let Some(prepainted) = &mut state.prepainted {
                prepainted.reach.takes_in(reach.before(*taken));
            }
            if let Some(painted) = &mut state.painted {
                let reach = part.reach_in(painted, scale_factor);
                painted.reach.takes_in(reach.taken(-*taken));
                for (name, hitbox) in &part.groups {
                    let is_inside = (inside.iter().flatten())
                        .any(|(inner, id)| inner == name && Some(*id) == *hitbox);
                    if !is_inside && !painted.groups.iter().any(|(known, _)| known == name) {
                        painted.groups.push((name.clone(), *hitbox));
                    }
                }
            }
            (inside.get_or_insert_default())
                .extend(state.stands.iter().flat_map(|stands| stands.groups.clone()));
        }
    }
}

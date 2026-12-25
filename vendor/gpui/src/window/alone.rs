//! A part of the window drawn with nothing around it drawn. A view that keeps its drawing is such a
//! part: when something in it changed it renders, is laid out and is painted into a frame of its own,
//! which takes the place of what it drew last in the frame that stands, and only its box is shown
//! again. What does not fit where the part stood is for the view around it that holds all it moved, and
//! in the end the window, which is always drawn right. That one takes the part as it was laid out.

use super::{
    DrawPhase, Frame, HitTest, HitboxId, PaintIndex, PrepaintStateIndex, Whole, Window,
    reuse::{Answer, Around, ClippedView, LaidAside, LayoutStates, Painted, Prepainted, Reach},
};
use crate::{
    AnyView, App, Bounds, EntityId, GlobalElementId, GroupHitboxes, Pixels, Point, ScaledPixels,
    Size, add_apart,
    key_dispatch::GraftedNodes,
    numbered::Number,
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
    around: Vec<(EntityId, GlobalElementId)>,
    /// What the outermost of them lies in.
    root: Around,
    /// Where the records of what it lies in begin.
    began: (PrepaintStateIndex, PaintIndex),
    prepaint: Range<PrepaintStateIndex>,
    paint: Range<PaintIndex>,
    prepainted: Prepainted,
    painted: Painted,
    /// What it read as it was drawn last, which the views around it read too.
    accessed: FxHashSet<EntityId>,
}

/// What came of drawing a part alone.
enum DrawnAlone {
    Drawn,
    /// Something it took from the last frame was wrong, and is now known.
    Again,
    /// It does not fit where it stood.
    Outgrew,
    /// It drew what only the window holds.
    OfTheWindow,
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

impl Place {
    fn bounds(&self) -> Bounds<Pixels> {
        let at = self.prepainted.inputs.at + self.prepainted.scrolled;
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
        if self.refreshing {
            return Some(Whole::Refreshed);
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
                None if tree.draws(view) || self.reuse.read_unkept.contains(&view) => {
                    return Err(Whole::Unkept);
                }
                None => {}
            }
        }
        let mut drawn = FxHashSet::default();
        while let Some(part) = parts.pop() {
            match self.draw_part(part, cx) {
                DrawnAlone::Drawn => {
                    drawn.insert(part);
                    self.reuse.laid_aside = None;
                    if !self.add_marked_since(&mut parts, &drawn) {
                        return Err(Whole::Unkept);
                    }
                }
                DrawnAlone::Again => parts.push(part),
                DrawnAlone::OfTheWindow => return Err(Whole::Outgrew),
                DrawnAlone::Outgrew => {
                    let around = self.holds_what_moved(part);
                    if !self.has_the_fonts_drawn_by() {
                        self.reuse.laid_aside = None;
                        return Err(Whole::Fonts);
                    }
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

    /// Adds a part to those to draw, but for what lies in another.
    fn add_part(&self, parts: &mut Vec<EntityId>, part: EntityId) {
        let tree = &self.rendered_frame.dispatch_tree;
        let held = (parts.iter()).any(|other| *other == part || tree.is_within(part, *other));
        if !held {
            parts.retain(|other| !tree.is_within(*other, part));
            parts.push(part);
        }
    }

    fn draw_part(&mut self, view: EntityId, cx: &mut App) -> DrawnAlone {
        let Some(place) = self.place_of(view).filter(Place::holds_only_its_own) else {
            return DrawnAlone::Outgrew;
        };
        self.reuse.along = self.drawn_outside(&place, &self.rendered_frame);
        if self.reuse.along.is_some() {
            return DrawnAlone::Outgrew;
        }
        let has_come_apart =
            (self.kept_view(&place.id)).is_some_and(|state| state.has_come_apart());
        if has_come_apart {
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
        self.reuse.laid_out.clear();
        self.reuse.seen_focus = self.seen_focus;
        self.requested_autoscroll = None;
        self.to_be_seen = None;

        self.invalidator.set_phase(DrawPhase::Prepaint);
        let node = self.next_frame.dispatch_tree.push_node();
        self.step_into(&place);
        let states = self.begin_layout_states();
        let mut prepainted =
            prepaint_again(place.view.clone(), &place.id, place.bounds(), self, cx);
        self.next_frame.dispatch_tree.pop_node();
        let around = self.reuse.prepainting.pop();
        let around = around.expect("a part is prepainted in what it lies in");

        let is_of_the_window = !self.next_frame.deferred_draws.is_empty()
            || !self.next_frame.tooltip_requests.is_empty();
        if is_of_the_window {
            self.reuse.moved = None;
            self.take_back(place, true);
            return DrawnAlone::OfTheWindow;
        }
        self.reuse.along = self.drawn_outside(&place, &self.next_frame);
        if self.reuse.moved.is_some() {
            self.lay_aside(&place.id, prepainted, states);
            return self.take_back(place, true);
        }
        let outgrew = self.reuse.along.is_some()
            || self.requested_autoscroll.is_some()
            || self.to_be_seen.is_some()
            || !self.a11y.part_fits();
        if outgrew || self.reuse.redraw {
            return self.take_back(place, outgrew);
        }
        let Some(hit_test) = self.hit_test_around(&place) else {
            return self.take_back(place, true);
        };
        if self.reuse.redraw {
            return self.take_back(place, false);
        }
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
            self.reuse.along = self.goes_by_stops_in(view);
        }
        let is_other_outside = has_other_fonts || self.reuse.along.is_some();
        if self.reuse.redraw || is_other_outside {
            self.mouse_hit_test = hovered_before;
            return self.take_back(place, is_other_outside);
        }
        self.reuse.alone = None;
        self.graft(place, around.start, paint_start, around.reach, cx);
        DrawnAlone::Drawn
    }

    /// The nearest view around `part` with a scroller that goes by whether a stop of the Tab key lies
    /// in it.
    fn goes_by_stops_in(&self, part: EntityId) -> Option<EntityId> {
        let (tree, answers) = (
            &self.rendered_frame.dispatch_tree,
            self.rendered_frame.answers.borrow(),
        );
        (answers.iter())
            .filter(|(_, answers)| answers.contains(&Answer::GoesByStops))
            .map(|(view, _)| *view)
            .filter(|view| tree.is_within(part, *view))
            .reduce(|one, other| match tree.is_within(one, other) {
                true => one,
                false => other,
            })
    }

    /// The view that draws some of the part in `frame`, where that one is not in the part.
    fn drawn_outside(&self, place: &Place, frame: &Frame) -> Option<EntityId> {
        let tree = &self.rendered_frame.dispatch_tree;
        let (part, answers) = (place.view.entity_id(), frame.answers.borrow());
        let is_in = |view: EntityId| view == part || tree.is_within(view, part);
        let is_of_part = |view: EntityId| std::ptr::eq(frame, &self.next_frame) || is_in(view);
        (answers.iter())
            .filter(|(view, _)| is_of_part(**view))
            .flat_map(|(_, answers)| answers)
            .find_map(|answer| match answer {
                Answer::DrawnIn(view) if !is_in(*view) => Some(*view),
                _ => None,
            })
    }

    /// Where `view` stands in the last frame, if what is around it stands where it was drawn.
    fn place_of(&mut self, view: EntityId) -> Option<Place> {
        let id = self.rendered_frame.dispatch_tree.kept_as(view)?;
        let state = self.kept_view(&id)?;
        let view = state.view()?;
        let prepainted = state.prepainted.clone()?;
        let painted = state.painted.clone()?;
        let accessed = state.accessed.clone();

        let mut unscrolled = true;
        let mut within = prepainted.within;
        let mut around = Vec::new();
        let mut began = Vec::new();
        while let Around::View(outer) = within {
            let id = self.rendered_frame.dispatch_tree.kept_as(outer)?;
            let state = self.kept_view(&id)?;
            let (prepainted, painted) = (state.prepainted.as_ref()?, state.painted.as_ref()?);
            unscrolled &= prepainted.scrolled == Point::default();
            within = prepainted.within;
            began.push((prepainted.range.start.clone(), painted.range.start.clone()));
            around.push((outer, id));
        }
        let from = match within {
            Around::Deferred(id) => {
                let (prepaint, paint) = self.deferred_began(id)?;
                (prepaint.clone(), paint.clone())
            }
            Around::Window | Around::View(_) => Default::default(),
        };
        let (prepaint, paint) = (began.iter().rev()).fold(from, |(prepaint, paint), began| {
            (began.0.after(&prepaint), began.1.after(&paint))
        });
        unscrolled.then(|| Place {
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
            accessed,
        })
    }

    fn kept_view_at(&mut self, number: Number) -> Option<&mut ViewElementState> {
        self.element_state_at::<Box<ViewElementState>>(number)
            .map(|state| &mut **state)
    }

    pub(super) fn kept_view(&mut self, id: &GlobalElementId) -> Option<&mut ViewElementState> {
        self.element_state_mut::<Box<ViewElementState>>(id)
            .map(|state| &mut **state)
    }

    /// Has the window stand where the part is prepainted, as if what is around it were drawn.
    fn step_into(&mut self, place: &Place) {
        for id in place.id.iter() {
            self.element_id_stack.push(id.clone());
        }
        for (view, id) in place.around.iter().rev() {
            self.rendered_entity_stack.push(*view);
            self.step_where(id);
        }
        let (prepaint, paint) = place.began.clone();
        let last = Some((prepaint, paint, Point::default()));
        let reach = Reach::of(place.bounds());
        self.begin(place.prepainted.within, last, reach);
        self.step_where(&place.id);

        let view = place.view.entity_id();
        self.reuse.part_is_whole = place.prepainted.is_whole;
        if let Some(clip) = self.rendered_frame.dispatch_tree.clip(view) {
            let by = clip.within;
            self.content_mask_stack.push(clip.own);
            self.reuse.clips.push(ClippedView { view, by });
        }
        let inputs = &place.prepainted.inputs.around;
        self.text_style_stack.push(inputs.text_style.clone().into());
        self.rem_size_override_stack.push(inputs.rem_size);
        self.element_opacity = inputs.pose.opacity;
        let stands = self
            .kept_view(&place.id)
            .and_then(|state| state.stands.as_ref());
        let (offset, through) = stands.map(|stands| (stands.offset, stands.through)).unzip();
        self.element_offset_stack.extend(offset);
        self.element_transform_stack.extend(through.flatten());
    }

    /// Takes on what lies between a view and the one around it that keeps its drawing.
    fn step_where(&mut self, id: &GlobalElementId) {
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
        let by = painted.clip.within;
        self.content_mask_stack.clear();
        self.content_mask_stack.push(painted.clip.own);
        self.reuse.clips.clear();
        self.reuse.clips.push(ClippedView { view, by });
        let around = (self.rendered_frame.scene).clipped_from(place.paint.start.scene_index);
        self.next_frame.scene.clip_part(around);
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
    fn lay_aside(&mut self, id: &GlobalElementId, part: PrepaintedView, states: LayoutStates) {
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
    fn take_back(&mut self, place: Place, outgrew: bool) -> DrawnAlone {
        self.step_out();
        self.reuse.alone = None;
        self.reuse.redraw = false;
        self.seen_focus = self.reuse.seen_focus;
        self.reuse.painting.clear();
        self.reuse.replayed.clear();
        let prepainted = mem::take(&mut self.reuse.prepainted);
        self.reuse.again.extend(prepainted);

        let (last, next) = (&mut self.rendered_frame, &mut self.next_frame);
        (last.answers.get_mut()).extend(next.answers.get_mut().drain());
        last.moves.extend(next.moves.drain());
        last.moved.extend(next.moved.drain());
        next.clear(&mut self.element_states);
        self.text_system.take_back_layouts();
        self.a11y.take_back_part();
        self.layout_engine.as_mut().unwrap().give_up_part();
        if let Some(state) = self.kept_view(&place.id) {
            state.prepainted = Some(place.prepainted);
            state.painted = Some(place.painted);
            state.accessed = place.accessed;
        }
        match outgrew {
            true => DrawnAlone::Outgrew,
            false => DrawnAlone::Again,
        }
    }

    /// The hit test with the part where the last one of it was. None where the part has the pointer
    /// come to or leave something outside it, which was painted by the test before.
    fn hit_test_around(&mut self, place: &Place) -> Option<HitTest> {
        let was = place.prepaint.start.hitboxes_index..place.prepaint.end.hitboxes_index;
        let before = &self.rendered_frame.hitboxes[..was.start];
        let after = &self.rendered_frame.hitboxes[was.end..];
        let hitboxes = before.iter().chain(&self.next_frame.hitboxes).chain(after);
        let hit_test = HitTest::of(hitboxes, self.mouse_position);
        let moved = self.hover_moved(&hit_test);
        let outside = |id: &HitboxId| before.iter().chain(after).any(|hitbox| hitbox.id == *id);
        if moved.iter().any(outside) {
            return None;
        }
        self.draw_hovered_again(&moved);
        Some(hit_test)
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
        prepainted.range = place.prepainted.range.clone();
        resized.prepaint(&mut prepainted.range.end);
        painted.range = place.painted.range.clone();
        resized.paint(&mut painted.range.end);

        let nodes = self.graft_records(&place, prepaint, paint);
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
    }

    fn graft_records(
        &mut self,
        place: &Place,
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
        (last.answers.get_mut()).extend(next.answers.get_mut().drain());
        last.moves.extend(next.moves.drain());
        last.moved.extend(next.moved.drain());
        let nodes = last.dispatch_tree.graft(nodes, &mut next.dispatch_tree);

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
        self.changed.add(
            last.scene
                .graft(start.scene_index..end.scene_index, &mut next.scene),
        );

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

    /// Moves the records after the part, and the ends of those around it, by as much as it grew.
    fn make_room(&mut self, place: &Place, resized: &Resized, nodes: &GraftedNodes) {
        let started = |state: &ViewElementState| {
            let (prepainted, painted) = state.prepainted.as_ref().zip(state.painted.as_ref())?;
            let starts = (
                prepainted.range.start.accessed_element_states_index,
                painted.range.start.accessed_element_states_index,
            );
            Some((prepainted.within, starts))
        };
        let mut number =
            |id: &GlobalElementId| self.number_of_state(id, TypeId::of::<Box<ViewElementState>>());
        let part = number(&place.id);
        let around = place.around.iter().map(|(_, id)| number(id));
        let holders = [part].into_iter().chain(around).collect::<Vec<_>>();
        let holders = (holders.into_iter())
            .filter_map(|number| Some((number, started(self.kept_view_at(number)?)?)))
            .collect::<Vec<_>>();
        let kept = (self.rendered_frame.dispatch_tree.kept()).collect::<Vec<_>>();
        for number in kept {
            let Some(state) = self.kept_view_at(number) else {
                continue;
            };
            let Some((within, (prepaint_start, paint_start))) = started(state) else {
                continue;
            };
            let (Some(prepainted), Some(painted)) = (&mut state.prepainted, &mut state.painted)
            else {
                continue;
            };
            let (prepaint, paint) = (&mut prepainted.range, &mut painted.range);
            if within == Around::Window {
                resized.after_prepaint(paint);
            }
            let holder = holders.iter().find(|(_, (around, _))| *around == within);
            match holder {
                Some((holder, _)) if *holder == number => {
                    if number != part {
                        resized.prepaint(&mut prepaint.end);
                        resized.paint(&mut paint.end);
                    }
                }
                Some((_, (_, (prepaint_from, paint_from)))) => {
                    if prepaint_start > *prepaint_from {
                        resized.prepaint(&mut prepaint.start);
                        resized.prepaint(&mut prepaint.end);
                    }
                    if paint_start > *paint_from {
                        resized.paint(&mut paint.start);
                        resized.paint(&mut paint.end);
                    }
                }
                None => {}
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

    /// Has the views around the part take in what it reaches, reads and is painted by.
    fn tell_around(&mut self, place: &Place, reach: Reach) {
        let Some(state) = self.kept_view(&place.id) else {
            return;
        };
        let read_anew = state.accessed.difference(&place.accessed);
        let read_anew = read_anew.copied().collect::<Vec<_>>();
        let mut inside = state.stands.as_ref().map(|stands| stands.groups.clone());
        let Some(part) = state.painted.clone() else {
            return;
        };
        for (_, id) in &place.around {
            let Some(state) = self.kept_view(id) else {
                return;
            };
            state.accessed.extend(read_anew.iter().copied());
            if let Some(prepainted) = &mut state.prepainted {
                prepainted.reach.takes_in(reach);
            }
            if let Some(painted) = &mut state.painted {
                painted.reach = painted.reach.join(&part.reach);
                painted.asks_sight |= part.asks_sight;
                painted.hears = painted.hears.and(part.hears);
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

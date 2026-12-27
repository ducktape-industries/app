//! Takes a view's last drawing around the views in it, where one of those has to be drawn and it has
//! not: a row that holds a list, say, once both are given another size. What is its own is taken as a
//! drawing is taken whole, in runs between the views in it. Each of those is prepainted and painted in
//! its turn as if the view around it were drawn, and there its own last drawing may stand again.

use super::{
    PaintIndex, PrepaintStateIndex, Window,
    fit::{Refitted, Taking},
    reuse::{Around, LastDrawing, PaintReach, PrepaintInputs, Reach, UNCLIPPED},
};
use crate::{
    AnyView, App, DispatchNodeId, EntityId, GlobalElementId, GroupHitboxes, HitboxId, Pixels,
    Point, SharedString,
    key_dispatch::TakingNodes,
    numbered::Number,
    scene::Placed,
    view::{PrepaintedView, paint_view, prepaint_again},
};
use std::{mem, ops::Range};

/// A view that lies right in one that is taken around it.
pub(super) struct Inner {
    view: AnyView,
    id: GlobalElementId,
    /// The state it keeps its drawing in.
    number: Number,
    /// Its records in the last frame.
    pub(super) prepaint: Range<PrepaintStateIndex>,
    pub(super) paint: Range<PaintIndex>,
    /// Where the painting of the view around it holds its own.
    held_at: usize,
    /// How opaque what is around it has it, as it is prepainted and as it is painted.
    opacity: [f32; 2],
    /// How far what lies between the view around it and it moves it.
    offset: Point<Pixels>,
}

/// What the views come to that lie in one which was taken around them, once they are prepainted.
pub(super) struct PrepaintedAround {
    pub(super) refitted: Refitted,
    pub(super) inner: Vec<PrepaintedInner>,
    pub(super) holds: Vec<Number>,
    /// With what is the view's own.
    pub(super) reach: Reach,
}

/// One of the views in a view that is taken around them, for its paint.
pub(super) struct PrepaintedInner {
    of: Inner,
    node: Option<DispatchNodeId>,
    prepainted: PrepaintedView,
}

impl Window {
    /// Has `last` be of what is `view`'s own alone, if that can be taken around the views in it. It
    /// cannot where something between it and one of them clips or turns that one, where it draws some of
    /// what is in them ([`Window::drawn_in`]), or while the accessibility tree is told, whose nodes come
    /// after the ones in them.
    pub(super) fn goes_around(&mut self, view: EntityId, last: &mut LastDrawing) -> bool {
        let is_whole = last.drawn_in.is_whole() && last.painted.drawn_in.is_whole();
        let draws_for_others = self.reuse.draws_for.borrow().contains(&view);
        if self.draws_alone() || self.a11y.is_active() || draws_for_others || !is_whole {
            return false;
        }
        last.reach = last.own;
        last.painted.reach = last.painted.own;
        if last.goes_by_its_place() || last.goes_by_sight() {
            return false;
        }
        let mut inner = Vec::with_capacity(last.holds.len());
        for held in &last.holds {
            let Some(held) = self.inner_of(view, *held, last) else {
                return false;
            };
            inner.push(held);
        }
        last.inner = inner;
        !last.inner.is_empty() && last.is_all_in_its_place()
    }

    fn inner_of(&mut self, outer: EntityId, number: Number, last: &LastDrawing) -> Option<Inner> {
        let state = self.kept_view_at(number)?;
        let (view, stands) = (state.view()?, state.stands.as_ref()?);
        let (prepainted, painted) = (state.prepainted.as_ref()?, state.painted.as_ref()?);
        let is_unclipped = prepainted.inputs.clip.own == UNCLIPPED && painted.clip.own == UNCLIPPED;
        let is_turned = painted.through.is_some() || stands.through.is_some();
        if prepainted.within != Around::View(outer) || !is_unclipped || is_turned {
            return None;
        }
        let (prepaint, paint) = (prepainted.range.clone(), painted.range.clone());
        let (began, began_paint) = (&last.prepaint.start, &last.paint.start);
        let opacity = [prepainted.inputs.around.pose.opacity, painted.pose.opacity];
        let offset = stands.offset_within;
        let held_at = last.painted.placed.holds_at(&painted.placed)?;
        let (id, _) = self.element_states.key(number)?;
        Some(Inner {
            view,
            id: id.clone(),
            number,
            prepaint: prepaint.start.after(began)..prepaint.end.after(began),
            paint: paint.start.after(began_paint)..paint.end.after(began_paint),
            held_at,
            opacity,
            offset,
        })
    }

    /// Takes what `view` prepainted itself and prepaints the views in it, each in its turn.
    pub(super) fn prepaint_around(
        &mut self,
        view: EntityId,
        last: &mut LastDrawing,
        taking: &Taking,
        now: &PrepaintInputs,
        cx: &mut App,
    ) -> PrepaintedAround {
        let within = now.clip.within;
        let scrolled = now.at - last.inputs.at;
        let Range { start, end } = last.prepaint.clone();
        let began = (start.clone(), last.paint.start.clone(), last.scrolled);
        self.begin(Around::View(view), Some(began), last.reach);
        self.enter_clip(view, within, true);

        let mut nodes = TakingNodes::default();
        let mut refitted = Refitted::default();
        let mut from = start;
        let mut inner = Vec::with_capacity(last.inner.len());
        for of in mem::take(&mut last.inner) {
            let to = of.prepaint.start.before_its_state();
            // The last of these is the node of the view's own element, for which the view answers.
            self.keep_answers(from.dispatch_tree_index..to.dispatch_tree_index - 1);
            self.reuse_prepaint_run(from..to, &mut nodes, taking, within, &mut refitted);
            from = of.prepaint.end.clone();

            let tree = &mut self.next_frame.dispatch_tree;
            tree.begin_view_anew();
            let node = tree.active_node_id();
            let bounds = tree.laid_now().map(|laid| laid.bounds);
            let offset = self.element_offset() + of.offset;
            self.element_offset_stack.push(offset);
            let [opacity, _] = of.opacity;
            let prepainted = self.stand_in(&of, opacity, |window| {
                let bounds = bounds.unwrap_or_default();
                prepaint_again(of.view.clone(), &of.id, bounds, window, cx)
            });
            self.element_offset_stack.pop();
            let state = self.kept_view_at(of.number);
            if let Some(inner) = state.and_then(|state| state.prepainted.as_mut()) {
                inner.scrolled -= scrolled;
            }
            inner.push(PrepaintedInner {
                of,
                node,
                prepainted,
            });
        }
        self.keep_answers(from.dispatch_tree_index..end.dispatch_tree_index);
        self.reuse_prepaint_run(from..end, &mut nodes, taking, within, &mut refitted);
        self.next_frame.dispatch_tree.end_nodes(nodes);

        self.leave_clip();
        let drawing = self.reuse.prepainting.pop();
        let drawing = drawing.expect("a view ends where it began");
        if self.reuse.draws_for.borrow().contains(&view) {
            self.draw_again(view);
        }
        let mut reach = last.reach;
        if let Some(inner) = drawing.inner {
            reach.takes_in(inner.before(scrolled));
        }
        PrepaintedAround {
            refitted,
            inner,
            holds: drawing.holds,
            reach,
        }
    }

    /// Takes what `view` painted itself in `range`, which stands `moved` from where the last frame had
    /// it, and paints the views in it, whose paintings it holds as `placed`. Answers what those come
    /// to, and the groups around it that they were painted by.
    pub(super) fn paint_around(
        &mut self,
        view: EntityId,
        placed: &Placed,
        range: Range<PaintIndex>,
        moved: Point<Pixels>,
        mut inner: Vec<PrepaintedInner>,
        cx: &mut App,
    ) -> (PaintReach, Vec<(SharedString, Option<HitboxId>)>) {
        inner.sort_by_key(|inner| inner.of.paint.start.accessed_element_states_index);
        let start = self.paint_index();
        self.reuse.painting.push(start);
        let within = self.clip();
        self.enter_clip(view, within, true);
        let around = self.begin_paint_reach();
        self.next_frame.scene.begin_painting(None);

        let read = GroupHitboxes::reads(cx);
        let mut from = range.start;
        for PrepaintedInner {
            of,
            node,
            mut prepainted,
        } in inner
        {
            self.reuse_paint(from..of.paint.start.before_its_state(), moved);
            from = of.paint.end.clone();
            if let Some(node) = node {
                self.next_frame.dispatch_tree.set_active_node(node);
            }
            let [_, opacity] = of.opacity;
            self.stand_in(&of, opacity, |window| {
                window.paint_in_groups(&of, &mut prepainted, cx);
            });
            let state = self.kept_view_at(of.number);
            if let Some(inner) = state.and_then(|state| state.painted.as_mut()) {
                inner.placed = placed.hold(of.held_at, &inner.placed);
            }
        }
        self.reuse_paint(from..range.end, moved);

        self.next_frame.scene.give_up_painting();
        let (_, reach) = self.end_paint_reach(around);
        self.leave_clip();
        self.reuse.painting.pop();
        (reach, GroupHitboxes::read_around(read, cx))
    }

    fn paint_in_groups(&mut self, inner: &Inner, prepainted: &mut PrepaintedView, cx: &mut App) {
        let state = self.kept_view_at(inner.number);
        let stands = state.and_then(|state| state.stands.as_ref());
        let groups = stands.map(|stands| stands.groups.clone());
        let groups = groups.unwrap_or_default();
        for (name, hitbox) in &groups {
            GroupHitboxes::push(name.clone(), *hitbox, cx);
        }
        paint_view(
            inner.view.entity_id(),
            Some(&inner.id),
            prepainted,
            self,
            cx,
        );
        for (name, _) in &groups {
            GroupHitboxes::pop(name, cx);
        }
    }

    /// Has the window stand in what lies between the view that is taken now and `inner`, for `f`.
    fn stand_in<R>(&mut self, inner: &Inner, opacity: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        let state = self.kept_view_at(inner.number);
        let inputs = state.and_then(|state| state.prepainted.as_ref());
        let inputs = inputs.map(|prepainted| prepainted.inputs.around.clone());

        let ids = self.element_id_stack.go_on_to(&inner.id);
        let groups = self.reuse.groups.len();
        let image_caches = self.image_cache_stack.len();
        let scrollers = self.scrollers.len();
        let provided = self.reuse.provided.len();
        self.step_where(&inner.id);
        let text_styles = self.text_style_stack.len();
        let rem_sizes = self.rem_size_override_stack.len();
        let around = mem::replace(&mut self.element_opacity, opacity);
        if let Some(inputs) = inputs {
            self.text_style_stack.push(inputs.text_style);
            self.rem_size_override_stack.push(inputs.rem_size);
        }

        let result = f(self);

        self.element_opacity = around;
        self.rem_size_override_stack.truncate(rem_sizes);
        self.text_style_stack.truncate(text_styles);
        self.reuse.provided.truncate(provided);
        self.scrollers.truncate(scrollers);
        self.image_cache_stack.truncate(image_caches);
        self.reuse.groups.truncate(groups);
        self.element_id_stack.truncate(ids);
        result
    }
}

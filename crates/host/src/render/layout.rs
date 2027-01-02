//! The Container node, and what the other renderers share of layout: `reveals` scrolls to a node that
//! claims, by where the frame has it once that is whole (`once_whole`), `over_padding` floats a bar or a
//! `reveals` over a scroller without counting as its content, `bar` is a bar on each way it scrolls, and `Scrolls` a
//! column of the app's own that scrolls under one.
use super::*;
use crate::render::native_id;
use crate::runtime::Reveal;
use gpui_kit::{DrawnBounds, Overflow};
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub(super) struct Rolled {
    gone: Pixels,
    way: Pixels,
}

impl Rolled {
    pub(super) fn of(scroller: &dyn gpui_base::ScrollbarHandle) -> Self {
        Self {
            gone: -scroller.offset().y,
            way: scroller.content_size().height - scroller.viewport_bounds().size.height,
        }
    }
}

fn share(scroll: &wire::Scroll, rolled: Option<Rolled>) -> f32 {
    let gone = rolled.map_or(0., |rolled| {
        let over = scroll.distance.map_or(rolled.way, px);
        match over > px(0.) {
            true => (rolled.gone / over).clamp(0., 1.),
            false => 0.,
        }
    });
    match scroll.from_pose {
        true => 1. - gone,
        false => gone,
    }
}

/// The one of `paths` under `id` that stands nearest to `near`.
pub(super) fn nearest<'a>(
    id: &wire::ElementIdWire,
    near: &[wire::ElementIdWire],
    paths: impl Iterator<Item = &'a AuthoredPath>,
) -> Option<&'a AuthoredPath> {
    let shares = |path: &&AuthoredPath| path.iter().zip(near).take_while(|(a, b)| a == b).count();
    paths
        .filter(|path| path.last() == Some(id))
        .max_by_key(shares)
}

impl ViewTree {
    pub(super) fn container(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Container(view_wire::ContainerNode {
            id,
            style,
            interactivity,
            children,
        }) = node
        else {
            unreachable!()
        };
        let mut style = self.own_style(*style);
        let title_row = interactivity.as_ref().and_then(|i| i.title_row);
        if title_row.is_some() {
            let left = style.padding.left;
            Arc::make_mut(&mut style).padding.right = left;
        }
        if interactivity
            .as_ref()
            .is_some_and(|i| i.full_bleed.is_some())
        {
            self.pad_past(&mut style, window);
        }
        let rise = self.row_rise(title_row);
        if let Some(rise) = &rise {
            rise.stands_under_the_bar(Arc::make_mut(&mut style));
        }
        let under = match id {
            Some(_) => self.goes_under(&self.authored_path),
            None => px(0.),
        };
        let room = (under > px(0.)).then(|| {
            let scroller = Arc::make_mut(&mut style);
            screen::room_over_the_home_bar(scroller, under, window.rem_size())
        });
        let mut element = div();
        let shown = super::moving::recolour(style.clone(), &self.recoloured);
        *element.style() = Arc::unwrap_or_clone(shown);
        crate::fonts::refine_fallbacks(element.style());
        // gpui's own split between `Div` and `Stateful<Div>`, by the node:
        // an id is what gpui keeps element state under, read in each of its
        // three passes, so a container takes one only when something reads
        // it. The view's id is read by the view (its path, a widget
        // command's target). Any interactivity keeps its state there (a
        // press, a hover, a focus handle, a tooltip) and is an accessibility
        // node only under an id. A scroller keeps its offset there, on
        // either axis (gpui `Interactivity::request_layout`): with no id it
        // would not scroll at all. A container with none of the three is a
        // box and its children, and its descendants' ids are filed under
        // its nearest identified ancestor, as the wire files them
        // (`wire::identity`).
        let scrolls = style.overflow.x == Some(Overflow::Scroll)
            || style.overflow.y == Some(Overflow::Scroll);
        if id.is_none() && interactivity.is_none() && !scrolls {
            // it makes no id, and still takes its number: a host number is
            // a node's place among the nodes the view gave no id, so one
            // that starts or stops setting something moves no number after
            // it, and gpui keeps what it files under those ids
            self.render_index += 1;
            for (index, child) in children.iter().enumerate() {
                self.sizing = self.held_beside(children, index);
                element = element.child(self.node(child, window, cx));
            }
            self.sizing = None;
            return element.into_any_element();
        }
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        let native_id = id.as_ref().map(native_id).unwrap_or_else(|| {
            let index = self.render_index;
            self.render_index += 1;
            host_id(format!("container-{index}"))
        });
        let mut element = element.id(native_id.clone());
        self.composite(node, interactivity, cx);
        element = self.view_aria(element, node, interactivity, window, cx);
        // Only a container with an id of its own owns its path: an id-less
        // one sits on its nearest named ancestor's path.
        if node.identity().is_some() {
            let path = self.authored_path.clone();
            let kind = std::mem::discriminant(node);
            let has_the_keys_still = (self.presentation.focus_targets.get(&path))
                .is_some_and(|(was, handle)| *was == kind && handle.is_focused(window));
            if has_the_keys_still {
                let (_, handle) = self
                    .focus_targets
                    .entry(path.clone())
                    .or_insert_with(|| (kind, cx.focus_handle()));
                handle.focus(window, cx);
            }
            if let Some((_, handle)) = self.focus_targets.get(&path) {
                let handle = self.tabbed(handle.clone(), interactivity);
                element = element.track_focus(&handle);
            }
            if let Some(shows) = self.keys_come_to(node, interactivity, window, cx) {
                element = match scrolls {
                    true => element.child(over_padding(&style.padding, shows)),
                    false => element.child(shows),
                };
            }
            // the node claims: the scroller around it is brought to it
            let is_claimed = interactivity.aria.active_descendant;
            let is_ringed = is_claimed && self.is_walked_by_keys(window, cx);
            if is_ringed {
                element =
                    element.shadows_over_children(crate::a11y::focus_ring(crate::a11y::ink(cx)));
            }
            if is_claimed {
                self.owned().claims.insert(path.clone());
                let list = self.list_of_the_claim();
                let claim = Claimed {
                    is_picked: accessibility::is_picked(&interactivity.aria),
                    is_shown: self.claim_is_shown(&interactivity.aria, window, cx),
                };
                let is_picked_in_a_strip = claim.is_picked && self.strip_around(&path).is_some();
                let is_gone_to = claim.is_shown || is_picked_in_a_strip;
                if is_gone_to {
                    let reveals = self.reveals(list, path, claim, cx);
                    element = match style.overflow.y == Some(Overflow::Scroll) {
                        true => element.child(over_padding(&style.padding, reveals)),
                        false => element.child(reveals),
                    };
                } else {
                    let layer = self.layer_from;
                    self.revealed.insert(list, Revealed { path, layer });
                }
            }
        }
        // first, so a node inside that hears it too hears it first
        if let Some(handler) = interactivity.on_aux_click {
            let follows = super::interactivity::Follows {
                at: super::interactivity::Pressed {
                    path: self.authored_path.clone(),
                    id: native_id.clone(),
                },
                moves: interactivity.on_mouse_move,
                ups: interactivity.on_mouse_up,
                cancel: interactivity.on_press_cancel,
            };
            element = element.child(super::interactivity::long_press(handler, follows, cx));
        }
        if let Some(named) = &interactivity.scrolls {
            let turns = self.turns_named(named, cx);
            element = element.child(over_padding(&style.padding, turns));
        }
        if let Some(named) = &interactivity.leads {
            let leads = self.leads_named(named, cx);
            element = element.child(over_padding(&style.padding, leads));
        }
        let motion = interactivity.motion.as_deref();
        let press = motion.and_then(|motion| motion.press.as_ref());
        if let Some(ripple) = press.and_then(|press| press.ripple.as_ref()) {
            element = self.rippled(element, &native_id, ripple, &style);
        }
        let [back, more] = self.row_ends(title_row, cx);
        element = element.children(back);
        let may_have_held = id.is_some() && children.is_empty();
        if may_have_held {
            element = element.children(self.held_before(window, cx));
        }
        let repeat = motion.and_then(|motion| motion.repeat.as_ref());
        let light = repeat.and_then(super::text::Lighting::of);
        let scroller = self.scroller(id.is_some(), &style);
        let mut passing = (scroller.as_ref())
            .filter(|scroller| scroller.scrolls_down())
            .map(|scroller| stays::Passing::of(scroller.handle.clone()));
        let round = self.round(interactivity, &style, window, cx);
        let colours_around = self.recoloured.clone();
        if let Some(round) = &round {
            self.recoloured = round.recolours(&colours_around);
        }
        let inside = match window.is_a11y_active() {
            true => self.within.inside(node, &self.styles),
            false => Default::default(),
        };
        let around = std::mem::replace(&mut self.within, inside);
        for (index, child) in children.iter().enumerate() {
            self.sizing = self.held_beside(children, index);
            let words = matches!(child, wire::Node::Text(_));
            self.light = light.clone().filter(|_| words);
            let stays = self.keeps_in_sight(child, index);
            let mut child = self.node(child, window, cx);
            if let Some(rise) = rise.clone().filter(|_| index == 0) {
                child = stays::RisingPart {
                    drawn: child,
                    rise,
                    part: stays::Part::Lead,
                }
                .into_any_element();
            }
            element = match &mut passing {
                Some(passing) => element.child(passing.child(child, stays)),
                None => element.child(child),
            };
        }
        self.recoloured = colours_around;
        self.within = around;
        let stage = id.as_ref().and_then(|_| self.stage(cx));
        element = match scrolls {
            true => element.children(stage.map(|stage| over_padding(&style.padding, stage))),
            false => element.children(self.past_its_fold(stage, motion, cx)),
        };
        element = element.children(more);
        self.sizing = None;
        if let Some(Scroller { handle, axis, .. }) = scroller {
            let first_rest = self.first_rest();
            handle.set_first_rest(first_rest);
            if let Some(drawn) = self.scrolls.get_mut(&self.authored_path) {
                drawn.stays = passing.map_or_else(Default::default, |it| it.stays(first_rest));
            }
            let bar = bar_over_the_home_bar(&handle, axis, under);
            element = element
                .track_scroll(&handle)
                .child(over_padding(&style.padding, bar));
            if self.follows.contains_key(&self.authored_path) {
                let keeps = self.keeps_end(&self.authored_path, cx);
                element = element.child(over_padding(&style.padding, keeps));
            }
        }
        if scrolls {
            element = self.moves_by_keys(element, node, interactivity, None, window, cx);
        }
        let wheel = interactivity.on_scroll_wheel.is_some();
        element = self.mark_sideways(element, &style, id.is_some(), wheel, interactivity.pans);
        if interactivity.on_pinch.is_some() {
            element = self.mark_pinched(element, &style);
        }
        let is_a_detent = interactivity.detent && id.is_some();
        if is_a_detent {
            element = self.mark_detent(element, &style, &native_id, cx);
        }
        let eases_press = motion.is_some_and(|motion| super::moving::presses(motion).is_some());
        if eases_press && interactivity.active.is_some() {
            element = self.held_while_pressed(element, &native_id, cx);
        }
        #[cfg(any(test, feature = "test-support"))]
        let element = {
            use gpui_kit::test::TestSupportExt as _;
            element.test_support()
        };
        let element = self.moving(
            element,
            &native_id,
            id.is_some(),
            interactivity,
            &style,
            round,
        );
        let element = match self.heading_rise().filter(|_| id.is_some()) {
            Some(rise) => stays::RisingPart {
                drawn: element,
                rise,
                part: stays::Part::Heading(style.text.font_size),
            }
            .into_any_element(),
            None => element,
        };
        let element = match room {
            Some(room) => room.child(element).into_any_element(),
            None => element,
        };
        match interactivity.page {
            Some(_) => self.moving_page(element, window, cx),
            None => element,
        }
    }

    /// What the container being lowered scrolls by, when it is a scroller the view named.
    fn scroller(&mut self, named: bool, style: &gpui_kit::StyleRefinement) -> Option<Scroller> {
        let axis = bar_axis(style).filter(|_| named)?;
        Some(self.scroller_here(axis))
    }

    pub(super) fn scroller_here(&mut self, axis: gpui_base::ScrollbarAxis) -> Scroller {
        let path = self.authored_path.clone();
        let scroller = (self.scrolls.entry(path.clone())).or_insert_with(|| Scroller {
            handle: ScrollHandle::default(),
            axis,
            stays: Default::default(),
        });
        scroller.axis = axis;
        let scroller = scroller.clone();
        self.stand_scroller_again(&path);
        scroller
    }

    fn reveals(
        &self,
        list: AuthoredPath,
        path: AuthoredPath,
        claim: Claimed,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        let row = Revealed {
            path: path.clone(),
            layer: self.layer_from,
        };
        canvas(
            move |bounds, window, cx| {
                let pointer = (!window.last_input_was_keyboard()).then(|| window.mouse_position());
                let _ = weak.update(cx, |this, cx| {
                    let asks = (path.clone(), Asks::Marked);
                    let drawn = window.drawn_bounds(bounds);
                    this.once_whole(asks, drawn, window, cx, move |this, bounds, cx| {
                        let before = this.revealed.insert(list, row);
                        let pointer = pointer.filter(|_| before.is_some());
                        let is_left = pointer.is_some() && !claim.is_picked;
                        let stays = is_left || before.is_some_and(|before| before.path == path);
                        if stays {
                            return;
                        }
                        let strip = this.reveal_along(&path, bounds);
                        let scroller = match claim.is_shown {
                            true => this.reveal(&path, bounds, pointer),
                            false => None,
                        };
                        for moved in [strip, scroller].into_iter().flatten() {
                            this.lets_go_of(&moved);
                            this.touch(&moved, cx);
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn once_whole(
        &mut self,
        asks: (AuthoredPath, Asks),
        drawn: DrawnBounds,
        window: &Window,
        cx: &mut Context<Self>,
        answer: impl FnOnce(&mut Self, Bounds<Pixels>, &mut Context<Self>) + 'static,
    ) {
        let will_be_answered = self.asked.insert(asks.clone(), drawn).is_some();
        if will_be_answered {
            return;
        }
        let tree = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = tree.update(cx, |tree, cx| {
                if let Some(drawn) = tree.asked.remove(&asks) {
                    answer(tree, drawn.was(window), cx);
                }
            });
        });
    }
}

/// How what is drawn asks to be in sight.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Asks {
    /// As the row its list marks.
    Marked,
    /// As what the keys came to.
    Reached,
}

/// What asked in the frame being drawn, each by its last drawing there.
pub(super) type Asked = HashMap<(AuthoredPath, Asks), DrawnBounds>;

/// The row a list marks: whether it is the picked one, and whether what scrolls down goes to it.
#[derive(Clone, Copy)]
struct Claimed {
    is_picked: bool,
    is_shown: bool,
}

impl ViewTree {
    fn strip_around<'a>(
        &self,
        path: &'a [wire::ElementIdWire],
    ) -> Option<(&'a [wire::ElementIdWire], &ScrollHandle)> {
        let holds_a_scroller = |key: &&[wire::ElementIdWire]| {
            self.scrolls.contains_key(*key)
                || self.variable_lists.contains_key(*key)
                || self.uniform_lists.contains_key(*key)
        };
        let mut around = (self.layer_from..path.len()).rev().map(|end| &path[..end]);
        let key = around.find(holds_a_scroller)?;
        let scroller = self.scrolls.get(key)?;
        let is_a_strip = matches!(scroller.axis, gpui_base::ScrollbarAxis::Horizontal);
        is_a_strip.then_some((key, &scroller.handle))
    }

    fn reveal_along(
        &self,
        path: &[wire::ElementIdWire],
        item: Bounds<Pixels>,
    ) -> Option<AuthoredPath> {
        let (key, handle) = self.strip_around(path)?;
        let item = item - self.off_its_place(path, key.len());
        let view = handle.bounds();
        let fits = item.size.width <= view.size.width;
        let past_the_start = (view.left() - item.left()).max(px(0.));
        let past_the_end = (view.right() - item.right()).min(px(0.));
        let by = past_the_start + past_the_end;
        let moves = fits && by != px(0.);
        moves.then(|| {
            let offset = handle.offset();
            handle.set_offset(point(offset.x + by, offset.y));
            key.to_vec()
        })
    }

    fn reveal(
        &self,
        path: &[wire::ElementIdWire],
        row: Bounds<Pixels>,
        pointer: Option<Point<Pixels>>,
    ) -> Option<AuthoredPath> {
        let (key, _) = self.nearest_above(path, self.layer_from)?;
        let scroller = self.scrolls.get(key)?;
        let row = row - self.off_its_place(path, key.len());
        let seen = row.intersect(&self.in_view(key, &scroller.handle));
        if pointer.is_some_and(|pointer| seen.contains(&pointer)) {
            return None;
        }
        self.show_row(key, &scroller.handle, row.top(), row.bottom())
            .then(|| key.to_vec())
    }

    pub(super) fn show_row(
        &self,
        key: &[wire::ElementIdWire],
        scroller: &dyn gpui_base::ScrollbarHandle,
        top: Pixels,
        bottom: Pixels,
    ) -> bool {
        let stays = (self.scrolls.get(key)).map_or_else(Default::default, |it| it.stays.clone());
        let offset = scroller.offset();
        let to = stays.shows(self.in_view(key, scroller), offset.y, top, bottom);
        if to == offset.y {
            return false;
        }
        scroller.set_offset(point(offset.x, to));
        true
    }

    /// What the scroller at `key` shows of what it holds.
    pub(super) fn in_view(
        &self,
        key: &[wire::ElementIdWire],
        scroller: &dyn gpui_base::ScrollbarHandle,
    ) -> Bounds<Pixels> {
        let mut view = scroller.viewport_bounds();
        view.size.height -= self.goes_under(key);
        view
    }

    /// Whether `node` scrolls what it holds down, or lets none of it out to a scroller above.
    pub(super) fn scrolls_down(&self, node: &wire::Node) -> bool {
        match node {
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(_), style, ..
            }) => bar_axis(&self.styles[*style]).is_some_and(goes_down),
            wire::Node::Sheet { .. } => true,
            _ => false,
        }
    }

    pub(super) fn nearest_above<'a>(
        &self,
        path: &'a [wire::ElementIdWire],
        layer: usize,
    ) -> Option<(&'a [wire::ElementIdWire], &dyn gpui_base::ScrollbarHandle)> {
        (layer..path.len()).rev().find_map(|end| {
            let key = &path[..end];
            Some((key, self.vertical_scroll(key)?))
        })
    }

    pub(super) fn vertical_scroll(
        &self,
        path: &[wire::ElementIdWire],
    ) -> Option<&dyn gpui_base::ScrollbarHandle> {
        if let Some(list) = self.variable_lists.get(path) {
            return Some(&list.state);
        }
        if let Some(list) = self.uniform_lists.get(path) {
            return Some(&list.scroll);
        }
        let scroller = self.scrolls.get(path)?;
        scroller.scrolls_down().then_some(&scroller.handle)
    }

    pub(super) fn scrolled(&self, scroll: &wire::Scroll, path: &[wire::ElementIdWire]) -> f32 {
        let followed = self.followed(scroll, path);
        share(scroll, followed.map(|(_, handle)| Rolled::of(handle)))
    }

    pub(super) fn scrolled_as_drawn(
        &self,
        scroll: &wire::Scroll,
        path: &[wire::ElementIdWire],
    ) -> f32 {
        let rolled = self.followed(scroll, path).map(|(key, handle)| {
            let draws_it = path.starts_with(key);
            let list = self.variable_lists.get(key).filter(|_| draws_it);
            list.map_or_else(|| Rolled::of(handle), |list| list.rolled)
        });
        share(scroll, rolled)
    }

    fn followed<'a>(
        &'a self,
        scroll: &wire::Scroll,
        path: &'a [wire::ElementIdWire],
    ) -> Option<(
        &'a [wire::ElementIdWire],
        &'a dyn gpui_base::ScrollbarHandle,
    )> {
        match &scroll.of {
            Some(id) => self.scroller_named(id, path),
            None => self.nearest_above(path, 0),
        }
    }

    pub(super) fn scroller_named(
        &self,
        id: &wire::ElementIdWire,
        near: &[wire::ElementIdWire],
    ) -> Option<(&[wire::ElementIdWire], &dyn gpui_base::ScrollbarHandle)> {
        let scrollers = (self.variable_lists.keys())
            .chain(self.uniform_lists.keys())
            .chain(self.scrolls.keys());
        let nearest = nearest(id, near, scrollers)?;
        Some((nearest, self.vertical_scroll(nearest)?))
    }

    pub(crate) fn reveal_around(
        &mut self,
        path: &[wire::ElementIdWire],
        layer: usize,
        wanted: Reveal,
        cx: &mut Context<Self>,
    ) {
        let frame_end = matches!(wanted, Reveal::End) && self.down_handle(path).is_some();
        if frame_end {
            self.follow_end(path);
            self.touch(path, cx);
            return;
        }
        match wanted {
            Reveal::Opens { y, top, is_over } => {
                let press = unfolds::Press {
                    path: path.to_vec(),
                    layer,
                    y: y.map(px),
                    top: top.map(px),
                };
                return self.opens_in_a_frame(press, is_over, cx);
            }
            Reveal::Opened {
                top,
                bottom,
                drawn_top,
            } => {
                return self.follows_the_opened(path, (px(top), px(bottom)), px(drawn_top), cx);
            }
            Reveal::Row { top, bottom } => {
                let row = Wanted::row(px(top)..px(bottom));
                return self.shows_in_every_scroller_around(path, layer, row, cx);
            }
            Reveal::Field { .. } | Reveal::End => {}
        }
        let scroller = self.nearest_above(path, layer);
        let from = (scroller.as_ref()).map_or(0, |(key, _)| key.len());
        let wanted = wanted.raised(f32::from(self.off_its_place(path, from).y));
        let Some((key, handle)) = scroller else {
            if layer == 0 {
                cx.emit(wanted);
            }
            return;
        };
        let moved = match wanted {
            Reveal::Field {
                top,
                bottom,
                line_top,
                line_bottom,
            } => {
                let fits = px(bottom - top) <= handle.viewport_bounds().size.height;
                match fits {
                    true => self.show_row(key, handle, px(top), px(bottom)),
                    false => self.show_row(key, handle, px(line_top), px(line_bottom)),
                }
            }
            Reveal::End => self.follow_end(key),
            Reveal::Row { .. } | Reveal::Opens { .. } | Reveal::Opened { .. } => false,
        };
        if moved {
            self.lets_go_of(key);
            self.touch(key, cx);
        }
    }

    pub(super) fn shows_in_every_scroller_around(
        &mut self,
        path: &[wire::ElementIdWire],
        layer: usize,
        mut wanted: Wanted,
        cx: &mut Context<Self>,
    ) {
        let mut inner = path;
        while let Some((key, scroller)) = self.nearest_above(inner, layer) {
            wanted = wanted.moved(-self.off_its_place(inner, key.len()).y);
            let view = self.view_clear_of_what_stays(key, scroller);
            let stood = scroller.offset().y;
            let is_in_sight = wanted.is_seen_in(&view);
            let goes_to = wanted.widest_that_fits(&view);
            let moved = !is_in_sight && self.show_row(key, scroller, goes_to.start, goes_to.end);
            wanted = wanted.moved(scroller.offset().y - stood).clipped_to(view);
            if moved {
                self.lets_go_of(key);
                self.touch(key, cx);
            }
            inner = key;
        }
        let is_scrolled_here = wanted.around.is_some();
        let is_shown_by_its_embedder = layer == 0 && (self.flows || !is_scrolled_here);
        if is_shown_by_its_embedder {
            let Range { start, end } = wanted.moved(-self.off_its_place(inner, 0).y).row;
            cx.emit(Reveal::Row {
                top: f32::from(start),
                bottom: f32::from(end),
            });
        }
    }

    pub(super) fn view_clear_of_what_stays(
        &self,
        key: &[wire::ElementIdWire],
        scroller: &dyn gpui_base::ScrollbarHandle,
    ) -> Range<Pixels> {
        let view = self.in_view(key, scroller);
        let held = (self.scrolls.get(key)).map_or(px(0.), |it| it.stays.held());
        view.top() + held..view.bottom()
    }

    pub(super) fn follow_end(&mut self, scroller: &[wire::ElementIdWire]) -> bool {
        let Some(handle) = self.down_handle(scroller) else {
            return false;
        };
        self.told_where(scroller);
        let end = handle.max_offset().y;
        let offset = handle.offset();
        handle.set_offset(point(offset.x, -end));
        let follow = Follow {
            following: true,
            end,
            drawn: offset.y,
            no_further: None,
        };
        self.follows.insert(scroller.to_vec(), follow);
        true
    }

    pub(super) fn down_handle(&self, scroller: &[wire::ElementIdWire]) -> Option<ScrollHandle> {
        let scroller = self.scrolls.get(scroller)?;
        scroller.scrolls_down().then(|| scroller.handle.clone())
    }

    fn kept_at_end(&mut self, scroller: &[wire::ElementIdWire]) -> bool {
        let Some(handle) = self.down_handle(scroller) else {
            return false;
        };
        let Some(follow) = self.follows.get_mut(scroller) else {
            return false;
        };
        let end = handle.max_offset().y;
        let offset = handle.offset();
        let at_the_end = -offset.y == end;
        let at_an_end = at_the_end || -offset.y == follow.end;
        let goes_to = follow.no_further.map_or(end, |limit| limit.min(end));
        let moves = follow.following && at_an_end && -offset.y != goes_to;
        follow.following = match follow.following {
            true => at_an_end,
            false => at_the_end,
        };
        (follow.end, follow.drawn) = (end, offset.y);
        if moves {
            handle.set_offset(point(offset.x, -goes_to));
        }
        moves
    }

    pub(super) fn keeps_end(
        &self,
        path: &[wire::ElementIdWire],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let route = path.to_vec();
        let weak = cx.entity().downgrade();
        canvas(
            move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.kept_at_end(&route) {
                        this.touch_next(route, cx);
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    #[cfg(test)]
    pub(crate) fn scrolled_for_test(&self, path: &[wire::ElementIdWire]) -> Option<f32> {
        self.scrolls
            .get(path)
            .map(|scroller| f32::from(scroller.handle.offset().y))
    }
}

/// A row on its way into sight, and what the scroller last asked shows, once one was.
pub(super) struct Wanted {
    row: Range<Pixels>,
    around: Option<Range<Pixels>>,
}

impl Wanted {
    pub(super) fn row(row: Range<Pixels>) -> Self {
        Self { row, around: None }
    }

    pub(super) fn clipped_to(self, view: Range<Pixels>) -> Self {
        let clip = |at: Pixels| at.max(view.start).min(view.end);
        Self {
            row: clip(self.row.start)..clip(self.row.end),
            around: Some(view),
        }
    }

    fn moved(self, by: Pixels) -> Self {
        let goes = |it: Range<Pixels>| it.start + by..it.end + by;
        Self {
            row: goes(self.row),
            around: self.around.map(goes),
        }
    }

    fn is_seen_in(&self, view: &Range<Pixels>) -> bool {
        view.start <= self.row.start && self.row.end <= view.end
    }

    fn widest_that_fits(&self, view: &Range<Pixels>) -> Range<Pixels> {
        let fits = |it: &&Range<Pixels>| it.end - it.start <= view.end - view.start;
        self.around
            .as_ref()
            .filter(fits)
            .unwrap_or(&self.row)
            .clone()
    }
}

#[derive(Clone)]
pub(super) struct Scroller {
    pub(super) handle: ScrollHandle,
    pub(super) axis: gpui_base::ScrollbarAxis,
    pub(super) stays: stays::Stays,
}

impl Scroller {
    fn scrolls_down(&self) -> bool {
        goes_down(self.axis)
    }
}

/// The row a list was last scrolled to or left alone at, and where the layer it is in begins.
#[derive(Clone)]
pub(super) struct Revealed {
    pub(super) path: AuthoredPath,
    pub(super) layer: usize,
}

/// A scroller that follows its end: whether it follows now, the end it had and where it stood when
/// drawn, and how far down it goes at most (`unfolds`).
pub(super) struct Follow {
    pub(super) following: bool,
    end: Pixels,
    pub(super) drawn: Pixels,
    pub(super) no_further: Option<Pixels>,
}

/// An absolute overlay on a scroller (its bar, its `reveals`): gpui sizes a
/// scroller's content from its children's bounds plus its padding, so a
/// child spanning the scroller makes a fitting one scroll by its padding,
/// or a long one past its end. The overlay's frame is the content box (the
/// padding as insets), and the overlay inside it reaches back out over the
/// padding (the padding as negative insets): it spans the scroller and
/// counts as no content.
pub(super) fn over_padding(
    padding: &gpui_kit::EdgesRefinement<gpui_kit::DefiniteLength>,
    overlay: impl IntoElement,
) -> impl IntoElement {
    use gpui_kit::{AbsoluteLength, DefiniteLength, Length, Position, Rems};
    let pad = |edge: &Option<DefiniteLength>, sign: f32| -> Option<Length> {
        Some(Length::Definite(match edge.unwrap_or(px(0.).into()) {
            DefiniteLength::Absolute(AbsoluteLength::Pixels(p)) => px(f32::from(p) * sign).into(),
            DefiniteLength::Absolute(AbsoluteLength::Rems(r)) => Rems(r.0 * sign).into(),
            DefiniteLength::Fraction(f) => DefiniteLength::Fraction(f * sign),
        }))
    };
    let frame = |sign: f32| {
        let mut frame = div();
        let style = frame.style();
        style.position = Some(Position::Absolute);
        style.inset.top = pad(&padding.top, sign);
        style.inset.right = pad(&padding.right, sign);
        style.inset.bottom = pad(&padding.bottom, sign);
        style.inset.left = pad(&padding.left, sign);
        frame
    };
    frame(1.).child(frame(-1.).child(overlay))
}

fn goes_down(axis: gpui_base::ScrollbarAxis) -> bool {
    use gpui_base::ScrollbarAxis::{Both, Vertical};
    matches!(axis, Vertical | Both)
}

pub(super) fn bar_axis(style: &gpui_kit::StyleRefinement) -> Option<gpui_base::ScrollbarAxis> {
    let scrolls = |overflow: Option<Overflow>| overflow == Some(Overflow::Scroll);
    match (scrolls(style.overflow.x), scrolls(style.overflow.y)) {
        (true, true) => Some(gpui_base::ScrollbarAxis::Both),
        (true, false) => Some(gpui_base::ScrollbarAxis::Horizontal),
        (false, true) => Some(gpui_base::ScrollbarAxis::Vertical),
        (false, false) => None,
    }
}

fn bar_over_the_home_bar(
    handle: &ScrollHandle,
    axis: gpui_base::ScrollbarAxis,
    under: Pixels,
) -> AnyElement {
    if under == px(0.) {
        return bar(handle, axis).into_any_element();
    }
    let clear = super::uniform::Inset {
        handle: handle.clone(),
        height: under,
    };
    let bar = bar(&clear, axis).viewport_from_layout();
    (div().absolute().inset_0().bottom(under).child(bar)).into_any_element()
}

/// The bar of a box the app itself draws, over the right edge of what holds it: there for as long as the box holds more
/// than it shows, under a finger too, so that this is seen wherever the box's edge falls.
pub fn scrollbar(handle: &ScrollHandle) -> impl IntoElement {
    bar(handle, gpui_base::ScrollbarAxis::Vertical).mode(gpui_base::ScrollbarMode::Always)
}

/// A column as tall as what is in it or as the room left it. What the room has no place for is scrolled to by hand and
/// by the keys, and the bar over its edge says that there is more.
#[derive(IntoElement)]
pub(crate) struct Scrolls {
    known_as: SharedString,
    called: crate::locale::Words,
    column: Div,
}

impl Scrolls {
    pub(crate) fn new(
        known_as: impl Into<SharedString>,
        called: crate::locale::Words,
        column: Div,
    ) -> Self {
        Self {
            known_as: known_as.into(),
            called,
            column,
        }
    }
}

impl gpui_kit::RenderOnce for Scrolls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            known_as,
            called,
            column,
        } = self;
        let scroll = format!("{known_as}-scroll");
        let scroll = window.use_keyed_state(scroll, cx, |_, _| ScrollHandle::default());
        let scroll = scroll.read(cx).clone();
        let bar = bar(&scroll, gpui_base::ScrollbarAxis::Vertical);
        let column = crate::a11y::scrolls(
            column.id(known_as).overflow_y_scroll(),
            gpui_kit::Role::Group,
            called,
            crate::theme::hsla(crate::theme::palette(cx).foreground),
        );
        let column = column
            .flex_grow(1.)
            .min_h_0()
            .flex()
            .flex_col()
            .track_scroll(&scroll);
        #[cfg(test)]
        let column = {
            use gpui_kit::test::TestSupportExt as _;
            column.test_support()
        };
        div()
            .relative()
            .flex_grow(1.)
            .min_h_0()
            .flex()
            .flex_col()
            .child(column)
            .child(bar)
    }
}

pub(super) fn bar(
    handle: &(impl gpui_base::ScrollbarHandle + Clone),
    axis: gpui_base::ScrollbarAxis,
) -> gpui_base::Scrollbar {
    let bar = gpui_base::Scrollbar::new(handle)
        .axis(axis)
        .id(host_id("scrollbar"));
    match crate::contract::os().facts().touch_first {
        true => bar.mode(gpui_base::ScrollbarMode::Scrolling),
        false => {
            (bar.mode(gpui_base::ScrollbarMode::Always)).on_track(super::pointer::keeps_its_track)
        }
    }
}

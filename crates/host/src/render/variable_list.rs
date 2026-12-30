//! The List node: variable-height rows in a gpui `ListState`. The view
//! sends a window of rows from `range_start`; a row the list needs and does
//! not have is asked for with one `ListRequest` per frame, and a row it has
//! is rendered from the tree, never from a copy, under the list's own
//! authored path, which ends in the list's id: a list is a scope of its own
//! (`wire::identity`).
//!
//! Where the list stands (`ListScroll`) is reported once it has settled
//! after any cause — a wheel, a drag, a view's `scroll_to`, a reveal, rows
//! arriving, a resize: the frame after each render compares the list's
//! state with the last report and emits only what changed, never per
//! frame. gpui's own scroll handler fires on a wheel or a drag alone, and
//! with the range from before the move, so it says only that the person
//! moved the list (`stood`).
//!
//! gpui holds the list's state while it draws the rows, so a row whose look follows the list's
//! scroll reads `rolled`, never the state: where the list stood as the draw began, or as the list
//! itself was rendered in it.
use super::layout::Wanted;
use super::*;
use std::collections::HashSet;

pub(super) struct VariableList {
    pub(super) state: ListState,
    item_count: usize,
    revision: u64,
    zoom: Option<f32>,
    /// The rows near those in sight as the view was last asked for the ones it did not send.
    asked_near: std::ops::Range<usize>,
    /// The rows among them whose pictures were read, each as it is now.
    pictured: HashSet<usize>,
    alignment: ListAlignment,
    /// How much of its height its padding takes over its rows and under them, without what goes on
    /// under the home bar.
    pub(super) padded: (gpui_kit::Pixels, gpui_kit::Pixels),
    /// It is as tall as its rows, however many: it never scrolls them itself.
    pub(super) grows_with_its_rows: bool,
    reported: Option<wire::ListScroll>,
    settle_scheduled: bool,
    inferred: Option<Inferred>,
    reveal: Option<Reveal>,
    pub(super) moved: std::rc::Rc<std::cell::Cell<bool>>,
    pub(super) rolled: super::layout::Rolled,
    #[cfg(test)]
    pub(super) remeasured: usize,
    #[cfg(test)]
    pub(super) lowered: Vec<usize>,
}

impl VariableList {
    pub(super) fn is_as_it_began(&self) -> bool {
        self.state.is_following_tail() || rests(&self.state, self.alignment)
    }

    pub(super) fn stands(&mut self) {
        self.rolled = super::layout::Rolled::of(&self.state);
    }

    pub(super) fn is_moved(&self) -> bool {
        self.moved.get() || self.state.is_scrollbar_dragging()
    }

    pub(super) fn rest(&self) {
        match self.alignment {
            ListAlignment::Top => self.state.scroll_to(gpui_kit::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            }),
            ListAlignment::Bottom => self.state.scroll_to_end(),
        }
    }
}

fn rests(state: &ListState, alignment: ListAlignment) -> bool {
    let top = state.logical_scroll_top();
    match alignment {
        ListAlignment::Top => top.item_ix == 0 && top.offset_in_item == px(0.),
        ListAlignment::Bottom => top.item_ix >= state.item_count(),
    }
}

/// Where the rows a list held stand once it took what its view said of it.
#[derive(Default)]
struct Shifts {
    is_anew: bool,
    /// It follows a row that came after its last.
    follows_a_new_row: bool,
    splices: Vec<(std::ops::Range<usize>, usize)>,
}

impl Shifts {
    fn to(&self, row: usize) -> Option<usize> {
        let through = |row: usize, (left, came): &(std::ops::Range<usize>, usize)| match row {
            _ if row < left.start => Some(row),
            _ if row < left.end => None,
            _ => Some(row - left.len() + came),
        };
        let stands = self.splices.iter().try_fold(row, through);
        stands.filter(|_| !self.is_anew)
    }
}

/// Which rows of a list a frame changed.
#[derive(Clone, Copy)]
enum Changed<'a> {
    /// Those it moved something in.
    These(&'a HashSet<usize>),
    /// Those that differ from the ones before.
    WhatDiffers,
}

/// The rows of `list`, each by its index among all the list has.
fn rows(list: &wire::Node) -> impl Iterator<Item = (usize, &wire::Node)> {
    (list.children().iter().enumerate())
        .filter_map(|(at, row)| Some((wire::identity::row(list, at)?, row)))
}

/// The row `index` of `list`, where the view sent it.
pub(super) fn row(list: &wire::Node, index: usize) -> Option<&wire::Node> {
    let at = match list {
        wire::Node::List { range_start, .. } => index.checked_sub(*range_start)?,
        wire::Node::UniformList { indices, .. } => {
            (indices.iter()).position(|sent| *sent as usize == index)?
        }
        _ => return None,
    };
    list.children().get(at)
}

/// Each row of `now` that is not as it was laid out in `was`.
fn changed_rows(
    was: Option<&wire::Node>,
    now: &wire::Node,
    shifts: &Shifts,
    changed: Changed<'_>,
) -> Vec<usize> {
    let was = was.into_iter().flat_map(rows);
    let held: HashMap<usize, (usize, &wire::Node)> = was
        .filter_map(|(index, row)| Some((shifts.to(index)?, (index, row))))
        .collect();
    let is_as_it_was = |index: usize, row: &wire::Node| {
        let Some((stood, held)) = held.get(&index) else {
            return false;
        };
        let is_named_alike = held.identity() == row.identity();
        let is_told_by_name = is_named_alike & (row.identity().is_some() | (*stood == index));
        match changed {
            Changed::These(rows) if is_told_by_name => !rows.contains(&index),
            _ => *held == row,
        }
    };
    let changed = rows(now).filter(|(index, row)| !is_as_it_was(*index, row));
    changed.map(|(index, _)| index).collect()
}

fn follows_its_end(command: &wire::ListCommand) -> bool {
    matches!(command, wire::ListCommand::SetFollowMode { tail: true })
}

fn says_where(command: &wire::ListCommand) -> bool {
    matches!(
        command,
        wire::ListCommand::ScrollTo(_)
            | wire::ListCommand::ScrollToEnd
            | wire::ListCommand::ScrollToRevealItem(_)
    )
}

impl ViewTree {
    pub(super) fn variable_list(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::List {
            id,
            path,
            sizing,
            request_handler,
            scroll_handler,
            commands,
            style,
            interactivity,
            ..
        } = node
        else {
            unreachable!()
        };
        let key = path.clone();
        let scope = native_id(id);
        let zoom = self.text_scale;
        self.sync_list(node, commands);
        let list = self
            .variable_lists
            .get_mut(&key)
            .expect("a list is synced as it is drawn");
        if list.zoom != zoom {
            list.state.remeasure();
            list.zoom = zoom;
            list.inferred = None;
        }
        list.stands();
        let state = list.state.clone();
        if let Some(rows) = self.rows_opened(&key, &state) {
            state.scroll_to_reveal_items(rows);
        }
        state.keeps(self.row_typed_in(&key, window, cx));
        let level = self.rows_level();
        let listed = self.listed();
        let weak = cx.entity().downgrade();
        let render_key = key.clone();
        let standing = self.standing();
        let near = self.readied(&key, *request_handler, cx);
        let native = gpui_kit::list(state.clone(), move |index, window, cx| {
            weak.update(cx, |this, cx| {
                let list = this.variable_lists.get(&render_key);
                let count = list.map_or(0, |list| list.item_count);
                let tree = listed.tree(this);
                if let Some(row) = listed.in_it(&tree).and_then(|list| row(list, index)) {
                    let element = this.drawn_in(&listed, |this| {
                        this.next_row = Some((index + 1, count));
                        this.standing_at(&standing, |this| {
                            this.in_row(&level, index, |this| this.node(row, window, cx))
                        })
                    });
                    #[cfg(test)]
                    if let Some(list) = this.variable_lists.get_mut(&render_key) {
                        list.lowered.push(index);
                    }
                    return element;
                }
                div().w_full().h(unsent_row()).into_any_element()
            })
            .unwrap_or_else(|_| div().w_full().h(unsent_row()).into_any_element())
        })
        .on_items_near(near)
        .with_sizing_behavior(ListSizingBehavior::Auto);
        let mut own = Arc::unwrap_or_clone(self.style(*style));
        let mut room = super::uniform::room(&mut own);
        let under = self.goes_under(&key);
        super::screen::end_clear_of(&mut own, under, window.rem_size());
        let scroll_inset = {
            let rem = window.rem_size();
            let height = gpui_kit::AbsoluteLength::from(state.viewport_bounds().size.height);
            let pixels = |length: Option<&gpui_kit::DefiniteLength>| {
                length.map_or(px(0.), |length| length.to_pixels(height, rem))
            };
            (
                pixels(own.padding.top.as_ref()),
                pixels(own.padding.bottom.as_ref()),
            )
        };
        let infers = *sizing == wire::ListSizingBehavior::Infer;
        let grows_with_its_rows = infers && cap(&room, window.rem_size()).is_none();
        let is_unplaced = state.viewport_bounds().size.width == px(0.);
        let mut stood = None;
        if infers {
            let cap = cap(&room, window.rem_size());
            let rows = self.inferred_height(&key, node, cap, window, cx);
            let (above, below) = scroll_inset;
            match is_unplaced {
                true => stood = Some(self.rows_stood(node, window, cx)),
                false => room.size.height = Some((rows + above + below).into()),
            }
            let weak = cx.entity().downgrade();
            let stale_key = key.clone();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.is_to_be_summed_again(&stale_key, cx.motion_clock()) {
                        this.touch(&stale_key, cx);
                    }
                });
            });
        }
        let mut native = native;
        *native.style() = own;
        let mut native = native.flex_grow(1.).flex_shrink(1.).min_w_0();

        let list = self
            .variable_lists
            .get_mut(&key)
            .expect("the list just drawn");
        list.padded = (scroll_inset.0, scroll_inset.1 - under);
        list.grows_with_its_rows = grows_with_its_rows;
        let moved = list.moved.clone();
        if let Some(handler) = *scroll_handler
            && !list.settle_scheduled
        {
            list.settle_scheduled = true;
            let weak = cx.entity().downgrade();
            let settle_key = key.clone();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.settle_list(&settle_key, handler, cx));
            });
        }
        if list.reveal.is_some() {
            let weak = cx.entity().downgrade();
            let (reveal_key, layer) = (key.clone(), self.layer_from);
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let height_to_come =
                        infers && this.is_to_be_summed_again(&reveal_key, cx.motion_clock());
                    if !height_to_come {
                        this.reveal_in_list(&reveal_key, layer, cx);
                    }
                });
            });
        }
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        let mut around = std::mem::take(native.style());
        native.style().padding = std::mem::take(&mut around.padding);
        let mut host = div();
        *host.style() = around;
        let host = host.id(scope.clone());
        let host = match stood {
            None => host.child(native.size_full()),
            Some(rows) => {
                let mut room = div().w_full();
                room.style().padding = native.style().padding.clone();
                host.relative()
                    .child(room.child(rows))
                    .child(native.absolute().inset_0().size_full())
            }
        };
        let host = self.view_aria(host, node, interactivity, window, cx);
        let rows = super::reached::Rows {
            list: state.clone(),
            moved,
        };
        let rows = Some(std::rc::Rc::new(rows) as std::rc::Rc<dyn gpui_kit::KeyScrolled>);
        let drawn = self.moves_by_keys(host, node, interactivity, rows, window, cx);
        let target = state.scroll_target();
        super::uniform::beside_its_bar(
            self,
            room,
            drawn,
            &scope,
            (&state, target),
            scroll_inset,
            under,
        )
        .into_any_element()
    }
}

impl ViewTree {
    /// Has the rows near those in sight ready before they are scrolled to: it asks the view for
    /// the ones it did not send, and has the pictures in the others read.
    fn readied(
        &self,
        key: &AuthoredPath,
        handler: u32,
        cx: &Context<Self>,
    ) -> impl FnMut(std::ops::Range<usize>, &mut Window, &mut App) + use<> {
        let (weak, listed, key) = (cx.entity().downgrade(), self.listed(), key.clone());
        move |near, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                let Some(list) = this.variable_lists.get_mut(&key) else {
                    return;
                };
                if list.asked_near == near {
                    return;
                }
                list.asked_near = near.clone();
                list.pictured.retain(|row| near.contains(row));
                let is_unread = |row: &usize| !list.pictured.contains(row);
                let unread = near.clone().filter(is_unread).collect::<Vec<_>>();
                let tree = listed.tree(this);
                let Some(node) = listed.in_it(&tree) else {
                    return;
                };
                let is_unsent = |index: &usize| row(node, *index).is_none();
                let unsent = near.clone().find(is_unsent);
                if let Some((first, last)) = unsent.zip(near.clone().rfind(is_unsent)) {
                    this.requests_rows(&key, first..last + 1, handler, cx);
                }
                for index in unread {
                    let Some(row) = row(node, index) else {
                        continue;
                    };
                    this.drawn_in(&listed, |this| this.reads_pictures(row, window, cx));
                    if let Some(list) = this.variable_lists.get_mut(&key) {
                        list.pictured.insert(index);
                    }
                }
            });
        }
    }
}

#[derive(Clone, Copy)]
enum Reveal {
    End,
    Item(usize),
}

/// The rows of a list no frame has placed yet, laid one under another and never drawn: a list as
/// tall as its rows takes its height from them, at the width its first frame gives it.
struct RowsStood(Vec<AnyElement>);

impl Element for RowsStood {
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

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let rows = self.0.iter_mut();
        let rows: Vec<_> = rows.map(|row| row.request_layout(window, cx)).collect();
        let column = window.request_layout(gpui_kit::Style::default(), rows, cx);
        (column, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        _request_layout: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// How tall the first `rows` rows of a list stand together at `width`.
#[derive(Clone, Copy)]
struct Inferred {
    width: gpui_kit::Pixels,
    height: gpui_kit::Pixels,
    rows: usize,
    epoch: u64,
    summed: std::time::Duration,
}

impl ViewTree {
    fn inferred_height(
        &mut self,
        key: &AuthoredPath,
        node: &wire::Node,
        cap: Option<gpui_kit::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Pixels {
        let Some(list) = self.variable_lists.get(key) else {
            return px(0.);
        };
        let width = list.state.viewport_bounds().size.width;
        let count = list.item_count;
        let held = list.inferred;
        let (epoch, now) = (self.inferred_epoch, window.draw_clock());
        let is_laid_as_then = |held: &Inferred| held.width == width && held.epoch == epoch;
        let went_on = |held: &Inferred| self.motions.a_height_went_on_since(held.summed, now);
        let stands = held.filter(|held| is_laid_as_then(held) && !went_on(held));
        let (mut height, held_rows) = stands.map_or((px(0.), 0), |held| (held.height, held.rows));
        let mut rows = held_rows;
        if width > px(0.) {
            let (level, listed) = (self.rows_level(), self.listed());
            let space = gpui_kit::size(
                gpui_kit::AvailableSpace::Definite(width),
                gpui_kit::AvailableSpace::MinContent,
            );
            for index in held_rows..count {
                if cap.is_some_and(|cap| height >= cap) {
                    break;
                }
                rows = index + 1;
                height += match row(node, index) {
                    Some(row) => {
                        let mut element =
                            self.measured_row(&listed, &level, row, (index, count), window, cx);
                        element.layout_as_root(space, window, cx).height
                    }
                    None => unsent_row(),
                };
            }
        }
        if held.is_none_or(|held| held.height != height) {
            self.inferred_epoch += 1;
        }
        let epoch = self.inferred_epoch;
        if let Some(list) = self.variable_lists.get_mut(key) {
            list.inferred = Some(Inferred {
                width,
                height,
                rows,
                epoch,
                summed: now,
            });
        }
        height
    }

    fn measured_row(
        &mut self,
        listed: &super::copies::Listed,
        level: &std::rc::Rc<super::boundary::Level>,
        row: &wire::Node,
        (index, count): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.drawn_in(listed, |this| {
            this.next_row = Some((index + 1, count));
            this.lowering(super::boundary::Lowering::Measured, |this| {
                this.in_row(level, index, |this| this.node(row, window, cx))
            })
        })
    }

    fn rows_stood(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowsStood {
        let wire::Node::List { item_count, .. } = node else {
            unreachable!()
        };
        let (level, listed) = (self.rows_level(), self.listed());
        let sent: Vec<AnyElement> = rows(node)
            .map(|(index, row)| {
                self.measured_row(&listed, &level, row, (index, *item_count), window, cx)
            })
            .collect();
        let unsent = unsent_row() * item_count.saturating_sub(sent.len()) as f32;
        let unsent = div().w_full().h(unsent).into_any_element();
        RowsStood(sent.into_iter().chain([unsent]).collect())
    }

    fn inferred_stale(&self, key: &AuthoredPath) -> bool {
        self.variable_lists.get(key).is_some_and(|list| {
            let width = list.state.viewport_bounds().size.width;
            list.inferred
                .is_none_or(|held| held.width != width || held.epoch != self.inferred_epoch)
        })
    }

    fn is_to_be_summed_again(&self, key: &AuthoredPath, now: std::time::Duration) -> bool {
        let held = self.variable_lists.get(key).and_then(|list| list.inferred);
        let went_on = |held: Inferred| self.motions.a_height_went_on_since(held.summed, now);
        self.inferred_stale(key) || held.is_some_and(went_on)
    }

    /// Every list of a tree none came before.
    pub(super) fn lists_begin(&mut self, given: &Given) {
        let tree = self.tree.clone();
        tree.each(&mut |place, node| {
            self.list_arrives(&place.path, None, node, given, Changed::WhatDiffers);
        });
    }

    /// Lays out again the rows a frame changed: of `lists`, which it moved themselves, and of those
    /// it moved a row in alone. Where styles are named in another table it is every row.
    pub(super) fn lists_arrive(
        &mut self,
        was: &wire::Held,
        moved: &wire::Moved,
        lists: &[wire::Place],
        given: &Given,
        turned: Option<&page_motion::Turned>,
        is_another_table: bool,
    ) {
        let tree = self.tree.clone();
        let of_the_page = |path: &AuthoredPath| turned.is_some_and(|turned| turned.holds(path));
        if let Some(turned) = turned {
            tree.each_below(turned.page(), &mut |place, node| {
                let laid = turned.laid(&place.path);
                self.list_arrives(&place.path, laid, node, given, Changed::WhatDiffers);
            });
        }
        let mut rows = rows_moved(&tree, moved);
        rows.retain(|path, _| !of_the_page(path));
        for place in lists.iter().filter(|place| !of_the_page(&place.path)) {
            let Some(node) = tree.node_at(&place.at) else {
                continue;
            };
            let these = rows.remove(&place.path).unwrap_or_default();
            let changed = match moved.is_anew(&place.path) {
                true => Changed::WhatDiffers,
                false => Changed::These(&these),
            };
            let was = was.find(&place.path);
            self.list_arrives(&place.path, was, node, given, changed);
        }
        for (path, rows) in rows {
            if let Some(list) = tree.find(&path) {
                self.lays_out_again(list, rows.into_iter().collect());
            }
        }
        if is_another_table {
            let paths: Vec<_> = self.variable_lists.keys().cloned().collect();
            for list in paths.iter().filter_map(|path| tree.find(path)) {
                self.lays_out_again(list, rows_of(list));
            }
        }
    }

    fn list_arrives(
        &mut self,
        path: &AuthoredPath,
        was: Option<&wire::Node>,
        node: &wire::Node,
        given: &Given,
        changed: Changed<'_>,
    ) {
        match node {
            wire::Node::UniformList { scroll_request, .. } => {
                let newest = scroll_request.as_ref();
                self.sync_uniform_list(node, given.to_uniform_list(path).or(newest));
            }
            wire::Node::List { commands, .. } => {
                let shifts = self.sync_list(node, given.to_list(path, commands));
                if let Some(list) = self.variable_lists.get_mut(path) {
                    let stand = list.pictured.iter().filter_map(|row| shifts.to(*row));
                    list.pictured = stand.collect();
                }
                let was = was.filter(|was| matches!(was, wire::Node::List { .. }));
                self.lays_out_again(node, changed_rows(was, node, &shifts, changed));
            }
            _ => {}
        }
    }

    fn lays_out_again(&mut self, node: &wire::Node, changed: Vec<usize>) {
        let wire::Node::List { path, children, .. } = node else {
            return;
        };
        let (trace, revision) = (
            self.supplies.perf_key.filter(|_| self.send_trace),
            self.trace_revision,
        );
        let Some(list) = self.variable_lists.get_mut(path) else {
            return;
        };
        let rows_changed = !changed.is_empty();
        if let Some(view) = trace.filter(|_| rows_changed) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "list_rows_changed",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                ?path,
                revision,
                ?changed,
                rows = children.len(),
            );
        }
        #[cfg(test)]
        {
            list.remeasured += changed.len();
        }
        if rows_changed {
            list.inferred = None;
        }
        list.asked_near = 0..0;
        for index in changed {
            list.pictured.remove(&index);
            list.state.remeasure_items(index..index + 1);
        }
        let holds_every_row = children.len() == list.item_count;
        list.state.set_measures_ahead(holds_every_row);
    }

    /// Brings the list's own state to what `node` says, by the `commands` its state has not taken.
    fn sync_list(&mut self, node: &wire::Node, commands: &[wire::ListCommand]) -> Shifts {
        let wire::Node::List {
            path,
            item_count,
            alignment,
            overdraw,
            following_tail,
            revision,
            ..
        } = node
        else {
            return Shifts::default();
        };
        let native_alignment = match alignment {
            wire::ListAlignment::Top => ListAlignment::Top,
            wire::ListAlignment::Bottom => ListAlignment::Bottom,
        };
        let zoom = self.text_scale;
        let trace = self
            .supplies
            .perf_key
            .filter(|_| self.send_trace)
            .map(|view| ListTrace {
                view,
                path,
                revision: *revision,
            });
        let mut created = false;
        let list = self.variable_lists.entry(path.clone()).or_insert_with(|| {
            created = true;
            let state = ListState::new(*item_count, native_alignment, px(*overdraw));
            state.set_follow_mode(if *following_tail {
                FollowMode::Tail
            } else {
                FollowMode::Normal
            });
            let moved = std::rc::Rc::<std::cell::Cell<bool>>::default();
            let moves = moved.clone();
            state.set_scroll_handler(move |_, _, _| moves.set(true));
            VariableList {
                state,
                item_count: *item_count,
                revision: *revision,
                zoom,
                asked_near: 0..0,
                pictured: HashSet::new(),
                alignment: native_alignment,
                padded: (px(0.), px(0.)),
                grows_with_its_rows: false,
                reported: None,
                settle_scheduled: false,
                inferred: None,
                reveal: None,
                moved,
                rolled: Default::default(),
                #[cfg(test)]
                remeasured: 0,
                #[cfg(test)]
                lowered: Vec::new(),
            }
        });
        let previous_revision = list.revision;
        let unapplied = list.revision != *revision;
        let mut shifts = Shifts::default();
        if created {
            shifts.is_anew = true;
            for command in commands {
                scroll(list, command);
            }
            if let Some(trace) = trace {
                trace.created(*following_tail, commands, &list.state);
            }
        } else if unapplied {
            apply_commands(list, commands, trace, &mut shifts);
            list.revision = *revision;
        }
        let count_differs = list.item_count != *item_count;
        if count_differs {
            let host_count = list.item_count;
            let before = offset(&list.state);
            list.state.reset(*item_count);
            shifts.is_anew = true;
            list.item_count = *item_count;
            list.inferred = None;
            if let Some(trace) = trace {
                trace.count_mismatch(previous_revision, host_count, before, &list.state);
            }
        }
        let is_told_where = (created || unapplied) && commands.iter().any(says_where);
        if is_told_where {
            self.told_where(path);
        }
        if unapplied && commands.iter().any(follows_its_end) {
            self.lets_go_of(path);
        }
        if shifts.is_anew {
            self.is_set_anew(path);
        }
        if shifts.follows_a_new_row {
            self.follows_a_new_row(path);
        }
        self.stand_list_again(path);
        shifts
    }

    fn reveal_in_list(&mut self, key: &AuthoredPath, layer: usize, cx: &mut Context<Self>) {
        let Some(list) = self.variable_lists.get_mut(key) else {
            return;
        };
        let Some(reveal) = list.reveal.take() else {
            return;
        };
        let state = list.state.clone();
        let scrolls_itself = state.max_offset_for_scrollbar().y > px(0.);
        let item = match reveal {
            Reveal::End if scrolls_itself => return,
            Reveal::End if state.is_following_tail() => {
                return self.reveal_around(key, layer, crate::runtime::Reveal::End, cx);
            }
            Reveal::End => list.item_count.checked_sub(1),
            Reveal::Item(index) => Some(index),
        };
        let Some(row) = item.and_then(|item| state.bounds_for_item(item)) else {
            return;
        };
        let row = Wanted::row(row.top()..row.bottom());
        let row = match scrolls_itself {
            true => row.clipped_to(self.view_clear_of_what_stays(key, &state)),
            false => row,
        };
        self.shows_in_every_scroller_around(key, layer, row, cx);
    }

    fn requests_rows(
        &self,
        key: &AuthoredPath,
        rows: std::ops::Range<usize>,
        handler: u32,
        cx: &mut Context<Self>,
    ) {
        let traced = self.supplies.perf_key.filter(|_| self.send_trace);
        if let Some((view, list)) = traced.zip(self.variable_lists.get(key)) {
            ListTrace {
                view,
                path: key,
                revision: list.revision,
            }
            .request(rows.clone());
        }
        cx.emit(wire::Event::ListRequest {
            handler,
            request: wire::ListRequest {
                start: rows.start,
                end: rows.end,
            },
        });
    }

    fn settle_list(&mut self, key: &AuthoredPath, handler: u32, cx: &mut Context<Self>) {
        let trace_view = self.supplies.perf_key.filter(|_| self.send_trace);
        let Some(list) = self.variable_lists.get_mut(key) else {
            return;
        };
        list.settle_scheduled = false;
        let now = settled(&list.state, list.alignment);
        if list.reported.as_ref() == Some(&now) {
            return;
        }
        if let Some(view) = trace_view {
            ListTrace {
                view,
                path: key,
                revision: list.revision,
            }
            .scroll(&now);
        }
        list.reported = Some(now.clone());
        cx.emit(wire::Event::ListScroll {
            handler,
            event: now,
        });
    }
}

fn unsent_row() -> gpui_kit::Pixels {
    px(44.)
}

pub(super) fn is_a_list(node: &wire::Node) -> bool {
    matches!(
        node,
        wire::Node::List { .. } | wire::Node::UniformList { .. }
    )
}

fn rows_of(list: &wire::Node) -> Vec<usize> {
    rows(list).map(|(index, _)| index).collect()
}

/// The rows `moved` changed something in, by the list each is a row of.
fn rows_moved(tree: &wire::Held, moved: &wire::Moved) -> HashMap<AuthoredPath, HashSet<usize>> {
    let mut rows: HashMap<AuthoredPath, HashSet<usize>> = HashMap::new();
    let mut asked = HashSet::new();
    for path in moved.own().chain(moved.anew()) {
        let holders = (1..=path.len()).rev().map(|len| &path[..len]);
        for at in holders.take_while(|at| asked.insert(*at)) {
            let (row, list) = (tree.row(at), at.split_last());
            if let Some((row, (_, list))) = row.zip(list) {
                rows.entry(list.to_vec()).or_default().insert(row);
            }
        }
    }
    rows
}

fn cap(room: &gpui_kit::StyleRefinement, rem: gpui_kit::Pixels) -> Option<gpui_kit::Pixels> {
    match room.max_size.height.as_ref()? {
        gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Absolute(length)) => {
            Some(length.to_pixels(rem))
        }
        _ => None,
    }
}

fn settled(state: &ListState, alignment: ListAlignment) -> wire::ListScroll {
    let count = state.item_count();
    let top = state.logical_scroll_top();
    let visible_start = top.item_ix.min(count);
    let mut visible_end = visible_start;
    while visible_end < count && state.item_is_below_viewport(visible_end) == Some(false) {
        visible_end += 1;
    }
    wire::ListScroll {
        visible_start,
        visible_end,
        count,
        is_scrolled: !rests(state, alignment),
        is_following_tail: state.is_following_tail(),
        offset: wire::ListOffset {
            item_ix: top.item_ix,
            offset_in_item: f32::from(top.offset_in_item),
        },
    }
}

fn scroll(list: &mut VariableList, command: &wire::ListCommand) {
    list.reveal = match *command {
        wire::ListCommand::ScrollToEnd => Some(Reveal::End),
        wire::ListCommand::ScrollToRevealItem(index) => Some(Reveal::Item(index)),
        wire::ListCommand::ScrollTo(_) => None,
        wire::ListCommand::SetFollowMode { .. }
        | wire::ListCommand::PauseFollowingTail
        | wire::ListCommand::Reset { .. }
        | wire::ListCommand::Splice { .. }
        | wire::ListCommand::Remeasure { .. } => list.reveal,
    };
    match *command {
        wire::ListCommand::ScrollTo(offset) => list.state.scroll_to(gpui_kit::ListOffset {
            item_ix: offset.item_ix,
            offset_in_item: px(offset.offset_in_item),
        }),
        wire::ListCommand::ScrollToEnd => list.state.scroll_to_end(),
        wire::ListCommand::ScrollToRevealItem(index) => list.state.scroll_to_reveal_item(index),
        wire::ListCommand::SetFollowMode { tail } => list.state.set_follow_mode(if tail {
            FollowMode::Tail
        } else {
            FollowMode::Normal
        }),
        wire::ListCommand::PauseFollowingTail => list.state.pause_following_tail(),
        wire::ListCommand::Reset { .. }
        | wire::ListCommand::Splice { .. }
        | wire::ListCommand::Remeasure { .. } => {}
    }
}

fn apply_commands(
    list: &mut VariableList,
    commands: &[wire::ListCommand],
    trace: Option<ListTrace<'_>>,
    shifts: &mut Shifts,
) {
    for command in commands {
        let count_before = list.state.item_count();
        let before = offset(&list.state);
        let is_of_its_rows = matches!(
            command,
            wire::ListCommand::Reset { .. }
                | wire::ListCommand::Splice { .. }
                | wire::ListCommand::Remeasure { .. }
        );
        if is_of_its_rows {
            list.inferred = None;
        }
        match *command {
            wire::ListCommand::Reset { count } => {
                list.state.reset(count);
                shifts.is_anew = true;
                list.item_count = count;
            }
            wire::ListCommand::Splice { start, end, count } => {
                let current = list.state.item_count();
                let start = start.min(current);
                let end = end.clamp(start, current);
                list.state.splice(start..end, count);
                let is_after_the_last = end == current && count > end - start;
                shifts.follows_a_new_row |= is_after_the_last && list.state.goes_to_its_end();
                shifts.splices.push((start..end, count));
                list.item_count = list.state.item_count();
            }
            wire::ListCommand::Remeasure { start, end } => {
                let count = list.state.item_count();
                let start = start.min(count);
                list.state.remeasure_items(start..end.clamp(start, count));
            }
            wire::ListCommand::ScrollTo(_)
            | wire::ListCommand::ScrollToEnd
            | wire::ListCommand::ScrollToRevealItem(_)
            | wire::ListCommand::SetFollowMode { .. }
            | wire::ListCommand::PauseFollowingTail => scroll(list, command),
        }
        if let Some(trace) = trace {
            trace.command(command, count_before, before, &list.state);
        }
    }
}

fn offset(state: &ListState) -> wire::ListOffset {
    let top = state.logical_scroll_top();
    wire::ListOffset {
        item_ix: top.item_ix,
        offset_in_item: f32::from(top.offset_in_item),
    }
}

#[derive(Clone, Copy)]
struct ListTrace<'a> {
    view: crate::perf::Key,
    path: &'a AuthoredPath,
    revision: u64,
}

impl ListTrace<'_> {
    fn created(self, following_tail: bool, commands: &[wire::ListCommand], state: &ListState) {
        let at = offset(state);
        tracing::debug!(
            target: "ducktape::send_trace",
            stage = "list_created",
            elapsed_us = crate::send_trace::elapsed_us(),
            view = ?self.view,
            path = ?self.path,
            revision = self.revision,
            count = state.item_count(),
            following_tail,
            ?commands,
            item_ix = at.item_ix,
            offset_in_item = at.offset_in_item,
        );
    }

    fn command(
        self,
        command: &wire::ListCommand,
        count_before: usize,
        before: wire::ListOffset,
        state: &ListState,
    ) {
        let at = offset(state);
        tracing::debug!(
            target: "ducktape::send_trace",
            stage = "list_command",
            elapsed_us = crate::send_trace::elapsed_us(),
            view = ?self.view,
            path = ?self.path,
            revision = self.revision,
            ?command,
            count_before,
            count = state.item_count(),
            item_ix_before = before.item_ix,
            offset_in_item_before = before.offset_in_item,
            item_ix = at.item_ix,
            offset_in_item = at.offset_in_item,
        );
    }

    fn count_mismatch(
        self,
        previous_revision: u64,
        host_count: usize,
        before: wire::ListOffset,
        state: &ListState,
    ) {
        let at = offset(state);
        tracing::debug!(
            target: "ducktape::send_trace",
            stage = "list_count_mismatch",
            elapsed_us = crate::send_trace::elapsed_us(),
            view = ?self.view,
            path = ?self.path,
            revision = self.revision,
            previous_revision,
            host_count,
            view_count = state.item_count(),
            item_ix_before = before.item_ix,
            offset_in_item_before = before.offset_in_item,
            item_ix = at.item_ix,
            offset_in_item = at.offset_in_item,
        );
    }

    fn scroll(self, scroll: &wire::ListScroll) {
        tracing::debug!(
            target: "ducktape::send_trace",
            stage = "list_scroll",
            elapsed_us = crate::send_trace::elapsed_us(),
            view = ?self.view,
            path = ?self.path,
            revision = self.revision,
            visible_start = scroll.visible_start,
            visible_end = scroll.visible_end,
            count = scroll.count,
            is_scrolled = scroll.is_scrolled,
            is_following_tail = scroll.is_following_tail,
            item_ix = scroll.offset.item_ix,
            offset_in_item = scroll.offset.offset_in_item,
        );
    }

    fn request(self, rows: std::ops::Range<usize>) {
        tracing::debug!(
            target: "ducktape::send_trace",
            stage = "list_request",
            elapsed_us = crate::send_trace::elapsed_us(),
            view = ?self.view,
            path = ?self.path,
            revision = self.revision,
            start = rows.start,
            end = rows.end,
        );
    }
}

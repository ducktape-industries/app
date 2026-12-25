//! The List node: variable-height rows in a gpui `ListState`. The view
//! sends a window of rows from `range_start`; a row the list needs and does
//! not have is asked for with one `ListRequest` per frame, and a row it has
//! is rendered under the list's own authored path, which ends in the
//! list's id: a list is a scope of its own (`wire::identity`).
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
use super::*;

pub(super) struct VariableList {
    pub(super) state: ListState,
    pub(super) rows: HashMap<usize, std::rc::Rc<wire::Node>>,
    row_offsets: std::rc::Rc<HashMap<usize, u64>>,
    rows_span: u64,
    item_count: usize,
    revision: u64,
    zoom: Option<f32>,
    requested: Option<std::ops::Range<usize>>,
    request_scheduled: bool,
    alignment: ListAlignment,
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
            range_start,
            style,
            interactivity,
            children,
            ..
        } = node
        else {
            unreachable!()
        };
        let key = path.clone();
        let scope = native_id(id);
        let zoom = self.text_scale;
        self.sync_list(node);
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
        let (row_offsets, rows_span) = (list.row_offsets.clone(), list.rows_span);
        let state = list.state.clone();
        let orders = self.rows_walked(row_offsets, rows_span);
        let weak = cx.entity().downgrade();
        let render_key = key.clone();
        let standing = self.standing();
        let request_route = *request_handler;
        let native = gpui_kit::list(state.clone(), move |index, window, cx| {
            weak.update(cx, |this, cx| {
                let list = this.variable_lists.get(&render_key);
                let row = list.and_then(|list| list.rows.get(&index)).cloned();
                let count = list.map_or(0, |list| list.item_count);
                if let Some(row) = row {
                    let parent = std::mem::replace(&mut this.authored_path, render_key.clone());
                    this.next_row = Some((index + 1, count));
                    let element = this.standing_at(&standing, |this| {
                        this.in_row(&orders, index, |this| this.node(&row, window, cx))
                    });
                    this.authored_path = parent;
                    #[cfg(test)]
                    if let Some(list) = this.variable_lists.get_mut(&render_key) {
                        list.lowered.push(index);
                    }
                    return element;
                }
                request_row(this, &render_key, index, request_route, cx);
                div().w_full().h(unsent_row()).into_any_element()
            })
            .unwrap_or_else(|_| div().w_full().h(unsent_row()).into_any_element())
        })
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
        if *sizing == wire::ListSizingBehavior::Infer {
            let cap = cap(&room, window.rem_size());
            let rows = self.inferred_height(&key, *range_start, children, cap, window, cx);
            let (above, below) = scroll_inset;
            room.size.height = Some((rows + above + below).into());
            let weak = cx.entity().downgrade();
            let stale_key = key.clone();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.inferred_stale(&stale_key) {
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
            let reveal_key = key.clone();
            let infers = *sizing == wire::ListSizingBehavior::Infer;
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let height_to_come = infers && this.inferred_stale(&reveal_key);
                    if !height_to_come {
                        this.reveal_in_list(&reveal_key, cx);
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
        let host = host.id(scope.clone()).child(native.size_full());
        let host = self.view_aria(host, node, interactivity, window, cx);
        let rows = super::reached::Rows {
            list: state.clone(),
            moved,
        };
        let rows = Some(std::rc::Rc::new(rows) as std::rc::Rc<dyn gpui_kit::KeyScrolled>);
        let drawn = self.moves_by_keys(host, node, interactivity, rows, window, cx);
        let target = state.scroll_target();
        super::uniform::beside_its_bar(room, drawn, &scope, &state, target, scroll_inset, under)
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum Reveal {
    End,
    Item(usize),
}

#[derive(Clone, Copy)]
struct Inferred {
    width: gpui_kit::Pixels,
    height: gpui_kit::Pixels,
    epoch: u64,
}

impl ViewTree {
    fn inferred_height(
        &mut self,
        key: &AuthoredPath,
        range_start: usize,
        children: &[wire::Node],
        cap: Option<gpui_kit::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Pixels {
        let Some(list) = self.variable_lists.get(key) else {
            return px(0.);
        };
        let width = list.state.viewport_bounds().size.width;
        let held = list.inferred;
        if let Some(held) = held
            && held.width == width
            && held.epoch == self.inferred_epoch
        {
            return held.height;
        }
        let count = list.item_count;
        let mut height = px(0.);
        if width > px(0.) {
            let orders = self.row_orders((range_start..).zip(children.iter()));
            let measured = super::boundary::Lowering::Measured;
            let space = gpui_kit::size(
                gpui_kit::AvailableSpace::Definite(width),
                gpui_kit::AvailableSpace::MinContent,
            );
            for index in 0..count {
                if cap.is_some_and(|cap| height >= cap) {
                    break;
                }
                let list = self.variable_lists.get(key);
                let row = list.and_then(|list| list.rows.get(&index)).cloned();
                height += match row {
                    Some(row) => {
                        let parent = std::mem::replace(&mut self.authored_path, key.clone());
                        self.next_row = Some((index + 1, count));
                        let mut element = self.lowering(measured, |this| {
                            this.in_row(&orders, index, |this| this.node(&row, window, cx))
                        });
                        self.authored_path = parent;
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
                epoch,
            });
        }
        height
    }

    fn inferred_stale(&self, key: &AuthoredPath) -> bool {
        self.variable_lists.get(key).is_some_and(|list| {
            let width = list.state.viewport_bounds().size.width;
            list.inferred
                .is_none_or(|held| held.width != width || held.epoch != self.inferred_epoch)
        })
    }

    pub(super) fn sync_lists(&mut self, root: &wire::Node) {
        let mut lists = vec![root];
        while let Some(node) = lists.pop() {
            self.sync_list(node);
            self.take_rows(node);
            self.sync_uniform_list(node);
            lists.extend(node.children());
        }
    }

    fn take_rows(&mut self, node: &wire::Node) {
        let wire::Node::List {
            path,
            range_start,
            children,
            ..
        } = node
        else {
            return;
        };
        let (trace, revision) = (
            self.perf_key.filter(|_| self.send_trace),
            self.trace_revision,
        );
        let (row_offsets, rows_span) =
            super::boundary::row_offsets((*range_start..).zip(children.iter()));
        let Some(list) = self.variable_lists.get_mut(path) else {
            return;
        };
        let incoming = *range_start..range_start.saturating_add(children.len());
        let mut changed = Vec::new();
        for (index, row) in incoming.clone().zip(children) {
            if list.rows.get(&index).map(|row| &**row) != Some(row) {
                list.rows.insert(index, std::rc::Rc::new(row.clone()));
                changed.push(index);
            }
        }
        list.rows.retain(|index, _| incoming.contains(index));
        list.row_offsets = row_offsets;
        list.rows_span = rows_span;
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
                range_start = *range_start,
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
        for index in changed {
            list.state.remeasure_items(index..index + 1);
        }
        let holds_every_row = list.rows.len() == list.item_count;
        list.state.set_measures_ahead(holds_every_row);
    }

    pub(super) fn sync_list(&mut self, node: &wire::Node) {
        let wire::Node::List {
            path,
            item_count,
            alignment,
            overdraw,
            following_tail,
            revision,
            commands,
            ..
        } = node
        else {
            return;
        };
        let native_alignment = match alignment {
            wire::ListAlignment::Top => ListAlignment::Top,
            wire::ListAlignment::Bottom => ListAlignment::Bottom,
        };
        let zoom = self.text_scale;
        let trace = self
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
                rows: HashMap::new(),
                row_offsets: Default::default(),
                rows_span: 0,
                item_count: *item_count,
                revision: *revision,
                zoom,
                requested: None,
                request_scheduled: false,
                alignment: native_alignment,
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
        if created {
            for command in commands {
                scroll(list, command);
            }
            if let Some(trace) = trace {
                trace.created(*following_tail, commands, &list.state);
            }
        } else if unapplied {
            apply_commands(list, commands, trace);
            list.revision = *revision;
        }
        let count_differs = list.item_count != *item_count;
        if count_differs {
            let host_count = list.item_count;
            let before = offset(&list.state);
            list.state.reset(*item_count);
            list.rows.clear();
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
        self.stand_list_again(path);
    }

    fn reveal_in_list(&mut self, key: &AuthoredPath, cx: &mut Context<Self>) {
        let Some(list) = self.variable_lists.get_mut(key) else {
            return;
        };
        let Some(reveal) = list.reveal.take() else {
            return;
        };
        if list.state.max_offset_for_scrollbar().y > px(0.) {
            return;
        }
        let follows_its_tail = list.state.is_following_tail();
        let item = match reveal {
            Reveal::End if follows_its_tail => {
                return self.reveal_around(key, 0, crate::runtime::Reveal::End, cx);
            }
            Reveal::End => list.item_count.checked_sub(1),
            Reveal::Item(index) => Some(index),
        };
        let Some(row) = item.and_then(|item| list.state.bounds_for_item(item)) else {
            return;
        };
        let row = crate::runtime::Reveal::Row {
            top: f32::from(row.top()),
            bottom: f32::from(row.bottom()),
        };
        self.reveal_around(key, 0, row, cx);
    }

    fn settle_list(&mut self, key: &AuthoredPath, handler: u32, cx: &mut Context<Self>) {
        let trace_view = self.perf_key.filter(|_| self.send_trace);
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

fn request_row(
    tree: &mut ViewTree,
    key: &AuthoredPath,
    index: usize,
    handler: u32,
    cx: &mut Context<ViewTree>,
) {
    let Some(list) = tree.variable_lists.get_mut(key) else {
        return;
    };
    let start = index.min(list.item_count);
    let end = start.saturating_add(1).min(list.item_count);
    list.requested = Some(match list.requested.take() {
        Some(range) => range.start.min(start)..range.end.max(end),
        None => start..end,
    });
    if list.request_scheduled {
        return;
    }
    list.request_scheduled = true;
    let weak = cx.entity().downgrade();
    let key = key.clone();
    cx.defer(move |cx| {
        let _ = weak.update(cx, |this, cx| {
            let trace_view = this.perf_key.filter(|_| this.send_trace);
            let Some(list) = this.variable_lists.get_mut(&key) else {
                return;
            };
            list.request_scheduled = false;
            let Some(range) = list.requested.take() else {
                return;
            };
            if let Some(view) = trace_view {
                ListTrace {
                    view,
                    path: &key,
                    revision: list.revision,
                }
                .request(range.clone());
            }
            cx.emit(wire::Event::ListRequest {
                handler,
                request: wire::ListRequest {
                    start: range.start,
                    end: range.end,
                },
            });
        });
    });
}

fn apply_commands(
    list: &mut VariableList,
    commands: &[wire::ListCommand],
    trace: Option<ListTrace<'_>>,
) {
    for command in commands {
        let count_before = list.state.item_count();
        let before = offset(&list.state);
        match *command {
            wire::ListCommand::Reset { count } => {
                list.state.reset(count);
                list.rows.clear();
                list.item_count = count;
            }
            wire::ListCommand::Splice { start, end, count } => {
                let current = list.state.item_count();
                let start = start.min(current);
                let end = end.clamp(start, current);
                list.state.splice(start..end, count);
                let delta = count as isize - (end - start) as isize;
                list.rows = std::mem::take(&mut list.rows)
                    .into_iter()
                    .filter_map(|(index, row)| {
                        if (start..end).contains(&index) {
                            None
                        } else if index >= end {
                            Some(((index as isize + delta) as usize, row))
                        } else {
                            Some((index, row))
                        }
                    })
                    .collect();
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

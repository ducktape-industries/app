//! The UniformList node: a gpui `uniform_list` whose rows the view sends for a window around what
//! shows, a placeholder standing where a far scroll gets ahead of them; and every list's scroll bar,
//! in a gutter beside its rows, or over their edge where a finger scrolls.
use super::*;
use crate::render::native_id;
use gpui_kit::UniformListDecoration;
use std::ops::Range;

const PLACEHOLDER_HEIGHT: f32 = 24.;

pub(super) struct UniformListHostState {
    pub(super) route: u32,
    pub(super) revision: Option<u64>,
    pub(super) count: usize,
    pub(super) scroll: gpui_kit::UniformListScrollHandle,
    pub(super) requested: Option<Range<usize>>,
    observed: Option<(usize, bool, Option<bool>)>,
}

impl UniformListHostState {
    fn new(route: u32, count: usize) -> Self {
        Self {
            route,
            revision: None,
            count,
            scroll: gpui_kit::UniformListScrollHandle::new(),
            requested: None,
            observed: None,
        }
    }
}

struct RangeObserver {
    tree: gpui_kit::WeakEntity<ViewTree>,
    path: Vec<wire::ElementIdWire>,
    route: u32,
    scroll: gpui_kit::UniformListScrollHandle,
}

impl UniformListDecoration for RangeObserver {
    fn compute(
        &self,
        visible: Range<usize>,
        _bounds: Bounds<Pixels>,
        _scroll_offset: Point<Pixels>,
        item_height: Pixels,
        item_count: usize,
        _window: &mut Window,
        app: &mut App,
    ) -> AnyElement {
        let start = visible.start.min(item_count);
        let end = visible.end.min(item_count);
        let range = start..end;
        let scrollable = self.scroll.is_scrollable();
        let scrolled_to_end = self.scroll.is_scrolled_to_end();
        let _ = self.tree.update(app, |tree, cx| {
            let Some(state) = tree.uniform_lists.get_mut(&self.path) else {
                return;
            };
            if !range.is_empty() && state.requested.as_ref() != Some(&range) {
                state.requested = Some(range.clone());
                cx.emit(wire::Event::UniformListRange {
                    path: self.path.clone(),
                    route: self.route,
                    start: range.start as u32,
                    end: range.end as u32,
                    item_height: f32::from(item_height),
                });
            }
            let native = self.scroll.0.borrow();
            let top_index = native
                .deferred_scroll_to_item
                .as_ref()
                .map(|request| request.item_index)
                .unwrap_or_else(|| native.base_handle.logical_scroll_top().0)
                .min(item_count.saturating_sub(1));
            drop(native);
            let observed = (top_index, scrollable, scrolled_to_end);
            if state.observed != Some(observed) {
                state.observed = Some(observed);
                cx.emit(wire::Event::UniformListState {
                    path: self.path.clone(),
                    route: self.route,
                    top_index: top_index as u32,
                    scrollable,
                    scrolled_to_end,
                });
            }
        });
        div().into_any_element()
    }
}

pub(super) fn room(list: &mut gpui_kit::StyleRefinement) -> gpui_kit::StyleRefinement {
    use std::mem::take;
    gpui_kit::StyleRefinement {
        display: list
            .display
            .take_if(|display| *display == gpui_kit::Display::None),
        visibility: list.visibility.take(),
        opacity: list.opacity.take(),
        position: list.position.take(),
        inset: take(&mut list.inset),
        size: take(&mut list.size),
        min_size: take(&mut list.min_size),
        max_size: take(&mut list.max_size),
        aspect_ratio: list.aspect_ratio.take(),
        margin: take(&mut list.margin),
        align_self: list.align_self.take(),
        flex_basis: list.flex_basis.take(),
        flex_grow: list.flex_grow.take(),
        flex_shrink: list.flex_shrink.take(),
        grid_location: list.grid_location.take(),
        ..Default::default()
    }
}

/// A list's scroll handle as its bar sees it: the content less the padding the bar runs beside.
#[derive(Clone)]
pub(super) struct Inset<H> {
    pub(super) handle: H,
    pub(super) height: Pixels,
}

impl<H: gpui_base::ScrollbarHandle> gpui_base::ScrollbarHandle for Inset<H> {
    fn viewport_bounds(&self) -> gpui_kit::Bounds<Pixels> {
        self.handle.viewport_bounds()
    }

    fn offset(&self) -> gpui_kit::Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: gpui_kit::Point<Pixels>) {
        self.handle.set_offset(offset)
    }

    fn content_size(&self) -> gpui_kit::Size<Pixels> {
        let content = self.handle.content_size();
        gpui_kit::size(content.width, content.height - self.height)
    }

    fn start_drag(&self) {
        self.handle.start_drag()
    }

    fn end_drag(&self) {
        self.handle.end_drag()
    }
}

fn moves_sideways_with_parent(tree: &ViewTree) -> bool {
    use gpui_base::ScrollbarAxis::{Both, Horizontal};
    let path = &tree.authored_path;
    (tree.layer_from..path.len()).rev().any(|end| {
        tree.scrolls
            .get(&path[..end])
            .is_some_and(|parent| matches!(parent.axis, Horizontal | Both))
    })
}

fn at_visible_right(gutter: Stateful<Div>, width: Pixels) -> AnyElement {
    canvas(
        move |bounds, window, cx| {
            let edge = window.content_mask().bounds.right();
            let right = bounds.right().min(edge.max(bounds.left() + width));
            let origin = point(right - width, bounds.top());
            let room = size(width, bounds.size.height);
            let mut gutter = gutter.h(room.height).into_any_element();
            gutter.prepaint_as_root(origin, room.into(), window, cx);
            gutter
        },
        |_, mut gutter, window, cx| gutter.paint(window, cx),
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

pub(super) fn beside_its_bar(
    tree: &ViewTree,
    room: gpui_kit::StyleRefinement,
    list: impl IntoElement,
    list_id: &ElementId,
    (scroll, target): (
        &(impl gpui_base::ScrollbarHandle + Clone),
        gpui_kit::ScrollTargetId,
    ),
    scroll_inset: (Pixels, Pixels),
    under: Pixels,
) -> gpui_kit::Div {
    let wheel = scroll.clone();
    let (above, below) = scroll_inset;
    let ranged = Inset {
        handle: scroll.clone(),
        height: above + below,
    };
    let track = div().relative().flex_1().child(
        super::layout::bar(&ranged, gpui_base::ScrollbarAxis::Vertical).viewport_from_layout(),
    );
    let width = gpui_kit::component::scroll::Scrollbar::width();
    let gutter = div()
        .id(host_id(format!("gutter-{list_id:?}")))
        .w(width)
        .flex()
        .flex_col()
        .pt(above)
        .pb(below)
        .child(track);
    let gutter = match crate::contract::os().facts().touch_first {
        true if moves_sideways_with_parent(tree) => at_visible_right(gutter, width),
        true => gutter
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .into_any_element(),
        false => gutter
            .relative()
            .flex_none()
            .child(super::wheel::turns(move |top, _| {
                Some(super::wheel::offer(target, top, &wheel))
            }))
            .into_any_element(),
    };
    let mut row = div();
    *row.style() = room;
    row.style().display.get_or_insert(gpui_kit::Display::Flex);
    if under == px(0.) {
        return row.child(list).child(gutter);
    }
    let goes_on = div().absolute().inset_0().bottom(-under).flex();
    row.relative().child(goes_on.child(list).child(gutter))
}

/// The bar of a list whose rows go on past its side, over its foot and up to the gutter, and the room
/// that takes: the list's last row can be scrolled clear of it.
fn over_its_foot(
    list_id: &ElementId,
    scroll: &(impl gpui_base::ScrollbarHandle + Clone),
) -> (gpui_kit::Div, Pixels) {
    let gutter = gpui_kit::component::scroll::Scrollbar::width();
    let room = match crate::contract::os().facts().touch_first {
        true => px(0.),
        false => gutter,
    };
    let bar = super::layout::bar(scroll, gpui_base::ScrollbarAxis::Horizontal);
    let track = div()
        .id(host_id(format!("across-{list_id:?}")))
        .relative()
        .size_full()
        .child(bar.viewport_from_layout());
    let lies = div().absolute().inset_0().right(room).child(track);
    (lies, room)
}

impl ViewTree {
    pub(super) fn sync_uniform_list(
        &mut self,
        node: &wire::Node,
        asked: Option<&wire::list::UniformListScrollRequest>,
    ) {
        let wire::Node::UniformList {
            path,
            route,
            count,
            revision,
            ..
        } = node
        else {
            return;
        };
        let state = self
            .uniform_lists
            .entry(path.clone())
            .or_insert_with(|| UniformListHostState::new(*route, *count));
        if state.route != *route {
            state.route = *route;
            state.revision = None;
            state.requested = None;
            state.observed = None;
        }
        state.count = *count;
        let applied = state.revision.replace(*revision) == Some(*revision);
        let Some(request) = asked.filter(|_| !applied) else {
            return;
        };
        let scroll = state.scroll.clone();
        self.told_where(path);
        let strategy = match request.strategy {
            wire::list::UniformListScrollStrategy::Top => gpui_kit::ScrollStrategy::Top,
            wire::list::UniformListScrollStrategy::Center => gpui_kit::ScrollStrategy::Center,
            wire::list::UniformListScrollStrategy::Bottom => gpui_kit::ScrollStrategy::Bottom,
            wire::list::UniformListScrollStrategy::Nearest => gpui_kit::ScrollStrategy::Nearest,
        };
        if request.strict {
            scroll.scroll_to_item_strict_with_offset(request.index, strategy, request.offset);
        } else {
            scroll.scroll_to_item_with_offset(request.index, strategy, request.offset);
        }
    }

    pub(super) fn uniform_list(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::UniformList {
            id,
            path,
            route,
            style,
            interactivity,
            count,
            measure_index,
            sizing,
            horizontal_sizing,
            y_flipped,
            scroll_request,
            ..
        } = node
        else {
            unreachable!()
        };
        self.sync_uniform_list(node, scroll_request.as_ref());
        let count = *count;
        let (level, listed) = (self.rows_level(), self.listed());
        let Some(state) = self.uniform_lists.get_mut(path) else {
            return div().into_any_element();
        };
        let measure_index = (*measure_index).min(count.saturating_sub(1));
        let native_id = native_id(id);
        let scroll = state.scroll.clone();

        let standing = self.standing();
        let weak = cx.entity().downgrade();
        let mut list =
            gpui_kit::uniform_list(native_id.clone(), count, move |range, window, app| {
                let start = range.start.min(count);
                let end = range.end.min(count);
                let range = start..end;
                weak.update(app, |tree, cx| {
                    let held = listed.tree(tree);
                    let list = listed.in_it(&held);
                    tree.drawn_in(&listed, |tree| {
                        tree.standing_at(&standing, |tree| {
                            let rows = range.clone().map(|index| {
                                let row = list.and_then(|list| variable_list::row(list, index));
                                let Some(row) = row else {
                                    return div().h(px(PLACEHOLDER_HEIGHT)).into_any_element();
                                };
                                tree.next_row = Some((index + 1, count));
                                let row =
                                    tree.in_row(&level, index, |tree| tree.node(row, window, cx));
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .child(row)
                                    .into_any_element()
                            });
                            rows.collect()
                        })
                    })
                })
                .unwrap_or_else(|_| {
                    range
                        .map(|_| div().h(px(PLACEHOLDER_HEIGHT)).into_any_element())
                        .collect()
                })
            })
            .with_width_from_item((count > 0).then_some(measure_index))
            .with_sizing_behavior(match sizing {
                wire::list::UniformListSizing::Infer => ListSizingBehavior::Infer,
                wire::list::UniformListSizing::Auto => ListSizingBehavior::Auto,
            })
            .with_horizontal_sizing_behavior(match horizontal_sizing {
                wire::list::UniformListHorizontalSizing::FitList => {
                    gpui_kit::ListHorizontalSizingBehavior::FitList
                }
                wire::list::UniformListHorizontalSizing::Unconstrained => {
                    gpui_kit::ListHorizontalSizingBehavior::Unconstrained
                }
            })
            .track_scroll(&scroll)
            .y_flipped(*y_flipped)
            .with_decoration(RangeObserver {
                tree: cx.entity().downgrade(),
                path: path.clone(),
                route: *route,
                scroll: scroll.clone(),
            });
        self.stand_scroller_again(path);
        let mut style = Arc::unwrap_or_clone(self.style(*style));
        let room = room(&mut style);
        let under = self.goes_under(path);
        let goes_sideways = matches!(
            horizontal_sizing,
            wire::list::UniformListHorizontalSizing::Unconstrained
        );
        let across = goes_sideways.then(|| over_its_foot(&native_id, &scroll));
        let (across, foot) = across.unzip();
        let clear = under + foot.unwrap_or_default();
        super::screen::end_clear_of(&mut style, clear, window.rem_size());
        *list.style() = style;
        let list = list
            .flex_grow(1.)
            .flex_shrink(1.)
            .min_w_0()
            .id(native_id.clone());
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        let list = self.view_aria(list, node, interactivity, window, cx);
        let list = self.moves_by_keys(list, node, interactivity, None, window, cx);
        beside_its_bar(
            self,
            room,
            list,
            &native_id,
            (&scroll, scroll.scroll_target()),
            (px(0.), under),
            under,
        )
        .children(across)
        .into_any_element()
    }
}

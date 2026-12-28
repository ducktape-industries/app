//! Whether a view's last drawing is right at another size than it was drawn at, or elsewhere in a device
//! pixel, where the edges in it are snapped otherwise. The layout says where each element in the view
//! lies now, and each element what it shows of its box. Where every box that is shown went the same way,
//! the drawing is taken there whole; a box that shows nothing is put where the layout has it, with what
//! is over all of it: its ground and its border, its hitbox and its node of the accessibility tree.

use super::{HitboxId, Pixels, Window, reuse::LastDrawing, reuse::PrepaintInputs};
use crate::{Bounds, LayoutId, Point, Size, key_dispatch::DispatchNodeId};
use accesskit::NodeId;
use gpui_util::collections::FxHashMap;
use std::ops::Range;

/// What an element shows of the box the layout gives it, beside what the elements in it show of theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shows {
    /// Nothing: it would draw the same in any other box. A hitbox over the whole box follows it, and so
    /// do the background and the border that its style paints.
    #[default]
    Nothing,
    /// Where it begins: all it draws, and all it lays out by itself, goes from there and is the same
    /// however far the box reaches.
    Place,
    /// Where it begins and how far it reaches.
    Box,
}

/// The box of an element, where the frame has it.
#[derive(Clone, Copy)]
pub(crate) struct LaidBox {
    pub(crate) id: LayoutId,
    pub(crate) bounds: Bounds<Pixels>,
    /// How far that is from where the layout has it.
    offset: Point<Pixels>,
    /// It was laid out by itself, and stands where the element around it put it.
    is_apart: bool,
    shows: Shows,
    /// Its style painted a background or a border over all of it.
    has_ground: bool,
    /// The hitbox over all of it, if there is one.
    hitbox: Option<HitboxId>,
    told_as: Option<NodeId>,
}

/// How a drawing is taken into a frame from the one before.
#[derive(Clone, Default)]
pub(crate) struct Taking {
    /// How far everything it shows goes.
    pub(crate) by: Point<Pixels>,
    /// How far of that the layout has no part in.
    pub(crate) offset: Point<Pixels>,
    /// Where the box of each of its nodes is now, if it does not go along. None at all where the view
    /// is laid out as it was.
    pub(crate) boxes: Vec<Option<Bounds<Pixels>>>,
}

/// The boxes that did not go along with the drawing they are in, by what is over them.
#[derive(Default)]
pub(crate) struct Refitted {
    pub(super) grounds: FxHashMap<LayoutId, Bounds<Pixels>>,
    pub(super) hitboxes: FxHashMap<HitboxId, Bounds<Pixels>>,
    pub(super) told: FxHashMap<NodeId, Bounds<Pixels>>,
}

/// Goes through the nodes of a view in order, and tells which lie in an element that was laid out by
/// itself.
#[derive(Default)]
pub(crate) struct Apart(Option<usize>);

impl Apart {
    pub(crate) fn holds(
        &mut self,
        node: usize,
        parent: Option<usize>,
        laid: Option<&LaidBox>,
    ) -> bool {
        let has_left = |root: usize| parent.is_none_or(|parent| parent < root);
        self.0 = self.0.filter(|root| !has_left(*root));
        let begins = laid.is_some_and(|laid| laid.is_apart);
        self.0 = self.0.or(begins.then_some(node));
        self.0.is_some()
    }

    fn begins_at(&self, node: usize) -> bool {
        self.0 == Some(node)
    }
}

impl LaidBox {
    /// The box as a drawing is taken with it. One laid out by itself has its place from what was drawn
    /// around it, and no part of that from the layout.
    pub(crate) fn taken(self, taking: &Taking, node: usize, is_apart: bool) -> Self {
        let now = taking.boxes.get(node).copied().flatten();
        Self {
            bounds: now.unwrap_or(self.bounds + taking.by),
            offset: self.offset + if is_apart { taking.by } else { taking.offset },
            ..self
        }
    }

    pub(crate) fn offset(&self) -> Point<Pixels> {
        self.offset
    }

    /// Whether something lies over all of it, wherever it is.
    fn is_under_something(&self) -> bool {
        self.has_ground || self.hitbox.is_some()
    }

    pub(crate) fn shows_more(&mut self, shows: Shows) {
        self.shows = self.shows.max(shows);
    }
}

impl Refitted {
    /// Takes in those among `boxes`, which were taken so. The view had `first` boxes before them.
    pub(crate) fn takes_in(
        &mut self,
        boxes: impl Iterator<Item = Option<LaidBox>>,
        taking: &Taking,
        first: usize,
    ) {
        let boxes = boxes.zip(taking.boxes.iter().skip(first));
        let boxes = boxes.filter_map(|(laid, now)| laid.filter(|_| now.is_some()));
        for laid in boxes {
            let ground = laid.has_ground.then_some((laid.id, laid.bounds));
            self.grounds.extend(ground);
            let hitbox = laid.hitbox.map(|hitbox| (hitbox, laid.bounds));
            self.hitboxes.extend(hitbox);
            let told = laid.told_as.map(|node| (node, laid.bounds));
            self.told.extend(told);
        }
    }
}

impl Window {
    /// Says that the element now prepainted or painted shows this much of its box, for one that tells
    /// it only as it is drawn. See [`Element::shows`](crate::Element::shows).
    pub fn shows(&self, shows: Shows) {
        let shown = &self.reuse.shows;
        shown.set(shown.get().max(shows));
    }

    /// Begins to prepaint the element of the node that is active now.
    pub(crate) fn begin_box(
        &mut self,
        id: LayoutId,
        bounds: Bounds<Pixels>,
        is_apart: bool,
        told_as: Option<NodeId>,
    ) -> Shows {
        let offset = self.pixel_snap_point(self.element_offset());
        self.next_frame.dispatch_tree.set_laid(LaidBox {
            id,
            bounds,
            offset,
            is_apart,
            shows: Shows::Nothing,
            has_ground: false,
            hitbox: None,
            told_as,
        });
        self.begin_shows()
    }

    /// Begins to tell what one element shows, and answers what the one around it has shown by now.
    pub(crate) fn begin_shows(&self) -> Shows {
        self.reuse.shows.take()
    }

    pub(crate) fn end_box(&mut self, node: DispatchNodeId, shown_around: Shows) {
        let shown = self.reuse.shows.replace(shown_around);
        self.next_frame.dispatch_tree.shown(node, shown);
    }

    /// The element now painted, for what its style paints over all of `bounds` to follow its box. None
    /// where they are not its box: then it shows that it was given them.
    pub(crate) fn takes_ground(&mut self, bounds: Bounds<Pixels>) -> Option<LayoutId> {
        let laid = self.next_frame.dispatch_tree.active_laid();
        let Some(laid) = laid.filter(|laid| laid.bounds == bounds) else {
            self.shows(Shows::Box);
            return None;
        };
        laid.has_ground = true;
        Some(laid.id)
    }

    /// Has `hitbox` follow the box of the element now prepainted, if it is over all of it. Where it is
    /// not, or another is, only the element knows how it came by it. One with no room in it is under no
    /// pointer, wherever it is.
    pub(super) fn takes_hitbox(&mut self, hitbox: HitboxId, bounds: Bounds<Pixels>) {
        let laid = self.next_frame.dispatch_tree.active_laid();
        match laid.filter(|laid| laid.bounds == bounds && laid.hitbox.is_none()) {
            Some(laid) => laid.hitbox = Some(hitbox),
            None if bounds.is_empty() => {}
            None => self.shows(Shows::Box),
        }
    }

    /// Has `last` be the drawing of a view that has the size it is given `now` and lies as far into a
    /// device pixel, where nothing it shows tells that from what it was drawn at. False where the view
    /// has to be drawn.
    pub(super) fn fit(&mut self, last: &mut LastDrawing, now: &PrepaintInputs) -> bool {
        let tree = &self.rendered_frame.dispatch_tree;
        // One that is taken around the views in it has to know where they lie now.
        let has_its_size = last.inner.is_empty() && last.has_the_size_of(now);
        let Some(root) = tree.laid(last.first_node()).copied() else {
            return has_its_size;
        };
        let offset = now.offset() - root.offset;
        last.taking.offset = offset;
        if last.stood_at() == root.bounds && has_its_size && last.is_laid_alike(now) {
            return true;
        }
        if root.is_apart || last.goes_by_its_place() {
            return has_its_size;
        }
        let nodes = last.nodes();
        let Some((boxes, by)) = self.boxes_now(&nodes, offset, now, last) else {
            return false;
        };
        let nodes = nodes.into_iter().flatten();
        let by = by.unwrap_or(now.at - root.bounds.origin);
        let tree = &self.rendered_frame.dispatch_tree;
        let is_under = |node: usize| tree.laid(node).is_some_and(LaidBox::is_under_something);
        let under = nodes.clone().zip(&boxes);
        let under = under.filter_map(|(node, now)| now.filter(|_| is_under(node)));
        let reaches = under.reduce(|around, now| around.union(&now));
        let stays = |(node, now): (usize, Option<Bounds<Pixels>>)| {
            let laid = tree.laid(node)?;
            now.filter(|now| *now != laid.bounds + by)
        };
        let boxes = nodes.zip(boxes).map(stays).collect::<Vec<_>>();
        last.takes(by, boxes, reaches, now);
        true
    }

    /// Where the layout has the box of each of `nodes` now, and how far those that are shown went. None
    /// where the view would be drawn otherwise: they did not all go the same way, one of them has another
    /// size, or a measured element among them holds other lines than it was drawn by. What the box of a
    /// view shows that `last` is taken around, that view tells itself.
    fn boxes_now(
        &mut self,
        nodes: &[Range<usize>],
        offset: Point<Pixels>,
        now: &PrepaintInputs,
        last: &mut LastDrawing,
    ) -> Option<(Vec<Option<Bounds<Pixels>>>, Option<Point<Pixels>>)> {
        let scale_factor = self.scale_factor();
        let whole = |side: Pixels| (side.0 * scale_factor).round() as i32;
        let tree = &self.rendered_frame.dispatch_tree;
        let layout = self.layout_engine.as_mut()?;
        let mut boxes = Vec::with_capacity(nodes.iter().map(Range::len).sum());
        let runs = nodes.iter().enumerate().flat_map(|(at, run)| {
            let ends_at_inner = at + 1 < nodes.len();
            let is_inner = move |node: usize| ends_at_inner && node + 1 == run.end;
            run.clone().map(move |node| (node, is_inner(node)))
        });
        let mut by = None::<Point<Pixels>>;
        let mut apart = Apart::default();
        for (node, is_inner) in runs {
            let (laid, parent) = (tree.laid(node), tree.parent(node));
            if apart.holds(node, parent, laid) {
                if is_inner {
                    return None;
                }
                let around = parent.and_then(|parent| tree.laid(parent));
                let is_put = around.is_some_and(|around| around.shows != Shows::Nothing);
                if apart.begins_at(node) && !is_put {
                    return None;
                }
                boxes.push(None);
                continue;
            }
            let Some(laid) = laid else {
                boxes.push(None);
                continue;
            };
            let lies = layout.lies_at(laid.id, scale_factor)?;
            last.takes_in_between(layout.is_between_pixels(laid.id, now.into_pixel()));
            let bounds = lies + laid.offset + offset;
            if laid.shows != Shows::Nothing && !is_inner {
                let went = bounds.origin - laid.bounds.origin;
                let by = by.get_or_insert(went).map(whole);
                let is_as_long =
                    |is: Size<Pixels>, was: Size<Pixels>| is.map(whole) == was.map(whole);
                let is_shown_alike =
                    laid.shows == Shows::Place || is_as_long(bounds.size, laid.bounds.size);
                if by != went.map(whole) || !is_shown_alike || layout.answered_anew(laid.id) {
                    return None;
                }
            }
            boxes.push(Some(bounds));
        }
        Some((boxes, by))
    }
}

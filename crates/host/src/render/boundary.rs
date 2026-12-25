//! The owners of a view's tree: each container the view names, each overlay and each list below the
//! root, outside an open layer, is a gpui view of its own, and so is each node that goes on moving,
//! wherever it stands. What changes notifies the owner it stands in, and gpui draws that one alone.

use super::moving::Recoloured;
use super::*;
use crate::runtime::Touched;
use gpui_kit::{EntityId, WeakEntity};
use std::cell::{Cell, RefCell, RefMut};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

#[derive(Clone, Debug)]
pub(super) struct Place {
    index: Vec<u32>,
    pre: Rc<Cell<u64>>,
    size: u64,
    view: Option<Entity<Boundary>>,
    owned: Weak<RefCell<Owned>>,
}

/// The owners of a tree by path, and what of it lies over the rest wherever it stands.
#[derive(Default)]
pub(super) struct Places {
    pub(super) owners: HashMap<AuthoredPath, Place>,
    unnamed: HashMap<AuthoredPath, Vec<Place>>,
    nth: HashMap<u64, usize>,
    pub(super) layered: bool,
    pub(super) sheet: bool,
    covers: usize,
    frames: HashMap<AuthoredPath, usize>,
}

/// What a node's drawing takes from the nodes around it.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Inherited {
    row: Option<(usize, usize)>,
    unselected: bool,
    faded: bool,
    sizing: Option<(wire::HoldAxis, f32)>,
    recoloured: Recoloured,
    within: super::hush::Within,
    unseen: bool,
    layer_from: usize,
}

/// A node drawn by a scroller's place (`wire::Scroll`), and the share of its pose it had.
pub(super) struct Follows {
    pub(super) at: AuthoredPath,
    pub(super) scroll: wire::Scroll,
    pub(super) share: f32,
}

/// A node that takes the keys for the rows inside it.
#[derive(Clone)]
pub(super) struct Composite {
    pub(super) at: AuthoredPath,
    pub(super) handle: FocusHandle,
    pub(super) along_a_line: bool,
}

/// What an owner's drawing holds of its tree's state, for as long as gpui keeps the drawing.
#[derive(Default)]
pub(super) struct Owned {
    view: Option<EntityId>,
    pub(super) played: super::moving::Played,
    pub(super) links: HashSet<AuthoredPath>,
    pub(super) claims: HashSet<AuthoredPath>,
    pub(super) composites: Vec<Composite>,
    pub(super) row_holders: Vec<(AuthoredPath, bool)>,
    pub(super) consumers: Vec<super::interactivity::Consumer>,
    pub(super) pictures: HashSet<u64>,
    pub(super) code: HashSet<super::code::Key>,
    pub(super) sideways: Vec<super::SidewaysDrag>,
    pub(super) pinched: Vec<Bounds<Pixels>>,
    pub(super) frames: Vec<Rc<super::embedded::Drawn>>,
    pub(super) floating: Option<Rc<super::floating::Floating>>,
    pub(super) draws_by_fields_that_float: bool,
    pub(super) placed_in_an_outer_layer: bool,
    pub(super) slides: bool,
    pub(super) follows: Vec<Follows>,
    /// Each voice it follows, and whether that one spoke as it was drawn.
    pub(super) voices: Vec<(wire::methods::LiveTrack, bool)>,
}

pub(super) type Holds = Rc<RefCell<Owned>>;

impl Owned {
    fn begin(&mut self) {
        *self = Self {
            view: self.view,
            played: std::mem::take(&mut self.played),
            ..Default::default()
        };
        self.played.begin();
    }
}

/// Where a node stands in the order its tree is walked, whatever came before its owner since.
#[derive(Clone)]
pub(super) struct Order {
    tree: u64,
    owner: Rc<Cell<u64>>,
    at: u64,
}

impl Order {
    pub(super) fn now(&self) -> u64 {
        self.tree | (self.owner.get() + self.at)
    }
}

/// Which nodes a walk lowers itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Lowering {
    /// Those down to the next owners, which lower the rest.
    #[default]
    ToOwners,
    /// Every one: a tree the frame no longer holds.
    Whole,
    /// Every one, for its size alone.
    Measured,
}

/// The owner a row stands in, for a list that builds its rows as gpui lays it out. It keeps that
/// owner's drawing, so what outlives one takes it by `while_drawn`.
#[derive(Clone)]
pub(super) struct Standing {
    owned: Holds,
    pre: Rc<Cell<u64>>,
    faded: bool,
    recoloured: Recoloured,
}

impl Standing {
    pub(super) fn drags_sideways(&self, drag: Option<super::SidewaysDrag>) {
        self.owned.borrow_mut().sideways.extend(drag);
    }

    pub(super) fn hears_pinches(&self, over: Option<Bounds<Pixels>>) {
        self.owned.borrow_mut().pinched.extend(over);
    }

    pub(super) fn while_drawn(self) -> impl Fn() -> Option<Self> + use<> {
        let Self {
            owned,
            pre,
            faded,
            recoloured,
        } = self;
        let owned = Rc::downgrade(&owned);
        move || {
            Some(Self {
                owned: owned.upgrade()?,
                pre: pre.clone(),
                faded,
                recoloured: recoloured.clone(),
            })
        }
    }
}

/// An owner. A node is one by what it is, never by what it holds now: gpui files state under it.
pub(super) struct Boundary {
    tree: WeakEntity<ViewTree>,
    key: AuthoredPath,
    nth: Option<usize>,
    inherited: Inherited,
    #[cfg(test)]
    pub(super) renders: u64,
}

impl Render for Boundary {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let tree = self.tree.clone();
        tree.update(cx, |tree, cx| tree.draw_boundary(self, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

fn owns(node: &wire::Node) -> bool {
    match node {
        wire::Node::Container(view_wire::ContainerNode { id, .. }) => id.is_some(),
        wire::Node::Overlay { .. } => true,
        wire::Node::List { .. } | wire::Node::UniformList { .. } => true,
        _ => false,
    }
}

pub(super) fn floats(node: &wire::Node, child_at: usize) -> bool {
    match node {
        wire::Node::Overlay { .. } => child_at > 0,
        wire::Node::Sheet { .. } | wire::Node::Deferred { .. } | wire::Node::Anchored { .. } => {
            true
        }
        _ => false,
    }
}

fn layers(node: &wire::Node) -> bool {
    match node {
        wire::Node::Overlay { children, .. } => children.len() > 1,
        wire::Node::Sheet { .. } | wire::Node::Deferred { .. } | wire::Node::Anchored { .. } => {
            true
        }
        _ => false,
    }
}

fn covers(node: &wire::Node) -> bool {
    match node {
        wire::Node::Overlay {
            label, children, ..
        } => named_overlay(label, children),
        wire::Node::Sheet { .. } => true,
        _ => false,
    }
}

impl Place {
    fn is_drawn(&self) -> bool {
        self.owned.strong_count() > 0
    }

    fn drawn(&self) -> Option<EntityId> {
        self.view
            .as_ref()
            .filter(|_| self.is_drawn())
            .map(Entity::entity_id)
    }
}

pub(super) fn numbers(node: &wire::Node) -> u64 {
    let takes_one = matches!(
        node,
        wire::Node::Container(_)
            | wire::Node::Text(_)
            | wire::Node::RichText { .. }
            | wire::Node::Image { .. }
            | wire::Node::Svg { .. }
    );
    let below = (node.children().iter().enumerate())
        .filter(|(at, child)| {
            let row = wire::identity::row(node, *at);
            wire::identity::segment(child.identity().cloned(), row).is_none()
        })
        .map(|(_, child)| numbers(child));
    u64::from(takes_one) + below.sum::<u64>()
}

impl Places {
    fn at(&self, path: &AuthoredPath, nth: Option<usize>) -> Option<&Place> {
        match nth {
            Some(nth) => self.unnamed.get(path)?.get(nth),
            None => self.owners.get(path),
        }
    }

    fn at_mut(&mut self, path: &AuthoredPath, nth: Option<usize>) -> Option<&mut Place> {
        match nth {
            Some(nth) => self.unnamed.get_mut(path)?.get_mut(nth),
            None => self.owners.get_mut(path),
        }
    }

    fn drawn(&self) -> impl Iterator<Item = EntityId> {
        let unnamed = self.unnamed.values().flatten();
        (self.owners.values().chain(unnamed)).filter_map(Place::drawn)
    }

    pub(super) fn over_the_rest(&self) -> (bool, bool, usize) {
        (self.layered, self.sheet, self.covers)
    }

    pub(super) fn covered(&self) -> bool {
        self.covers > 0
    }

    pub(super) fn covers_frame(&self, frame: &AuthoredPath) -> bool {
        (self.frames.get(frame)).is_some_and(|stands_in| *stands_in != self.covers)
    }

    pub(super) fn of(root: &wire::Node, was: &Self) -> Self {
        struct Walk<'a> {
            path: AuthoredPath,
            index: Vec<u32>,
            pre: u64,
            was: &'a Places,
            found: Places,
            shared: HashSet<AuthoredPath>,
        }
        fn walk(
            node: &wire::Node,
            row: Option<usize>,
            under: bool,
            stands_in: usize,
            at: &mut Walk,
        ) {
            let entered = enter_scope(node, row, &mut at.path);
            let pre = at.pre;
            at.pre += 1;
            at.found.layered |= layers(node);
            at.found.sheet |= matches!(node, wire::Node::Sheet { .. });
            if matches!(node, wire::Node::Embed { .. }) {
                at.found.frames.insert(at.path.clone(), stands_in);
            }
            for (child_at, child) in node.children().iter().enumerate() {
                at.index.push(child_at as u32);
                let row = wire::identity::row(node, child_at);
                let floats = floats(node, child_at);
                let stands_in = match covers(node) && floats {
                    true => {
                        at.found.covers += 1;
                        at.found.covers
                    }
                    false => stands_in,
                };
                walk(child, row, under || floats, stands_in, at);
                at.index.pop();
            }
            let below = !under && !at.index.is_empty();
            let goes_on = super::moving::goes_on(node);
            let unnamed = goes_on && !entered;
            let is_owner = goes_on || below && owns(node);
            if is_owner {
                let nth = unnamed.then(|| at.found.unnamed.get(&at.path).map_or(0, Vec::len));
                let was = at.was.at(&at.path, nth);
                let place = Place {
                    index: at.index.clone(),
                    pre: was.map(|was| was.pre.clone()).unwrap_or_default(),
                    size: at.pre - pre,
                    view: was.and_then(|was| was.view.clone()),
                    owned: was.map(|was| was.owned.clone()).unwrap_or_default(),
                };
                place.pre.set(pre);
                let path = at.path.clone();
                match nth {
                    Some(nth) => {
                        at.found.unnamed.entry(path).or_default().push(place);
                        at.found.nth.insert(pre, nth);
                    }
                    None => {
                        if at.found.owners.insert(path, place).is_some() {
                            at.shared.insert(at.path.clone());
                        }
                    }
                }
            }
            if entered {
                at.path.pop();
            }
        }
        let mut at = Walk {
            path: Vec::new(),
            index: Vec::new(),
            pre: 0,
            was,
            found: Self::default(),
            shared: HashSet::new(),
        };
        walk(root, None, false, 0, &mut at);
        let Walk {
            mut found, shared, ..
        } = at;
        found.owners.retain(|key, _| !shared.contains(key));
        found
    }
}

fn subtree(node: &wire::Node) -> u64 {
    1 + node.children().iter().map(subtree).sum::<u64>()
}

/// Where each row of a list stands in the order its tree is walked: the list's place, and each
/// row's offset from it.
pub(super) struct RowOrders {
    base: u64,
    offsets: Rc<HashMap<usize, u64>>,
}

pub(super) fn row_offsets<'a>(
    rows: impl IntoIterator<Item = (usize, &'a wire::Node)>,
) -> (Rc<HashMap<usize, u64>>, u64) {
    let mut offsets = HashMap::new();
    let mut span = 0;
    for (index, row) in rows {
        offsets.insert(index, span);
        span += subtree(row);
    }
    (Rc::new(offsets), span)
}

fn at<'a>(root: &'a wire::Node, index: &[u32]) -> Option<&'a wire::Node> {
    index
        .iter()
        .try_fold(root, |node, at| node.children().get(*at as usize))
}

fn authored_at<'a>(root: &'a wire::Node, index: &[u32]) -> Option<(AuthoredPath, &'a wire::Node)> {
    let mut path = Vec::new();
    let mut node = root;
    enter_scope(node, None, &mut path);
    for at in index {
        let child = node.children().get(*at as usize)?;
        let row = wire::identity::row(node, *at as usize);
        node = child;
        enter_scope(node, row, &mut path);
    }
    Some((path, node))
}

fn owners_changed_below<'a>(
    node: &wire::Node,
    path: &mut AuthoredPath,
    owners: &HashMap<AuthoredPath, Place>,
    was: &impl Fn(&AuthoredPath) -> Option<&'a wire::Node>,
    out: &mut Vec<AuthoredPath>,
) {
    for (child_at, child) in node.children().iter().enumerate() {
        let entered = enter_scope(child, wire::identity::row(node, child_at), path);
        let owner = entered && owners.contains_key(path);
        let same = owner && was(path) == Some(child);
        if !same {
            out.extend(owner.then(|| path.clone()));
            owners_changed_below(child, path, owners, was, out);
        }
        if entered {
            path.pop();
        }
    }
}

fn restyled(
    node: &mut wire::Node,
    row: Option<usize>,
    path: &mut AuthoredPath,
    old: &wire::Styles,
    new: &wire::Styles,
    out: &mut Vec<AuthoredPath>,
) {
    let entered = enter_scope(node, row, path);
    let mut moved = false;
    node.styles_mut(&mut |id| moved |= old.get(*id) != new.get(*id));
    if moved {
        out.push(path.clone());
    }
    for child_at in 0..node.children().len() {
        let row = wire::identity::row(node, child_at);
        restyled(&mut node.children_mut()[child_at], row, path, old, new, out);
    }
    if entered {
        path.pop();
    }
}

impl ViewTree {
    pub(super) fn arrived(
        &mut self,
        root: &mut wire::Node,
        styles: &wire::Styles,
        touched: Touched,
    ) -> Vec<AuthoredPath> {
        let trace = (self.perf_key.filter(|_| self.send_trace)).map(|view| (view, touched.clone()));
        let places = Places::of(root, &self.places);
        let mut out = Vec::new();
        {
            let fresh: &wire::Node = root;
            let was = |key: &AuthoredPath| {
                let place = self.places.owners.get(key)?;
                at(&self.root, &place.index)
            };
            let from = match touched {
                Touched::At(paths) => paths,
                Touched::Whole => vec![Vec::new()],
            };
            for index in &from {
                let Some((mut path, node)) = authored_at(fresh, index) else {
                    continue;
                };
                out.push(path.clone());
                owners_changed_below(node, &mut path, &places.owners, &was, &mut out);
            }
        }
        if !styles.extends(self.styles.wire()) {
            restyled(
                root,
                None,
                &mut Vec::new(),
                self.styles.wire(),
                styles,
                &mut out,
            );
        }
        self.places = places;
        if let Some((view, touched)) = trace {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "frame_touched",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                ?touched,
                authored = ?out,
            );
        }
        out
    }

    pub(super) fn owner_of_path(&self, path: &[wire::ElementIdWire]) -> Option<EntityId> {
        (1..=path.len())
            .rev()
            .find_map(|len| self.places.owners.get(&path[..len])?.drawn())
    }

    pub(super) fn touch(&mut self, path: &[wire::ElementIdWire], cx: &mut Context<Self>) {
        match self.owner_of_path(path) {
            Some(owner) => App::notify(cx, owner),
            None => cx.notify(),
        }
    }

    pub(super) fn touch_next(&mut self, path: AuthoredPath, cx: &mut Context<Self>) {
        let tree = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| tree.touch(&path, cx));
        });
    }

    pub(super) fn touch_all(&mut self, paths: &[AuthoredPath], cx: &mut Context<Self>) {
        for path in paths {
            self.touch(path, cx);
        }
        if let Some(view) = self.perf_key.filter(|_| self.send_trace) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "boundaries_touched",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                touched = ?paths,
            );
        }
    }

    pub(super) fn owners_below(&self, paths: &[AuthoredPath]) -> Vec<AuthoredPath> {
        let below = |owner: &&AuthoredPath| paths.iter().any(|path| owner.starts_with(path));
        self.places.owners.keys().filter(below).cloned().collect()
    }

    pub(super) fn touch_every_owner(&mut self, cx: &mut Context<Self>) {
        for owner in self.places.drawn() {
            App::notify(cx, owner);
        }
    }

    pub(super) fn touch_page(&mut self, cx: &mut Context<Self>) {
        match self.page.as_ref().map(|(path, _)| path.clone()) {
            Some(path) => self.touch(&path, cx),
            None => cx.notify(),
        }
    }

    pub(super) fn touch_picture(&mut self, hash: u64, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| owned.pictures.contains(&hash));
    }

    pub(super) fn touch_code(&mut self, key: super::code::Key, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| owned.code.contains(&key));
    }

    pub(super) fn touch_owners(&mut self, cx: &mut Context<Self>, which: impl Fn(&Owned) -> bool) {
        for owned in self.holds() {
            let owned = owned.borrow();
            match owned.view.filter(|_| which(&owned)) {
                Some(view) => App::notify(cx, view),
                None if which(&owned) => cx.notify(),
                None => {}
            }
        }
    }

    pub(super) fn touch_voices(&mut self, cx: &mut Context<Self>) {
        let mut turned = Vec::new();
        for owned in self.holds() {
            for (track, spoke) in &owned.borrow().voices {
                if self.voice(track, cx).is_some() != *spoke {
                    turned.push(track.clone());
                }
            }
        }
        if !turned.is_empty() {
            self.touch_owners(cx, |owned| {
                let mut follows = owned.voices.iter();
                follows.any(|(track, _)| turned.contains(track))
            });
        }
    }

    pub(super) fn touch_what_slides(&self, cx: &mut Context<Self>) {
        for owned in self.holds() {
            let owned = owned.borrow();
            if let Some(view) = owned.view.filter(|_| owned.slides) {
                App::notify(cx, view);
            }
        }
    }

    pub(super) fn touch_down_to(&self, path: &[wire::ElementIdWire], cx: &mut Context<Self>) {
        let owner = |len: usize| self.places.owners.get(&path[..len])?.drawn();
        for owner in (1..=path.len()).filter_map(owner) {
            App::notify(cx, owner);
        }
    }

    pub(super) fn owned(&self) -> RefMut<'_, Owned> {
        self.owner.borrow_mut()
    }

    pub(super) fn holds(&self) -> Vec<Holds> {
        let owners = self.owners.iter().filter_map(Weak::upgrade);
        [self.root_owner.clone()]
            .into_iter()
            .chain(owners)
            .collect()
    }

    pub(super) fn sideways_drawn(&self) -> Vec<super::SidewaysDrag> {
        (self.holds().iter())
            .flat_map(|owned| owned.borrow().sideways.clone())
            .collect()
    }

    pub(super) fn pinched_drawn(&self) -> Vec<Bounds<Pixels>> {
        (self.holds().iter())
            .flat_map(|owned| owned.borrow().pinched.clone())
            .collect()
    }

    pub(super) fn passes(
        &mut self,
        now: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.took_a_frame = false;
        if std::mem::replace(&mut self.passing, true) {
            return;
        }
        let tree = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| tree.passed(cx));
        });
        self.motions.begin();
        cx.emit(super::Drawn);
        for list in self.variable_lists.values_mut() {
            list.stands();
        }
        self.settle(now, cx);
        self.find_the_foot(now, cx);
        self.tell_title_row(cx);
        self.frames_drawing(cx);
        if let Some((entry, opener)) = self.opener.take() {
            super::commands::dialog_exit(&entry, opener, window, cx);
        }
        self.heir_takes_the_keys(window, cx);
        self.a_dialog_keeps_the_keys(window, cx);
        let flies = self.motions.flies_over();
        let moving = flies || self.page_motion.is_some() || self.finger.is_some();
        let over = self.places.layered || self.tip_shows() || self.sheet_leaves(cx);
        self.let_fields_float(moving || over, cx);
    }

    fn passed(&mut self, cx: &mut Context<Self>) {
        self.passing = false;
        let left_behind = self.left_behind(None, cx.entity_id());
        self.catches_up = !self.catches_up && !left_behind.is_empty();
        if self.catches_up {
            for view in left_behind {
                App::notify(cx, view);
            }
        }
    }

    fn left_behind(&self, now: Option<EntityId>, tree: EntityId) -> Vec<EntityId> {
        let is_elsewhere = |drawn: &Follows| self.scrolled(&drawn.scroll, &drawn.at) != drawn.share;
        (self.holds().iter())
            .map(|owned| owned.borrow())
            .filter(|owned| owned.view.is_none() || owned.view != now)
            .filter(|owned| owned.follows.iter().any(is_elsewhere))
            .map(|owned| owned.view.unwrap_or(tree))
            .collect()
    }

    fn settle(&mut self, now: Option<EntityId>, cx: &mut Context<Self>) {
        self.owners.retain(|owned| owned.strong_count() > 0);
        for view in self.left_behind(now, cx.entity_id()) {
            App::notify(cx, view);
        }
        let mut links = HashSet::new();
        let mut claims = HashSet::new();
        let mut pinned = HashSet::new();
        let mut coloured = HashSet::new();
        for owned in self.holds() {
            let owned = owned.borrow();
            links.extend(owned.links.iter().cloned());
            claims.extend(owned.claims.iter().cloned());
            pinned.extend(owned.pictures.iter().copied());
            coloured.extend(owned.code.iter().copied());
        }
        self.links.retain(|key, _| links.contains(key));
        self.revealed.retain(|path| claims.contains(path));
        self.code.keep(&coloured);
        let tree = cx.entity_id();
        cx.default_global::<Rasters>().pin(tree, pinned);
        if self.unpinned_on_release.is_none() {
            let unpin = cx.on_release(move |_, cx| cx.default_global::<Rasters>().unpin(tree));
            self.unpinned_on_release = Some(unpin);
        }
    }

    pub(super) fn starts_over(&mut self, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| {
            owned.view.is_some() && owned.placed_in_an_outer_layer
        });
        self.recoloured = Default::default();
        self.walked = 0;
        self.entering = false;
        self.pre = Rc::default();
        self.owner = self.root_owner.clone();
        self.owned().begin();
    }

    pub(super) fn embed(
        &mut self,
        node: &wire::Node,
        named: bool,
        unselected: bool,
        faded: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lowered_here =
            std::mem::take(&mut self.entering) || self.lowering != Lowering::ToOwners;
        if lowered_here {
            return None;
        }
        let nth = match named {
            true => None,
            false => Some(*self.places.nth.get(&(self.pre.get() + self.walked - 1))?),
        };
        let place = self.places.at(&self.authored_path, nth)?;
        let (size, held, owned) = (place.size, place.view.clone(), place.owned.upgrade());
        let sizing = self.sizing.filter(|(walk, ..)| *walk == self.walked);
        self.walked += size - 1;
        let told = window.is_a11y_active()
            && (node.interactivity()).is_some_and(|interactivity| interactivity.role.is_some());
        let inherited = Inherited {
            row: self.row.filter(|_| told),
            unselected,
            faded,
            sizing: sizing.map(|(_, axis, size)| (axis, size)),
            recoloured: self.recoloured.clone(),
            within: self.within.clone(),
            unseen: self.unseen,
            layer_from: self.layer_from,
        };
        let boundary = held.unwrap_or_else(|| self.make_boundary(nth, inherited.clone(), cx));
        let view = boundary.entity_id();
        let moved = boundary.update(cx, |boundary, _| {
            let moved = boundary.inherited != inherited;
            boundary.inherited = inherited;
            moved
        });
        let owned = owned.unwrap_or_else(|| {
            let owned = Rc::new(RefCell::new(Owned {
                view: Some(view),
                ..Default::default()
            }));
            self.owners.push(Rc::downgrade(&owned));
            if let Some(place) = self.places.at_mut(&self.authored_path, nth) {
                place.owned = Rc::downgrade(&owned);
            }
            owned
        });
        let may_be_another = moved || nth.is_some();
        if may_be_another {
            App::notify(cx, view);
        }
        Some(
            gpui_kit::AnyView::from(boundary)
                .retained()
                .holding(owned)
                .into_any_element(),
        )
    }

    fn make_boundary(
        &mut self,
        nth: Option<usize>,
        inherited: Inherited,
        cx: &mut Context<Self>,
    ) -> Entity<Boundary> {
        let (tree, key) = (cx.entity().downgrade(), self.authored_path.clone());
        let made = cx.new(|_| Boundary {
            tree,
            key,
            nth,
            inherited,
            #[cfg(test)]
            renders: 0,
        });
        if let Some(place) = self.places.at_mut(&self.authored_path, nth) {
            place.view = Some(made.clone());
        }
        made
    }

    fn draw_boundary(
        &mut self,
        boundary: &mut Boundary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, inherited) = (&boundary.key, &boundary.inherited);
        let place = self.places.at(key, boundary.nth);
        let standing = place.and_then(|place| Some((place, place.owned.upgrade()?)));
        let Some((place, owned)) = standing else {
            return div().into_any_element();
        };
        if let Some(view) = self.perf_key.filter(|_| self.send_trace) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "boundary_drawn",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                ?key,
            );
        }
        if let Some(perf_key) = self.perf_key {
            crate::perf::count(perf_key, "owners", 1);
        }
        let (index, pre) = (place.index.clone(), place.pre.clone());
        let goes_on = at(&self.root, &index).is_some_and(super::moving::goes_on);
        let is_for_time_alone = goes_on && !self.took_a_frame;
        if !is_for_time_alone {
            let now = owned.borrow().view;
            self.passes(now, window, cx);
        }
        owned.borrow_mut().begin();
        let root = std::mem::replace(&mut self.root, wire::Node::empty());
        let element = match at(&root, &index) {
            Some(node) => {
                let mut within = std::mem::take(&mut boundary.key);
                let own = (boundary.nth.is_none()).then(|| within.pop()).flatten();
                let around = std::mem::replace(&mut self.authored_path, within);
                let standing = Standing {
                    owned,
                    pre,
                    faded: inherited.faded,
                    recoloured: inherited.recoloured.clone(),
                };
                let element = self.standing_at(&standing, |this| {
                    let render_index = std::mem::take(&mut this.render_index);
                    let next_row = std::mem::replace(&mut this.next_row, inherited.row);
                    let unselected = std::mem::replace(&mut this.unselected, inherited.unselected);
                    let sizing = inherited.sizing.map(|(axis, size)| (1, axis, size));
                    let sizing = std::mem::replace(&mut this.sizing, sizing);
                    let walked = std::mem::take(&mut this.walked);
                    let within = std::mem::replace(&mut this.within, inherited.within.clone());
                    let unseen = std::mem::replace(&mut this.unseen, inherited.unseen);
                    let layer_from = std::mem::replace(&mut this.layer_from, inherited.layer_from);
                    this.entering = true;
                    let element = this.node(node, window, cx);
                    this.render_index = render_index;
                    this.next_row = next_row;
                    this.unselected = unselected;
                    this.sizing = sizing;
                    this.walked = walked;
                    this.within = within;
                    this.unseen = unseen;
                    this.layer_from = layer_from;
                    element
                });
                boundary.key = std::mem::replace(&mut self.authored_path, around);
                boundary.key.extend(own);
                element
            }
            None => div().into_any_element(),
        };
        self.root = root;
        element
    }

    pub(super) fn standing(&self) -> Standing {
        Standing {
            owned: self.owner.clone(),
            pre: self.pre.clone(),
            faded: self.faded,
            recoloured: self.recoloured.clone(),
        }
    }

    pub(super) fn standing_at<R>(
        &mut self,
        standing: &Standing,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let Standing {
            owned,
            pre,
            faded,
            recoloured,
        } = standing.clone();
        let recoloured = std::mem::replace(&mut self.recoloured, recoloured);
        let owner = std::mem::replace(&mut self.owner, owned);
        let pre = std::mem::replace(&mut self.pre, pre);
        let faded = std::mem::replace(&mut self.faded, faded);
        let lowered = lower(self);
        self.owner = owner;
        self.pre = pre;
        self.faded = faded;
        self.recoloured = recoloured;
        lowered
    }

    pub(super) fn lowering<R>(
        &mut self,
        lowering: Lowering,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let around = std::mem::replace(&mut self.lowering, lowering);
        let lowered = lower(self);
        self.lowering = around;
        lowered
    }

    pub(super) fn order(&self) -> Order {
        Order {
            tree: self.order_base,
            owner: self.pre.clone(),
            at: self.walked,
        }
    }

    pub(super) fn row_orders<'a>(
        &mut self,
        rows: impl IntoIterator<Item = (usize, &'a wire::Node)>,
    ) -> Rc<RowOrders> {
        let (offsets, span) = row_offsets(rows);
        self.rows_walked(offsets, span)
    }

    pub(super) fn rows_walked(
        &mut self,
        offsets: Rc<HashMap<usize, u64>>,
        span: u64,
    ) -> Rc<RowOrders> {
        let base = self.walked;
        self.walked += span;
        Rc::new(RowOrders { base, offsets })
    }

    pub(super) fn in_row<R>(
        &mut self,
        orders: &RowOrders,
        index: usize,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let at = (orders.offsets.get(&index)).map_or(self.walked, |offset| orders.base + offset);
        let walked = std::mem::replace(&mut self.walked, at);
        let lowered = lower(self);
        self.walked = walked;
        lowered
    }

    #[cfg(test)]
    pub(super) fn boundary_renders(&self, cx: &App) -> Vec<(AuthoredPath, u64)> {
        let mut renders: Vec<_> = (self.places.owners.iter())
            .filter_map(|(key, place)| Some((key.clone(), place.view.as_ref()?.read(cx).renders)))
            .collect();
        renders.sort_by_key(|(key, _)| self.places.owners.get(key).map(|place| place.pre.get()));
        renders
    }
}

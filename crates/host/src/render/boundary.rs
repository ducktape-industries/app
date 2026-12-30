//! The owners of a view's tree: each container the view names, each overlay and each list below the
//! root, outside an open layer, is a gpui view of its own, and so is each node that goes on moving,
//! wherever it stands. What changes notifies the owner it stands in, and gpui draws that one alone.

use super::moving::Recoloured;
use super::pictures::RasterKey;
use super::*;
use gpui_kit::{EntityId, WeakEntity};
use std::cell::{Cell, RefCell, RefMut};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

/// An owner that was drawn.
#[derive(Default)]
struct Place {
    level: Rc<Level>,
    view: Option<Entity<Boundary>>,
    owned: Weak<RefCell<Owned>>,
}

/// The owners that were drawn, each by its path, or for one without an id by the path of the node
/// that holds it and its place among those there.
#[derive(Default)]
pub(super) struct Places {
    named: HashMap<AuthoredPath, Place>,
    unnamed: HashMap<AuthoredPath, Vec<Place>>,
}

/// What a node's drawing takes from the nodes around it.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Inherited {
    row: Option<(usize, usize)>,
    unselected: bool,
    sizing: Option<super::sensors::SizedAs>,
    recoloured: Recoloured,
    within: super::hush::Within,
    unseen: bool,
    extent: super::extent::Extent,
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
    /// Keeps what is known of each group of links in it ([`super::text::links::Links`]).
    pub(super) links: Vec<Rc<()>>,
    pub(super) claims: HashSet<AuthoredPath>,
    pub(super) composites: Vec<Composite>,
    pub(super) row_holders: Vec<(AuthoredPath, bool)>,
    pub(super) consumers: Vec<super::interactivity::Consumer>,
    pub(super) pictures: HashMap<RasterKey, Vec<gpui_kit::DrawnBounds>>,
    pub(super) code: HashSet<super::code::Key>,
    pub(super) sideways: Vec<super::sideways::TakesDrags>,
    pub(super) pinched: Vec<gpui_kit::DrawnBounds>,
    pub(super) frames: Vec<Rc<super::embedded::Drawn>>,
    pub(super) placed_in_an_outer_layer: bool,
    /// Whether it drew by the size of the body the view stands in, as a sheet docks.
    pub(super) goes_by_the_body: bool,
    /// Whether a node in it slides to its place. It is drawn wherever the layout takes that, but not as
    /// its scroller goes along with what a person opened.
    pub(super) slides: bool,
    pub(super) follows: Vec<Follows>,
    /// Each voice it follows, and whether that one spoke as it was drawn.
    pub(super) voices: Vec<(wire::methods::LiveTrack, bool)>,
    /// Whether a node in it goes along with what plays (`wire::Follows::plays`).
    pub(super) follows_what_plays: bool,
}

pub(super) type Holds = Rc<RefCell<Owned>>;

/// What the root holds and what each owner still drawn does.
pub(super) fn holds(root: &Holds, owners: &[Weak<RefCell<Owned>>]) -> Vec<Holds> {
    let owners = owners.iter().filter_map(Weak::upgrade);
    [root.clone()].into_iter().chain(owners).collect()
}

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

/// The nodes that are counted together: those one owner draws itself, or one row of a list. Where it
/// stands among those counted one level up moves without its own nodes being drawn again.
#[derive(Debug, Default)]
pub(super) struct Level {
    above: RefCell<Option<Rc<Level>>>,
    at: Cell<u64>,
}

impl Level {
    fn within(above: &Rc<Level>, at: u64) -> Rc<Self> {
        let level = Rc::<Self>::default();
        level.stands(above, at);
        level
    }

    fn stands(&self, above: &Rc<Level>, at: u64) {
        self.above.replace(Some(above.clone()));
        self.at.set(at);
    }
}

/// Where a node stands in the document: its count at each level, from the tree's own down.
pub(super) type Reading = Vec<u64>;

/// Where a node stands in the document, whatever came before its owner since it was drawn.
#[derive(Clone)]
pub(super) struct Order {
    tree: u64,
    level: Rc<Level>,
    at: u64,
}

impl Order {
    pub(super) fn now(&self) -> Reading {
        let mut reading = vec![self.at];
        let mut level = self.level.clone();
        loop {
            let above = level.above.borrow().clone();
            let Some(above) = above else {
                break;
            };
            reading.push(level.at.get());
            level = above;
        }
        reading.push(self.tree);
        reading.reverse();
        reading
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
    level: Rc<Level>,
    recoloured: Recoloured,
}

impl Standing {
    pub(super) fn drags_sideways(&self, takes: Option<super::sideways::TakesDrags>) {
        self.owned.borrow_mut().sideways.extend(takes);
    }

    pub(super) fn draws_picture(&self, key: RasterKey, at: gpui_kit::DrawnBounds) {
        let mut owned = self.owned.borrow_mut();
        owned.pictures.entry(key).or_default().push(at);
    }

    pub(super) fn hears_pinches(&self, at: gpui_kit::DrawnBounds) {
        self.owned.borrow_mut().pinched.push(at);
    }

    fn of(self, owned: Holds) -> Self {
        Self { owned, ..self }
    }

    pub(super) fn while_drawn(self) -> impl Fn() -> Option<Self> + use<> {
        let Self {
            owned,
            level,
            recoloured,
        } = self;
        let owned = Rc::downgrade(&owned);
        move || {
            Some(Self {
                owned: owned.upgrade()?,
                level: level.clone(),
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

pub(super) fn layers(node: &wire::Node) -> bool {
    match node {
        wire::Node::Overlay { children, .. } => children.len() > 1,
        wire::Node::Sheet { .. } | wire::Node::Deferred { .. } | wire::Node::Anchored { .. } => {
            true
        }
        _ => false,
    }
}

pub(super) fn covers(node: &wire::Node) -> bool {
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
            None => self.named.get(path),
        }
    }

    fn at_or_new(&mut self, path: &AuthoredPath, nth: Option<usize>) -> &mut Place {
        let Some(nth) = nth else {
            return self.named.entry(path.clone()).or_default();
        };
        let there = self.unnamed.entry(path.clone()).or_default();
        if there.len() <= nth {
            there.resize_with(nth + 1, Place::default);
        }
        &mut there[nth]
    }

    fn drawn(&self) -> impl Iterator<Item = EntityId> {
        let unnamed = self.unnamed.values().flatten();
        (self.named.values().chain(unnamed)).filter_map(Place::drawn)
    }

    pub(super) fn is_drawn(&self, path: &AuthoredPath) -> bool {
        self.named.get(path).is_some_and(Place::is_drawn)
    }

    /// Lets go of the owners at `path` that are none any more.
    pub(super) fn keep(&mut self, path: &AuthoredPath, is_owner: bool, unnamed: usize) {
        if !is_owner {
            self.named.remove(path);
        }
        match unnamed {
            0 => _ = self.unnamed.remove(path),
            _ => {
                if let Some(there) = self.unnamed.get_mut(path) {
                    there.truncate(unnamed);
                }
            }
        }
    }
}

/// Each owner below `node` that is another than the one before at its path.
fn owners_changed_below(
    node: &wire::Node,
    path: &mut AuthoredPath,
    was: &wire::Held,
    out: &mut Vec<AuthoredPath>,
) {
    for (child_at, child) in node.children().iter().enumerate() {
        let entered = enter_scope(child, wire::identity::row(node, child_at), path);
        let is_as_it_was = entered && was.find(path) == Some(child);
        if !is_as_it_was {
            let is_one = entered && (owns(child) || super::moving::goes_on(child));
            out.extend(is_one.then(|| path.clone()));
            owners_changed_below(child, path, was, out);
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
    /// Whether the node named `path` is an owner in the tree now.
    pub(super) fn is_owner(&self, path: &AuthoredPath) -> bool {
        let Some(at) = self.tree.at(path) else {
            return false;
        };
        let node = self.tree.node_at(&at);
        node.is_some_and(|node| self.is_owner_at(path, &at, node))
    }

    fn is_owner_at(&self, path: &AuthoredPath, at: &[u32], node: &wire::Node) -> bool {
        let is_named = !path.is_empty() | node.identity().is_some();
        let is_below = self.is_boxed | !at.is_empty();
        let owns = is_below && owns(node) && !super::index::is_over_the_rest(&self.tree, at);
        is_named && (owns || super::moving::goes_on(node))
    }

    /// The paths a frame touched: what it moved, and in what it put anew each owner that differs.
    pub(super) fn arrived(
        &self,
        was: &wire::Held,
        was_styled: &DrawnStyles,
        moved: &wire::Moved,
    ) -> Vec<AuthoredPath> {
        let mut out: Vec<_> = moved.own().cloned().collect();
        let mut holders: HashSet<&[wire::ElementIdWire]> = HashSet::new();
        for path in moved.anew() {
            let Some(node) = self.tree.find(path) else {
                continue;
            };
            let has_come = was.at(path).is_none();
            if has_come {
                holders.extend(path.split_last().map(|(_, holder)| holder));
                continue;
            }
            out.push(path.clone());
            owners_changed_below(node, &mut path.clone(), was, &mut out);
        }
        out.extend(holders.into_iter().map(<[_]>::to_vec));
        let (old, new) = (was_styled.wire(), self.styles.wire());
        if !new.extends(old) {
            let mut root = self.tree.root().clone();
            restyled(&mut root, None, &mut Vec::new(), old, new, &mut out);
        }
        if let Some(view) = self.supplies.perf_key.filter(|_| self.send_trace) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "frame_touched",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                authored = ?out,
            );
        }
        out
    }

    pub(super) fn owner_of_path(&self, path: &[wire::ElementIdWire]) -> Option<EntityId> {
        (1..=path.len())
            .rev()
            .find_map(|len| self.places.named.get(&path[..len])?.drawn())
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
        if let Some(view) = self.supplies.perf_key.filter(|_| self.send_trace) {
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
        if paths.is_empty() {
            return Vec::new();
        }
        let below = |owner: &&AuthoredPath| paths.iter().any(|path| owner.starts_with(path));
        self.places.named.keys().filter(below).cloned().collect()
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

    pub(super) fn touch_picture(&mut self, key: RasterKey, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| owned.pictures.contains_key(&key));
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

    /// Has what goes along with a video or a picture drawn as that is now.
    pub(super) fn touch_followers(&mut self, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| owned.follows_what_plays);
    }

    pub(super) fn touch_down_to(&self, path: &[wire::ElementIdWire], cx: &mut Context<Self>) {
        let owner = |len: usize| self.places.named.get(&path[..len])?.drawn();
        for owner in (1..=path.len()).filter_map(owner) {
            App::notify(cx, owner);
        }
    }

    pub(super) fn owned(&self) -> RefMut<'_, Owned> {
        self.owner.borrow_mut()
    }

    pub(super) fn holds(&self) -> Vec<Holds> {
        holds(&self.root_owner, &self.owners)
    }

    pub(super) fn sideways_drawn(&self) -> Vec<super::sideways::TakesDrags> {
        (self.holds().iter())
            .flat_map(|owned| owned.borrow().sideways.clone())
            .collect()
    }

    pub(super) fn pinched_drawn(&self) -> Vec<gpui_kit::DrawnBounds> {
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
        let drawn = tree.clone();
        window.defer(cx, move |window, cx| {
            let _ = drawn.update(cx, |tree, cx| tree.pin_pictures(window, cx));
        });
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| tree.passed(cx));
        });
        self.motions.begin(window, cx);
        cx.emit(super::Drawn);
        for list in self.variable_lists.values_mut() {
            list.stands();
        }
        self.settle(now, cx);
        self.find_the_foot(now, cx);
        self.tell_title_row(cx);
        self.frames_drawing(cx);
        self.keys_leave_what_went(window, cx);
        self.a_page_beside_holds_no_keys(window, cx);
        self.a_dialog_keeps_the_keys(window, cx);
    }

    fn passed(&mut self, cx: &mut Context<Self>) {
        self.passing = false;
        self.land_the_page(cx);
        self.tell_title_row(cx);
        self.tell_cover(cx);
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
        self.links.retain(|_, links| links.are_drawn());
        let holds = self.holds();
        let owners = || holds.iter().map(|owned| owned.borrow());
        self.revealed.retain(|list, _| {
            owners().any(|owned| {
                owned.claims.contains(list) || owned.composites.iter().any(|held| held.at == *list)
            })
        });
        let coloured = owners().flat_map(|owned| owned.code.clone()).collect();
        self.code.keep(&coloured);
    }

    fn pin_pictures(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut in_sight: HashMap<RasterKey, bool> = HashMap::new();
        for owned in self.holds() {
            for (key, places) in &owned.borrow().pictures {
                let is_seen = places.iter().any(|at| at.was_in_sight(window));
                *in_sight.entry(*key).or_default() |= is_seen;
            }
        }
        let tree = cx.entity().downgrade();
        let id = tree.entity_id();
        super::pictures::pin(tree, in_sight, cx);
        if self.unpinned_on_release.is_none() {
            let unpin = cx.on_release(move |_, cx| super::pictures::unpin(id, cx));
            self.unpinned_on_release = Some(unpin);
        }
    }

    pub(super) fn starts_over(&mut self, cx: &mut Context<Self>) {
        self.touch_owners(cx, |owned| {
            owned.view.is_some() && owned.placed_in_an_outer_layer
        });
        self.frames_place_again(cx);
        self.recoloured = Default::default();
        self.walked = 0;
        self.entering = false;
        self.level = Rc::default();
        self.owner = self.root_owner.clone();
        self.owned().begin();
    }

    pub(super) fn embed(
        &mut self,
        node: &wire::Node,
        named: bool,
        unselected: bool,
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
            false => Some(self.nth_going_on(node)?),
        };
        let is_one = nth.is_some() || self.is_the_owner_here(node);
        if !is_one {
            return None;
        }
        let sizing = self.sizing.filter(|(walk, ..)| *walk == self.walked);
        let told = window.is_a11y_active()
            && (node.interactivity()).is_some_and(|interactivity| interactivity.role.is_some());
        let inherited = Inherited {
            row: self.row.filter(|_| told),
            unselected,
            sizing: sizing.map(|(_, size)| size),
            recoloured: self.recoloured.clone(),
            within: self.within.clone(),
            unseen: self.unseen,
            extent: self.extent,
            layer_from: self.layer_from,
        };
        let (above, walked) = (self.level.clone(), self.walked);
        let place = self.places.at_or_new(&self.authored_path, nth);
        place.level.stands(&above, walked);
        let (held, owned) = (place.view.clone(), place.owned.upgrade());
        let boundary = held.unwrap_or_else(|| self.make_boundary(nth, inherited.clone(), cx));
        let view = boundary.entity_id();
        let moved = boundary.update(cx, |boundary, _| {
            let moved = boundary.inherited != inherited;
            boundary.inherited = inherited;
            moved
        });
        let owned = owned.unwrap_or_else(|| {
            let owned = self.another_owner(Some(view));
            let place = self.places.at_or_new(&self.authored_path, nth);
            place.owned = Rc::downgrade(&owned);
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

    /// A part of what is drawn here, drawn again alone when something in it changes. It is an owner,
    /// so it holds what its drawing takes, by the `last` one while that is there.
    pub(super) fn part(
        &mut self,
        last: &mut Weak<RefCell<Owned>>,
        lower: impl Fn(&mut Self, &mut Window, &mut Context<Self>) -> Option<AnyElement> + 'static,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Part {
        let owned = last.upgrade().unwrap_or_else(|| self.another_owner(None));
        *last = Rc::downgrade(&owned);
        let (tree, standing) = (cx.entity().downgrade(), self.standing().of(owned));
        gpui_kit::part(move |window, cx| {
            let mut owned = standing.owned.borrow_mut();
            owned.view = Some(window.current_view());
            owned.begin();
            drop(owned);
            let drawn = tree.update(cx, |tree, cx| {
                tree.standing_at(&standing, |tree| lower(tree, window, cx))
            });
            div().size_full().children(drawn.ok().flatten())
        })
    }

    /// What an owner drawn by `view` begins to hold.
    fn another_owner(&mut self, view: Option<EntityId>) -> Holds {
        let owned = Owned {
            view,
            ..Default::default()
        };
        let owned = Rc::new(RefCell::new(owned));
        self.owners.push(Rc::downgrade(&owned));
        owned
    }

    /// Whether `node`, being drawn, is the one the tree holds at its path, and an owner there.
    fn is_the_owner_here(&self, node: &wire::Node) -> bool {
        if !owns(node) && !super::moving::goes_on(node) {
            return false;
        }
        let path = &self.authored_path;
        self.tree.at(path).is_some_and(|at| {
            let here = self.tree.node_at(&at);
            here.is_some_and(|here| std::ptr::eq(here, node)) && self.is_owner_at(path, &at, node)
        })
    }

    /// Which of those that go on moving and have no id in the node being drawn `node` is.
    fn nth_going_on(&self, node: &wire::Node) -> Option<usize> {
        let holder = self.tree.at(&self.authored_path)?;
        let is_it = |steps: &Vec<u32>| {
            let there = self.tree.node_at(&[holder.as_slice(), steps].concat());
            there.is_some_and(|there| std::ptr::eq(there, node))
        };
        self.index.going_on_in(&self.authored_path).position(is_it)
    }

    /// The steps from the root of the tree to the owner drawn as `key` and `nth`.
    fn steps_to(&self, key: &AuthoredPath, nth: Option<usize>) -> Option<Vec<u32>> {
        let mut at = self.tree.at(key)?;
        if let Some(nth) = nth {
            at.extend(self.index.going_on_in(key).nth(nth)?);
        }
        Some(at)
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
        let place = self.places.at_or_new(&self.authored_path, nth);
        place.view = Some(made.clone());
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
        let standing = place.and_then(|place| Some((place.level.clone(), place.owned.upgrade()?)));
        let Some((level, owned)) = standing else {
            return div().into_any_element();
        };
        if let Some(view) = self.supplies.perf_key.filter(|_| self.send_trace) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "boundary_drawn",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                ?key,
            );
        }
        if let Some(perf_key) = self.supplies.perf_key {
            crate::perf::count(perf_key, "owners", 1);
        }
        let tree = self.tree.clone();
        let node = self.steps_to(key, boundary.nth);
        let node = node.and_then(|at| tree.node_at(&at));
        let goes_on = node.is_some_and(super::moving::goes_on);
        let is_for_time_alone = goes_on && !self.took_a_frame;
        if !is_for_time_alone {
            let now = owned.borrow().view;
            self.passes(now, window, cx);
        }
        owned.borrow_mut().begin();
        match node {
            Some(node) => {
                let mut within = std::mem::take(&mut boundary.key);
                let own = (boundary.nth.is_none()).then(|| within.pop()).flatten();
                let around = std::mem::replace(&mut self.authored_path, within);
                let standing = Standing {
                    owned,
                    level,
                    recoloured: inherited.recoloured.clone(),
                };
                let element = self.standing_at(&standing, |this| {
                    let render_index = std::mem::take(&mut this.render_index);
                    let next_row = std::mem::replace(&mut this.next_row, inherited.row);
                    let unselected = std::mem::replace(&mut this.unselected, inherited.unselected);
                    let sizing = inherited.sizing.map(|size| (1, size));
                    let sizing = std::mem::replace(&mut this.sizing, sizing);
                    let walked = std::mem::take(&mut this.walked);
                    let within = std::mem::replace(&mut this.within, inherited.within.clone());
                    let unseen = std::mem::replace(&mut this.unseen, inherited.unseen);
                    let extent = std::mem::replace(&mut this.extent, inherited.extent);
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
                    this.extent = extent;
                    this.layer_from = layer_from;
                    element
                });
                boundary.key = std::mem::replace(&mut self.authored_path, around);
                boundary.key.extend(own);
                element
            }
            None => div().into_any_element(),
        }
    }

    pub(super) fn standing(&self) -> Standing {
        Standing {
            owned: self.owner.clone(),
            level: self.level.clone(),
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
            level,
            recoloured,
        } = standing.clone();
        let recoloured = std::mem::replace(&mut self.recoloured, recoloured);
        let owner = std::mem::replace(&mut self.owner, owned);
        let level = std::mem::replace(&mut self.level, level);
        let lowered = lower(self);
        self.owner = owner;
        self.level = level;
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
            level: self.level.clone(),
            at: self.walked,
        }
    }

    /// The level the rows of the list being drawn are counted at.
    pub(super) fn rows_level(&self) -> Rc<Level> {
        Level::within(&self.level, self.walked)
    }

    pub(super) fn in_row<R>(
        &mut self,
        rows: &Rc<Level>,
        index: usize,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let row = Level::within(rows, index as u64);
        let level = std::mem::replace(&mut self.level, row);
        let walked = std::mem::take(&mut self.walked);
        let sizing = self.sizing.take();
        let extent = std::mem::take(&mut self.extent);
        let lowered = lower(self);
        self.level = level;
        self.walked = walked;
        self.sizing = sizing;
        self.extent = extent;
        lowered
    }

    #[cfg(test)]
    pub(super) fn boundary_renders(&self, cx: &App) -> Vec<(AuthoredPath, u64)> {
        let mut renders: Vec<_> = (self.places.named.iter())
            .filter_map(|(key, place)| Some((key.clone(), place.view.as_ref()?.read(cx).renders)))
            .collect();
        renders.sort_by_key(|(key, _)| self.tree.at(key));
        renders
    }
}

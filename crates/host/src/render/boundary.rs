//! A state owner of a view's tree: each sized list a frame mounts outside an overlay is
//! its own gpui view, which a patch or a host change under it notifies, as a Zed pane
//! item is.

use super::*;
use crate::runtime::Touched;
use gpui_kit::WeakEntity;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Place {
    index: Vec<u32>,
    pre: u64,
    size: u64,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Inherited {
    row: Option<(usize, usize)>,
    index: u64,
    unselected: bool,
    faded: bool,
}

#[derive(Default)]
pub(super) struct Owned {
    pub(super) links: HashSet<AuthoredPath>,
    pub(super) claims: HashSet<AuthoredPath>,
    pub(super) composites: Vec<(AuthoredPath, FocusHandle)>,
    pub(super) consumers: Vec<super::interactivity::Consumer>,
    pub(super) pictures: HashSet<u64>,
    pub(super) code: HashSet<super::code::Key>,
    pub(super) sideways: Rc<RefCell<Vec<super::SidewaysDrag>>>,
    pub(super) pinched: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    pub(super) portals: bool,
}

impl Owned {
    fn clear(&mut self) {
        self.links.clear();
        self.claims.clear();
        self.composites.clear();
        self.consumers.clear();
        self.pictures.clear();
        self.code.clear();
        self.sideways.borrow_mut().clear();
        self.pinched.borrow_mut().clear();
        self.portals = false;
    }
}

pub(super) struct Boundary {
    tree: WeakEntity<ViewTree>,
    key: AuthoredPath,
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
        let (key, inherited) = (self.key.clone(), self.inherited.clone());
        self.tree
            .update(cx, |tree, cx| {
                tree.draw_boundary(&key, &inherited, window, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

fn bounds(node: &wire::Node) -> bool {
    owner_style(node).is_some()
}

fn owner_style(node: &wire::Node) -> Option<wire::StyleId> {
    match node {
        wire::Node::List { sizing, style, .. } => {
            (*sizing != view_wire::ListSizingBehavior::Infer).then_some(*style)
        }
        wire::Node::UniformList { sizing, style, .. } => {
            (*sizing != view_wire::list::UniformListSizing::Infer).then_some(*style)
        }
        _ => None,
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

fn couples(node: &wire::Node, child_at: usize) -> bool {
    let turns = match node {
        wire::Node::Container(view_wire::ContainerNode {
            interactivity: Some(interactivity),
            ..
        }) => interactivity.page.is_some(),
        _ => false,
    };
    turns || floats(node, child_at)
}

pub(super) fn places(root: &wire::Node) -> HashMap<AuthoredPath, Place> {
    struct Walk {
        path: AuthoredPath,
        index: Vec<u32>,
        pre: u64,
        out: HashMap<AuthoredPath, Place>,
        shared: HashSet<AuthoredPath>,
    }
    fn walk(node: &wire::Node, row: Option<usize>, under: bool, at: &mut Walk) -> (u64, bool) {
        let entered = enter_scope(node, row, &mut at.path);
        let pre = at.pre;
        at.pre += 1;
        let (mut size, mut holds) = (1, false);
        for (child_at, child) in node.children().iter().enumerate() {
            at.index.push(child_at as u32);
            let row = wire::identity::row(node, child_at);
            let coupled = couples(node, child_at);
            let (child_size, child_holds) = walk(child, row, under || coupled, at);
            size += child_size;
            holds |= coupled || child_holds;
            at.index.pop();
        }
        if entered && !under && !holds && !at.index.is_empty() && bounds(node) {
            let place = Place {
                index: at.index.clone(),
                pre,
                size,
            };
            if at.out.insert(at.path.clone(), place).is_some() {
                at.shared.insert(at.path.clone());
            }
        }
        if entered {
            at.path.pop();
        }
        (size, holds)
    }
    let mut at = Walk {
        path: Vec::new(),
        index: Vec::new(),
        pre: 0,
        out: HashMap::new(),
        shared: HashSet::new(),
    };
    walk(root, None, false, &mut at);
    at.out.retain(|key, _| !at.shared.contains(key));
    at.out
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

fn authored_at(root: &wire::Node, index: &[u32]) -> Option<AuthoredPath> {
    let mut path = Vec::new();
    let mut node = root;
    enter_scope(node, None, &mut path);
    for at in index {
        let child = node.children().get(*at as usize)?;
        let row = wire::identity::row(node, *at as usize);
        node = child;
        enter_scope(node, row, &mut path);
    }
    Some(path)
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
        let places = places(root);
        let fresh: &wire::Node = root;
        let redrawn = |key: &AuthoredPath, place: &Place| {
            let was = (self.places.get(key)).and_then(|was| at(&self.root, &was.index));
            was.is_none_or(|was| Some(was) != at(fresh, &place.index))
        };
        let mut out: Vec<AuthoredPath> = match touched {
            Touched::At(paths) => {
                let touched: Vec<AuthoredPath> = paths
                    .iter()
                    .filter_map(|index| authored_at(fresh, index))
                    .collect();
                let below: Vec<AuthoredPath> = places
                    .iter()
                    .filter(|(key, place)| {
                        let under = (touched.iter())
                            .any(|above| key.len() > above.len() && key.starts_with(above));
                        under && redrawn(key, place)
                    })
                    .map(|(key, _)| key.clone())
                    .collect();
                touched.into_iter().chain(below).collect()
            }
            Touched::Whole => {
                let mut out: Vec<AuthoredPath> = places
                    .iter()
                    .filter(|(key, place)| redrawn(key, place))
                    .map(|(key, _)| key.clone())
                    .collect();
                out.push(Vec::new());
                out
            }
        };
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
        for (key, place) in &places {
            if self.places.get(key).is_some_and(|was| was.pre != place.pre) {
                out.push(key.clone());
            }
        }
        self.boundaries.retain(|key, _| places.contains_key(key));
        self.owned
            .retain(|key, _| key.is_empty() || places.contains_key(key));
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

    fn owner_of_path(&self, path: &[wire::ElementIdWire]) -> Option<Entity<Boundary>> {
        (1..=path.len())
            .rev()
            .find_map(|len| self.boundaries.get(&path[..len]).cloned())
    }

    pub(super) fn touch(&mut self, path: &[wire::ElementIdWire], cx: &mut Context<Self>) {
        match self.owner_of_path(path) {
            Some(owner) => owner.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    pub(super) fn touch_all(&mut self, paths: &[AuthoredPath], cx: &mut Context<Self>) {
        let mut tree = false;
        for path in paths {
            match self.owner_of_path(path) {
                Some(owner) => owner.update(cx, |_, cx| cx.notify()),
                None => tree = true,
            }
        }
        if let Some(view) = self.perf_key.filter(|_| self.send_trace) {
            tracing::debug!(
                target: "ducktape::send_trace",
                stage = "boundaries_touched",
                elapsed_us = crate::send_trace::elapsed_us(),
                ?view,
                revision = self.trace_revision,
                touched = ?paths,
                tree,
            );
        }
        cx.notify();
    }

    pub(super) fn touch_page(&mut self, cx: &mut Context<Self>) {
        match self.page.as_ref().map(|(path, _)| path.clone()) {
            Some(path) => self.touch(&path, cx),
            None => cx.notify(),
        }
    }

    pub(super) fn touch_picture(&mut self, hash: u64, cx: &mut Context<Self>) {
        let owners: Vec<AuthoredPath> = (self.owned.iter())
            .filter(|(_, owned)| owned.pictures.contains(&hash))
            .map(|(key, _)| key.clone())
            .collect();
        self.touch_all(&owners, cx);
    }

    pub(super) fn touch_code(&mut self, key: super::code::Key, cx: &mut Context<Self>) {
        let owners: Vec<AuthoredPath> = (self.owned.iter())
            .filter(|(_, owned)| owned.code.contains(&key))
            .map(|(owner, _)| owner.clone())
            .collect();
        self.touch_all(&owners, cx);
    }

    pub(super) fn owned(&mut self) -> &mut Owned {
        self.owned.entry(self.owner.clone()).or_default()
    }

    fn own(&mut self, owner: AuthoredPath) {
        self.owned.entry(owner.clone()).or_default().clear();
        self.owner = owner;
    }

    pub(super) fn sideways_drawn(&self) -> Vec<super::SidewaysDrag> {
        (self.owned.values())
            .flat_map(|owned| owned.sideways.borrow().clone())
            .collect()
    }

    pub(super) fn pinched_drawn(&self) -> Vec<Bounds<Pixels>> {
        (self.owned.values())
            .flat_map(|owned| owned.pinched.borrow().clone())
            .collect()
    }

    pub(super) fn settle(&mut self, cx: &mut Context<Self>) {
        let links: HashSet<&AuthoredPath> =
            self.owned.values().flat_map(|owned| &owned.links).collect();
        self.links.retain(|key, _| links.contains(key));
        let claims: HashSet<&AuthoredPath> = self
            .owned
            .values()
            .flat_map(|owned| &owned.claims)
            .collect();
        self.revealed.retain(|path| claims.contains(path));
        let pinned: HashSet<u64> = (self.owned.values())
            .flat_map(|owned| owned.pictures.iter().copied())
            .collect();
        let coloured: HashSet<super::code::Key> = (self.owned.values())
            .flat_map(|owned| owned.code.iter().copied())
            .collect();
        self.code.keep(&coloured);
        let tree = cx.entity_id();
        cx.default_global::<Rasters>().pin(tree, pinned);
        if self.unpinned_on_release.is_none() {
            let unpin = cx.on_release(move |_, cx| cx.default_global::<Rasters>().unpin(tree));
            self.unpinned_on_release = Some(unpin);
        }
        self.walked = 0;
        self.drawing = None;
        self.own(Vec::new());
    }

    pub(super) fn embed(
        &mut self,
        index: u64,
        unselected: bool,
        faded: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let place = self.places.get(&self.authored_path)?;
        if self.drawing.as_ref() == Some(&self.authored_path) {
            self.drawing = None;
            return None;
        }
        self.walked = place.pre + place.size;
        let key = self.authored_path.clone();
        let inherited = Inherited {
            row: self.row,
            index,
            unselected,
            faded,
        };
        let boundary = match self.boundaries.get(&key) {
            Some(boundary) => boundary.clone(),
            None => {
                let tree = cx.entity().downgrade();
                let (made_key, made_inherited) = (key.clone(), inherited.clone());
                let made = cx.new(|_| Boundary {
                    tree,
                    key: made_key,
                    inherited: made_inherited,
                    #[cfg(test)]
                    renders: 0,
                });
                self.boundaries.insert(key, made.clone());
                made
            }
        };
        boundary.update(cx, |boundary, _| {
            let moved = boundary.inherited != inherited;
            boundary.inherited = inherited;
            moved
        });
        Some(gpui_kit::AnyView::from(boundary).into_any_element())
    }

    fn draw_boundary(
        &mut self,
        key: &AuthoredPath,
        inherited: &Inherited,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(place) = self.places.get(key) else {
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
        let (index, pre) = (place.index.clone(), place.pre);
        let root = std::mem::replace(&mut self.root, wire::Node::empty());
        let element = match at(&root, &index) {
            Some(node) => {
                let parent = key[..key.len() - 1].to_vec();
                let path = std::mem::replace(&mut self.authored_path, parent);
                let render_index = std::mem::replace(&mut self.render_index, inherited.index);
                let next_row = std::mem::replace(&mut self.next_row, inherited.row);
                let unselected = std::mem::replace(&mut self.unselected, inherited.unselected);
                let faded = std::mem::replace(&mut self.faded, inherited.faded);
                let owner = self.owner.clone();
                let walked = std::mem::replace(&mut self.walked, pre);
                let drawing = self.drawing.replace(key.clone());
                self.own(key.clone());
                let element = self.node(node, window, cx);
                self.authored_path = path;
                self.render_index = render_index;
                self.next_row = next_row;
                self.unselected = unselected;
                self.faded = faded;
                self.owner = owner;
                self.walked = walked;
                self.drawing = drawing;
                element
            }
            None => div().into_any_element(),
        };
        self.root = root;
        element
    }

    pub(super) fn as_owner<R>(
        &mut self,
        owner: &AuthoredPath,
        faded: bool,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer = std::mem::replace(&mut self.owner, owner.clone());
        let outer_faded = std::mem::replace(&mut self.faded, faded);
        let drawing = self.drawing.take();
        let lowered = lower(self);
        self.owner = outer;
        self.faded = outer_faded;
        self.drawing = drawing;
        lowered
    }

    pub(super) fn order(&self) -> u64 {
        self.order_base | self.walked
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
        let mut renders: Vec<_> = (self.boundaries.iter())
            .map(|(key, boundary)| (key.clone(), boundary.read(cx).renders))
            .collect();
        renders.sort_by_key(|(key, _)| self.places.get(key).map(|place| place.pre));
        renders
    }
}

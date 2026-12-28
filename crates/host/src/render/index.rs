//! What the tree now shown holds of the kinds its drawing asks for whole, kept by what each frame
//! moved: a question of the whole tree is answered here and never walks it.

use super::*;
use std::collections::HashSet;
use std::hash::Hash;

/// What a node is asked for as: what a page holds a few of, since a kind is answered whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    /// A container that says how deep a page it is.
    Page,
    TitleRow,
    /// What its scroller keeps in sight.
    Stays,
    /// What lies over the rest wherever it stands.
    Layer,
    Sheet,
    /// A dialog's layer, which covers what is not in it.
    Cover,
    Embed,
    SpotlightRow,
    /// What goes on moving.
    GoesOn,
    Busy,
}

const KINDS: [Kind; 10] = [
    Kind::Page,
    Kind::TitleRow,
    Kind::Stays,
    Kind::Layer,
    Kind::Sheet,
    Kind::Cover,
    Kind::Embed,
    Kind::SpotlightRow,
    Kind::GoesOn,
    Kind::Busy,
];

impl Kind {
    fn is(self, node: &wire::Node) -> bool {
        match self {
            Self::Page => page_motion::page_depth(node).is_some(),
            Self::TitleRow => stays::title_row(node).is_some(),
            Self::Stays => stays::stays(node),
            Self::Layer => boundary::layers(node),
            Self::Sheet => matches!(node, wire::Node::Sheet { .. }),
            Self::Cover => boundary::covers(node),
            Self::Embed => matches!(node, wire::Node::Embed { .. }),
            Self::SpotlightRow => matches!(node, wire::Node::SpotlightRow { .. }),
            Self::GoesOn => moving::goes_on(node),
            Self::Busy => node.interactivity().is_some_and(|it| it.aria.busy),
        }
    }
}

/// The steps down to each node of a kind from the named node that holds it, by that one's path.
type Scopes = HashMap<AuthoredPath, Vec<Vec<u32>>>;

#[derive(Debug, Default, PartialEq)]
pub(super) struct Index {
    kinds: HashMap<Kind, Scopes>,
    routes: HashMap<u32, usize>,
    focus_ids: HashMap<u64, HashSet<AuthoredPath>>,
    containers: HashMap<wire::ElementIdWire, usize>,
    /// The fields whose arrows walk a list, by the list.
    walkers: HashMap<wire::ElementIdWire, HashSet<AuthoredPath>>,
    /// How many nodes with an exit stand below each path.
    exits: HashMap<AuthoredPath, usize>,
    covers: usize,
}

/// What a frame moved, as its nodes leave the index and come to it.
#[derive(Default)]
pub(super) struct Turning {
    routes: Vec<u32>,
    stood: HashMap<u64, AuthoredPath>,
    /// Each list a field walks, with whether it stood.
    walked: HashMap<wire::ElementIdWire, bool>,
    /// The lists that lost the last field that walked them. Each keeps its entry until the frame is
    /// through, since the list itself may move after its field.
    unwalked: Vec<wire::ElementIdWire>,
    /// Each path an exit came or went below, with whether it had one before.
    exits: HashMap<AuthoredPath, bool>,
}

/// The routes and the view's handles a frame took the last of out of the tree, where each handle
/// stood that it moved, the lists a field walks that it brought or took, and the paths it brought a
/// first exit below.
pub(super) struct Turn {
    pub(super) routes: Vec<u32>,
    pub(super) focus_ids: Vec<u64>,
    pub(super) stood: HashMap<u64, AuthoredPath>,
    pub(super) walked: Vec<wire::ElementIdWire>,
    pub(super) exits: Vec<AuthoredPath>,
}

fn one_more<K: Eq + Hash>(counts: &mut HashMap<K, usize>, of: K) {
    *counts.entry(of).or_default() += 1;
}

fn one_fewer<K: Eq + Hash>(counts: &mut HashMap<K, usize>, of: &K) {
    let Some(count) = counts.get_mut(of) else {
        return;
    };
    *count -= 1;
    if *count == 0 {
        counts.remove(of);
    }
}

pub(super) fn focus_id(node: &wire::Node) -> Option<u64> {
    node.interactivity()?.focus_handle
}

fn tooltip_route(node: &wire::Node) -> Option<u32> {
    match node {
        wire::Node::RichText { tooltip, .. } => *tooltip,
        _ => {
            let tooltip = node.interactivity()?.tooltip.as_ref();
            tooltip.map(|tooltip| tooltip.request)
        }
    }
}

fn container_id(node: &wire::Node) -> Option<&wire::ElementIdWire> {
    let is_one = matches!(
        node,
        wire::Node::Container(_) | wire::Node::ResizeHandle { .. }
    );
    node.identity().filter(|_| is_one)
}

fn above_an_exit(node: &wire::Node, path: &AuthoredPath) -> Vec<AuthoredPath> {
    if !moving::exits(node) {
        return Vec::new();
    }
    (1..path.len()).map(|len| path[..len].to_vec()).collect()
}

fn covers_made(node: &wire::Node) -> usize {
    let layers = 0..node.children().len();
    let covering = layers.filter(|at| boundary::floats(node, *at));
    match Kind::Cover.is(node) {
        true => covering.count(),
        false => 0,
    }
}

/// Whether the node at `at` lies in a layer over the rest, not in the pane itself.
pub(super) fn is_over_the_rest(tree: &wire::Held, at: &[u32]) -> bool {
    is_over(tree.root(), at)
}

pub(super) fn is_over(holder: &wire::Node, at: &[u32]) -> bool {
    let mut node = holder;
    for step in at {
        let step = *step as usize;
        if boundary::floats(node, step) {
            return true;
        }
        let Some(child) = node.children().get(step) else {
            return false;
        };
        node = child;
    }
    false
}

impl Index {
    pub(super) fn of(tree: &wire::Held) -> Self {
        let mut index = Self::default();
        let mut turning = Turning::default();
        tree.each(&mut |place, node| index.comes(tree, place, node, &mut turning));
        index
    }

    /// Takes in `node`, which a frame brought to `tree`.
    pub(super) fn comes(
        &mut self,
        tree: &wire::Held,
        place: &wire::Place,
        node: &wire::Node,
        turning: &mut Turning,
    ) {
        for kind in KINDS.into_iter().filter(|kind| kind.is(node)) {
            let holder = tree.at(&place.path).unwrap_or_default();
            let steps = place.at[holder.len()..].to_vec();
            let scopes = self.kinds.entry(kind).or_default();
            scopes.entry(place.path.clone()).or_default().push(steps);
        }
        if let Some(route) = tooltip_route(node) {
            one_more(&mut self.routes, route);
        }
        if let Some(id) = focus_id(node) {
            let paths = self.focus_ids.entry(id).or_default();
            paths.insert(place.path.clone());
        }
        if let Some(id) = container_id(node) {
            self.notes(id, turning);
            one_more(&mut self.containers, id.clone());
        }
        if let Some(list) = keys::walks(node) {
            let fields = self.walkers.entry(list.clone()).or_default();
            fields.insert(place.path.clone());
        }
        for path in above_an_exit(node, &place.path) {
            let had_one = self.holds_an_exit(&path);
            turning.exits.entry(path.clone()).or_insert(had_one);
            one_more(&mut self.exits, path);
        }
        self.covers += covers_made(node);
    }

    /// Lets go of `node`, which a frame took from the tree before.
    pub(super) fn leaves(&mut self, place: &wire::Place, node: &wire::Node, turning: &mut Turning) {
        for kind in KINDS.into_iter().filter(|kind| kind.is(node)) {
            let scopes = self.kinds.entry(kind).or_default();
            scopes.remove(&place.path);
            if scopes.is_empty() {
                self.kinds.remove(&kind);
            }
        }
        if let Some(route) = tooltip_route(node) {
            one_fewer(&mut self.routes, &route);
            turning.routes.push(route);
        }
        if let Some(id) = focus_id(node) {
            let paths = self.focus_ids.entry(id).or_default();
            paths.remove(&place.path);
            if paths.is_empty() {
                self.focus_ids.remove(&id);
            }
            turning.stood.insert(id, place.path.clone());
        }
        if let Some(id) = container_id(node) {
            self.notes(id, turning);
            one_fewer(&mut self.containers, id);
        }
        if let Some(list) = keys::walks(node) {
            let fields = self.walkers.entry(list.clone()).or_default();
            fields.remove(&place.path);
            if fields.is_empty() {
                turning.unwalked.push(list.clone());
            }
        }
        for path in above_an_exit(node, &place.path) {
            one_fewer(&mut self.exits, &path);
            turning.exits.entry(path).or_insert(true);
        }
        self.covers -= covers_made(node);
    }

    /// Notes whether the list `id` stood, before the frame moves it.
    fn notes(&self, id: &wire::ElementIdWire, turning: &mut Turning) {
        if self.walkers.contains_key(id) {
            let stood = self.has_container(id);
            turning.walked.entry(id.clone()).or_insert(stood);
        }
    }

    /// Answers what a frame changed, once all it took has left and all it brought has come.
    pub(super) fn turns(&mut self, turning: Turning) -> Turn {
        let Turning {
            mut routes,
            stood,
            mut walked,
            unwalked,
            mut exits,
        } = turning;
        routes.retain(|route| !self.routes.contains_key(route));
        let is_gone = |id: &&u64| !self.has_focus_id(**id);
        let focus_ids = stood.keys().filter(is_gone).copied().collect();
        walked.retain(|id, stood| self.has_container(id) != *stood);
        exits.retain(|path, had_one| !*had_one && self.holds_an_exit(path));
        for list in &unwalked {
            if self.walkers(list).is_some_and(HashSet::is_empty) {
                self.walkers.remove(list);
            }
        }
        Turn {
            routes,
            focus_ids,
            stood,
            walked: walked.into_keys().collect(),
            exits: exits.into_keys().collect(),
        }
    }

    fn has(&self, kind: Kind) -> bool {
        self.kinds.contains_key(&kind)
    }

    /// Every node of `kind`, in the order of the document.
    pub(super) fn all(&self, tree: &wire::Held, kind: Kind) -> Vec<wire::Place> {
        let scopes = self.kinds.get(&kind).into_iter().flatten();
        let placed = scopes.filter_map(|(path, all)| Some((path, tree.at(path)?, all)));
        let mut found: Vec<_> = placed
            .flat_map(|(path, holder, all)| {
                all.iter().map(move |steps| wire::Place {
                    path: path.clone(),
                    at: [holder.as_slice(), steps].concat(),
                })
            })
            .collect();
        found.sort_by(|a, b| a.at.cmp(&b.at));
        found
    }

    /// Those of `kind` that stand in the pane itself.
    pub(super) fn in_the_pane(&self, tree: &wire::Held, kind: Kind) -> Vec<wire::Place> {
        let mut found = self.all(tree, kind);
        found.retain(|place| !is_over_the_rest(tree, &place.at));
        found
    }

    /// The steps from the node named `path` to each that goes on moving and has no name of its own.
    pub(super) fn going_on_in<'a>(
        &'a self,
        path: &'a AuthoredPath,
    ) -> impl Iterator<Item = &'a Vec<u32>> {
        let scopes = self.kinds.get(&Kind::GoesOn);
        let all = scopes.and_then(|scopes| scopes.get(path));
        let is_the_named = |steps: &&Vec<u32>| steps.is_empty() & !path.is_empty();
        (all.into_iter().flatten()).filter(move |steps| !is_the_named(steps))
    }

    pub(super) fn holds_route(&self, route: u32) -> bool {
        self.routes.contains_key(&route)
    }

    pub(super) fn has_focus_id(&self, id: u64) -> bool {
        self.focus_ids.contains_key(&id)
    }

    /// The name whose own node takes the keys by the view's handle `id`: of several, the last.
    pub(super) fn with_focus_id(&self, tree: &wire::Held, id: u64) -> Option<&AuthoredPath> {
        let paths = self.focus_ids.get(&id)?;
        paths.iter().max_by_key(|path| tree.at(path))
    }

    pub(super) fn has_container(&self, id: &wire::ElementIdWire) -> bool {
        self.containers.contains_key(id)
    }

    pub(super) fn holds_an_exit(&self, path: &AuthoredPath) -> bool {
        self.exits.contains_key(path)
    }

    /// The fields whose arrows walk `list`.
    pub(super) fn walkers(&self, list: &wire::ElementIdWire) -> Option<&HashSet<AuthoredPath>> {
        self.walkers.get(list)
    }

    pub(super) fn has_a_busy_part(&self) -> bool {
        self.has(Kind::Busy)
    }

    pub(super) fn is_layered(&self) -> bool {
        self.has(Kind::Layer)
    }

    pub(super) fn has_a_sheet(&self) -> bool {
        self.has(Kind::Sheet)
    }

    pub(super) fn is_covered(&self) -> bool {
        self.covers > 0
    }

    /// What tells one stack of layers from another.
    pub(super) fn over_the_rest(&self) -> (bool, bool, usize) {
        (self.is_layered(), self.has_a_sheet(), self.covers)
    }

    /// Where the layer of `kind` that lies over all the others stands.
    pub(super) fn on_top(&self, tree: &wire::Held, kind: Kind) -> Option<Vec<u32>> {
        let layers = self.all(tree, kind).into_iter().flat_map(|cover| {
            let node = tree.node_at(&cover.at);
            let children = node.map_or(0, |node| node.children().len());
            let floating = (0..children)
                .filter(move |child| node.is_some_and(|node| boundary::floats(node, *child)));
            floating.map(move |child| [cover.at.as_slice(), &[child as u32]].concat())
        });
        layers.max()
    }

    /// Whether the page framed at `frame` stands anywhere but in the layer on top.
    pub(super) fn covers_frame(&self, tree: &wire::Held, frame: &AuthoredPath) -> bool {
        let on_top = self.on_top(tree, Kind::Cover);
        let frames = self.all(tree, Kind::Embed);
        let stands = frames.iter().find(|embed| embed.path == *frame);
        (stands.zip(on_top)).is_some_and(|(embed, on_top)| !embed.at.starts_with(&on_top))
    }
}

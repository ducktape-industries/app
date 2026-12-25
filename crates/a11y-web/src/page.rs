//! What a page holds for an accessibility tree: its elements, and what each update changes of them. A node is an
//! element, and what stands in it stands in that element, but for the cases README.md lists.

use std::collections::{HashMap, HashSet};

use accesskit::{
    Action, ActionData, ActionRequest, CustomAction, Live, Node, NodeId, Point, Rect, Role, TreeId,
    TreeUpdate,
};

use crate::aria::{Attributes, Told, is_called_by_what_it_holds, states, told};

/// The element of a node, or one of those that stand for a part of it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key {
    pub node: NodeId,
    pub part: Part,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Part {
    Whole,
    /// A control or a field, inside the element that holds it with what stands beside it.
    Face,
    /// The words before, between and after the links of a text.
    Words(usize),
    /// What keeps a scroller as long as it can scroll.
    Room,
    /// A button for one of the node's custom actions, which ARIA has nothing for.
    Action(i32),
}

impl Key {
    pub fn whole(node: NodeId) -> Self {
        let part = Part::Whole;
        Self { node, part }
    }

    fn of(node: NodeId, part: Part) -> Self {
        Self { node, part }
    }

    pub fn id(&self) -> String {
        let node = self.node.0;
        match self.part {
            Part::Whole => format!("ax-{node:x}"),
            Part::Face => format!("ax-{node:x}-face"),
            Part::Words(at) => format!("ax-{node:x}-{at}"),
            Part::Room => format!("ax-{node:x}-room"),
            Part::Action(id) => format!("ax-{node:x}-do{id}"),
        }
    }

    pub fn read(id: &str) -> Option<Self> {
        let mut said = id.strip_prefix("ax-")?.splitn(2, '-');
        let node = NodeId(u64::from_str_radix(said.next()?, 16).ok()?);
        let part = match said.next() {
            None => Part::Whole,
            Some("face") => Part::Face,
            Some("room") => Part::Room,
            Some(part) => match part.strip_prefix("do") {
                Some(id) => Part::Action(id.parse().ok()?),
                None => Part::Words(part.parse().ok()?),
            },
        };
        Some(Self { node, part })
    }
}

/// An element's box in the one that holds it, in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Make(Key),
    Attribute(Key, &'static str, Option<String>),
    Words(Key, String),
    Place(Key, Place),
    /// The elements that stand in one, in order.
    Hold(Key, Vec<Key>),
    /// How far a scroller has scrolled.
    Slide(Key, [f64; 2]),
    Drop(Key),
}

/// What an update changes.
#[derive(Debug, Default)]
pub struct Changes {
    pub now: Vec<Edit>,
    pub next_frame: Vec<Edit>,
    pub announce: Option<String>,
    pub typed_words_are_others: bool,
}

#[derive(Clone, Debug, Default)]
struct Shown {
    attributes: Attributes,
    words: String,
    holds: Vec<(Key, Option<Place>)>,
    slide: Option<[f64; 2]>,
}

struct Kept {
    node: Node,
    within: Option<NodeId>,
}

/// Where a scroller stands. gpui tells where its rows are now and not how far it has scrolled, which
/// for a list of ten thousand rows nobody knows. So the page counts from the first row it was told of.
#[derive(Default)]
struct Slid {
    at: [f64; 2],
    corners: HashMap<Key, [f64; 2]>,
    asked_by_a_reader: [f64; 2],
}

const LEAST_MOVE: f64 = 1.;

#[derive(Default)]
pub struct Page {
    nodes: HashMap<NodeId, Kept>,
    was_told_the_window: bool,
    root: Option<NodeId>,
    focus: Option<NodeId>,
    takes_text: bool,
    typed_field: Option<NodeId>,
    typed_words: Option<(NodeId, String)>,
    pressed_field: Option<NodeId>,
    lists_whose_rows_open: HashSet<NodeId>,
    rows_that_open: HashSet<NodeId>,
    spoken_unasked: HashSet<NodeId>,
    spoken: HashMap<NodeId, String>,
    spoken_by_the_page: Vec<NodeId>,
    quiet: HashSet<NodeId>,
    waking: HashSet<NodeId>,
    modals: HashSet<NodeId>,
    modal: Option<NodeId>,
    around_the_modal: Vec<NodeId>,
    pressed: Option<Key>,
    is_back_on_what_was_pressed: bool,
    scale: f64,
    shown: HashMap<Key, Shown>,
    holders: HashMap<Key, Key>,
    slid: HashMap<NodeId, Slid>,
}

impl Page {
    pub fn root(&self) -> Option<Key> {
        self.root.map(Key::whole)
    }

    pub fn update(&mut self, update: TreeUpdate, scale: f64) -> Changes {
        let first = !self.was_told_the_window;
        let mut stale = self.keep(update.nodes);
        if let Some(tree) = update.tree {
            self.root = Some(tree.root);
        }
        let is_the_window = (self.root).is_some_and(|root| !self.children(root).is_empty());
        self.was_told_the_window |= is_the_window;
        if self.scale != scale {
            self.scale = scale;
            stale.extend(self.nodes.keys());
        }
        let rows = self.rows_that_open.iter();
        let trees: HashSet<NodeId> = rows.filter_map(|row| self.list_around(*row)).collect();
        for list in self.lists_whose_rows_open.symmetric_difference(&trees) {
            stale.extend(self.with_all_in_it(*list));
        }
        self.lists_whose_rows_open = trees;
        let focused_before = self.focus.replace(update.focus);
        if focused_before != self.focus {
            self.pressed_field = None;
        }
        stale.extend(focused_before);
        stale.extend(self.focus);
        stale.extend(self.find_the_typed_field());
        stale.extend(self.find_the_modal());
        let gpui_has_a_focus = self.focus.is_some() && self.focus != self.root;
        if gpui_has_a_focus {
            self.is_back_on_what_was_pressed = false;
        }
        let came = self.find_what_came();
        stale.extend(self.find_the_quiet(&came));
        let mut changes = self.write_elements(stale, first);
        changes.announce = self.what_the_page_speaks(came).filter(|_| !first);
        changes.typed_words_are_others = self.has_other_typed_words();
        changes
    }

    fn find_what_came(&mut self) -> Vec<NodeId> {
        let says = |id: &NodeId| {
            let name = self.node(*id).and_then(label);
            let words = name.map_or_else(|| self.texts_inside(*id).join(" "), str::to_owned);
            (*id, words)
        };
        let now: HashMap<NodeId, String> = self.spoken_unasked.iter().map(says).collect();
        let before = std::mem::replace(&mut self.spoken, now);
        let said = self.spoken.iter();
        let came = said.filter(|(id, words)| before.get(*id) != Some(*words));
        let mut came: Vec<NodeId> = came.map(|(id, _)| *id).collect();
        came.sort();
        came
    }

    fn find_the_quiet(&mut self, came: &[NodeId]) -> Vec<NodeId> {
        let stays = |id: &NodeId| self.quiet.contains(id) && !came.contains(id);
        let is_quiet = |id: &NodeId| self.no_browser_speaks(*id) || stays(id);
        let live = self.spoken_unasked.iter().copied();
        let (quiet, heard): (HashSet<NodeId>, HashSet<NodeId>) = live.partition(is_quiet);
        self.waking = self.quiet.intersection(&heard).copied().collect();
        let hushed = quiet.difference(&self.quiet);
        let turned = hushed.chain(&self.waking).copied().collect();
        self.quiet = quiet;
        turned
    }

    /// What came to stand where no browser speaks it, and nothing where that is gone again.
    fn what_the_page_speaks(&mut self, mut came: Vec<NodeId>) -> Option<String> {
        came.retain(|id| self.is_spoken_by_the_page(*id));
        let words = came.iter().map(|id| self.spoken[id].as_str());
        let words: Vec<&str> = words.filter(|words| !words.trim().is_empty()).collect();
        if !words.is_empty() {
            let words = words.join(", ");
            self.spoken_by_the_page = came;
            return Some(words);
        }
        let mut stands = std::mem::take(&mut self.spoken_by_the_page);
        let spoke = !stands.is_empty();
        stands.retain(|id| self.is_spoken_by_the_page(*id) && !came.contains(id));
        let is_over = spoke && stands.is_empty();
        self.spoken_by_the_page = stands;
        is_over.then(String::new)
    }

    fn is_spoken_by_the_page(&self, id: NodeId) -> bool {
        let is_there = self.spoken.contains_key(&id);
        is_there && !self.is_a_log(id) && self.no_browser_speaks(id)
    }

    fn is_a_log(&self, id: NodeId) -> bool {
        self.told(id) == Told::Frame("log")
    }

    fn no_browser_speaks(&self, id: NodeId) -> bool {
        let mut around = self.around(id);
        let is_in_a_control = around.any(|id| matches!(self.told(id), Told::Whole(_)));
        let mut around = std::iter::once(id).chain(self.around(id));
        is_in_a_control || around.any(|id| self.is_behind_the_modal(id))
    }

    fn keep(&mut self, nodes: Vec<(NodeId, Node)>) -> HashSet<NodeId> {
        let mut stale = HashSet::with_capacity(nodes.len());
        let mut left = Vec::new();
        let mut resized = Vec::new();
        for (id, node) in nodes {
            match node.is_modal() {
                true => self.modals.insert(id),
                false => self.modals.remove(&id),
            };
            match is_spoken_unasked(&node) {
                true => self.spoken_unasked.insert(id),
                false => self.spoken_unasked.remove(&id),
            };
            match told(&node) == Told::Whole("option") && node.is_expanded().is_some() {
                true => self.rows_that_open.insert(id),
                false => self.rows_that_open.remove(&id),
            };
            for child in node.children() {
                match self.nodes.get_mut(child) {
                    Some(child) => child.within = Some(id),
                    None => {
                        let node = Node::new(Role::Unknown);
                        let within = Some(id);
                        self.nodes.insert(*child, Kept { node, within });
                    }
                }
            }
            stale.insert(id);
            match self.nodes.get_mut(&id) {
                Some(kept) => {
                    let was = std::mem::replace(&mut kept.node, node);
                    resized.extend((was.size_of_set() != kept.node.size_of_set()).then_some(id));
                    left.extend(was.children().iter().map(|child| (*child, id)));
                }
                None => {
                    self.nodes.insert(id, Kept { node, within: None });
                }
            }
        }
        for (child, parent) in left {
            self.let_go(child, parent);
        }
        stale.extend(
            resized
                .into_iter()
                .flat_map(|list| self.with_all_in_it(list)),
        );
        stale
    }

    fn let_go(&mut self, id: NodeId, parent: NodeId) {
        let mut left = vec![(id, parent)];
        while let Some((id, parent)) = left.pop() {
            let held = |held: &Kept| held.node.children().contains(&id);
            let is_its = (self.nodes.get(&id)).is_some_and(|kept| kept.within == Some(parent));
            let stays = !is_its || self.nodes.get(&parent).is_some_and(held);
            if stays {
                continue;
            }
            if let Some(kept) = self.nodes.remove(&id) {
                left.extend(kept.node.children().iter().map(|child| (*child, id)));
            }
            self.modals.remove(&id);
            self.spoken_unasked.remove(&id);
            self.rows_that_open.remove(&id);
            self.slid.remove(&id);
        }
    }

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id).map(|kept| &kept.node)
    }

    fn told(&self, id: NodeId) -> Told {
        let told = self.node(id).map_or(Told::Bare, told);
        let is_in_a_tree = || {
            (self.list_around(id)).is_some_and(|list| self.lists_whose_rows_open.contains(&list))
        };
        match told {
            Told::Frame("listbox") if self.lists_whose_rows_open.contains(&id) => {
                Told::Frame("tree")
            }
            Told::Whole("option") if is_in_a_tree() => Told::Whole("treeitem"),
            told => told,
        }
    }

    fn around(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let within = |id: NodeId| self.nodes.get(&id)?.within;
        std::iter::successors(within(id), move |id| within(*id))
    }

    fn children(&self, id: NodeId) -> Vec<NodeId> {
        let children = self.node(id).map(Node::children).unwrap_or_default();
        (children.iter().copied())
            .filter(|child| self.node(*child).is_some_and(|child| !child.is_hidden()))
            .collect()
    }

    fn find_the_modal(&mut self) -> Vec<NodeId> {
        let paths = self.modals.iter();
        let paths = paths.filter_map(|modal| Some((self.path_to(*modal)?, *modal)));
        let modal = paths.max().map(|(_, modal)| modal);
        let around: Vec<NodeId> = modal
            .map(|modal| self.around(modal).collect())
            .unwrap_or_default();
        let stands_where_it_did = self.modal == modal && self.around_the_modal == around;
        if stands_where_it_did {
            return Vec::new();
        }
        self.modal = modal;
        self.is_back_on_what_was_pressed = modal.is_none();
        let was_around = std::mem::replace(&mut self.around_the_modal, around);
        let around = was_around.iter().chain(&self.around_the_modal);
        around.flat_map(|around| self.children(*around)).collect()
    }

    fn path_to(&self, id: NodeId) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut at = id;
        while Some(at) != self.root {
            let within = self.nodes.get(&at)?.within?;
            let children = self.children(within);
            path.push(children.iter().position(|child| *child == at)?);
            at = within;
        }
        path.reverse();
        Some(path)
    }

    fn is_behind_the_modal(&self, id: NodeId) -> bool {
        let within = self.nodes.get(&id).and_then(|kept| kept.within);
        let is_beside = within.is_some_and(|within| self.around_the_modal.contains(&within));
        let leads_to_it = self.modal == Some(id) || self.around_the_modal.contains(&id);
        is_beside && !leads_to_it
    }

    pub fn set_takes_text(&mut self, takes_text: bool) -> Changes {
        if self.takes_text == takes_text {
            return Changes::default();
        }
        self.takes_text = takes_text;
        let stale = self.find_the_typed_field().collect();
        self.write_elements(stale, false)
    }

    pub fn expect_the_keys_in_a_pressed_field(&mut self, id: NodeId) -> Option<Changes> {
        if !matches!(self.told(id), Told::Field(_)) {
            return None;
        }
        self.pressed_field = Some(id);
        let stale = self.find_the_typed_field().collect();
        Some(self.write_elements(stale, false))
    }

    pub fn forget_the_pressed_field(&mut self) -> Changes {
        if self.pressed_field.take().is_none() {
            return Changes::default();
        }
        let stale = self.find_the_typed_field().collect();
        self.write_elements(stale, false)
    }

    pub fn takes_text(&self) -> bool {
        self.takes_text || self.typed_field.is_some()
    }

    pub fn typed_field(&self) -> Option<NodeId> {
        self.typed_field
    }

    pub fn waits_for_gpuis_focus(&self) -> bool {
        self.pressed_field.is_some() && self.pressed_field != self.focus
    }

    fn has_other_typed_words(&mut self) -> bool {
        if self.waits_for_gpuis_focus() {
            return false;
        }
        let typed = self.typed_field.and_then(|id| Some((id, self.node(id)?)));
        let now = typed.map(|(id, node)| (id, node.value().unwrap_or_default()));
        let before = self.typed_words.as_ref();
        if now == before.map(|(id, words)| (*id, words.as_str())) {
            return false;
        }
        self.typed_words = now.map(|(id, words)| (id, words.to_owned()));
        true
    }

    fn find_the_typed_field(&mut self) -> impl Iterator<Item = NodeId> + use<> {
        let is_field = |id: &NodeId| matches!(self.told(*id), Told::Field(_));
        let had = self.typed_field;
        let focus = self.focus;
        let focused = || focus.filter(is_field);
        let has = self.pressed_field.filter(is_field).or_else(focused);
        let has = has.or_else(|| {
            let list = self.list_around(focus?)?;
            let beside = had.filter(|had| self.takes_text && is_field(had));
            self.around(list).find(is_field).or(beside)
        });
        self.typed_field = has;
        had.into_iter().chain(has)
    }

    fn list_around(&self, id: NodeId) -> Option<NodeId> {
        self.around(id).find(|around| is_a_list(self.told(*around)))
    }

    pub fn typed_fields_attributes(&self) -> Option<Vec<(&'static str, String)>> {
        let typed = self.typed_field?;
        let mut said = self.face(typed).attributes;
        said.remove("tabindex");
        let is_beside = |focus: &Key| focus.node != typed && self.pressed_field.is_none();
        if let Some(focus) = self.element_with_the_focus().filter(is_beside) {
            said.insert("aria-activedescendant", focus.id());
            let list = self
                .list_around(focus.node)
                .map(|list| Key::whole(list).id());
            said.extend(list.map(|list| ("aria-controls", list)));
        }
        Some(said.into_iter().collect())
    }

    pub fn element_with_the_focus(&self) -> Option<Key> {
        let focus = self.focus.filter(|focus| Some(*focus) != self.root);
        let Some(focus) = focus else {
            return self.pressed.filter(|_| self.is_back_on_what_was_pressed);
        };
        std::iter::once(focus)
            .chain(self.around(focus))
            .take_while(|id| Some(*id) != self.root)
            .find_map(|id| {
                let face = Key::of(id, Part::Face);
                let whole = Key::whole(id);
                [face, whole]
                    .into_iter()
                    .find(|key| self.shown.contains_key(key))
            })
    }

    pub fn keep_what_was_pressed(&mut self, key: Key) {
        let is_typed_in = matches!(self.told(key.node), Told::Field(_));
        if self.modal.is_none() {
            self.pressed = (!is_typed_in).then_some(key);
        }
    }

    pub fn asked_by_a_press(&self, key: Key) -> Option<ActionRequest> {
        if let Part::Action(id) = key.part {
            let data = ActionData::CustomAction(id);
            return Some(request(key.node, Action::CustomAction, Some(data)));
        }
        let takes = |id: &NodeId, action| {
            self.node(*id)
                .is_some_and(|node| node.supports_action(action))
        };
        let is_a_field = matches!(self.told(key.node), Told::Field(_));
        let is_pressed_for_its_keys =
            is_a_field && takes(&key.node, Action::Focus) && !takes(&key.node, Action::Click);
        if is_pressed_for_its_keys {
            return self.asked_by_a_focus(key);
        }
        std::iter::once(key.node)
            .chain(self.around(key.node))
            .find(|id| takes(id, Action::Click))
            .map(|id| request(id, Action::Click, None))
            .or_else(|| self.asked_by_a_focus(key))
    }

    pub fn asked_by_a_focus(&self, key: Key) -> Option<ActionRequest> {
        let id = key.node;
        let takes = self.node(id)?.supports_action(Action::Focus);
        let has = self.focus == Some(id) || self.typed_field == Some(id);
        (takes && !has).then(|| request(id, Action::Focus, None))
    }

    pub fn asked_by_a_scroll(&mut self, key: Key, to: [f64; 2]) -> Option<ActionRequest> {
        let (child, _) = *self.shown.get(&key)?.holds.first()?;
        let slid = self.slid.get_mut(&key.node)?;
        let by = [to[0] - slid.at[0], to[1] - slid.at[1]];
        if by.iter().all(|by| by.abs() < LEAST_MOVE) {
            return None;
        }
        slid.asked_by_a_reader = by;
        let at = self.rect(child.node);
        let point = Point {
            x: at.x0 - by[0] * self.scale,
            y: at.y0 - by[1] * self.scale,
        };
        let data = ActionData::ScrollToPoint(point);
        Some(request(child.node, Action::ScrollToPoint, Some(data)))
    }

    pub fn where_gpui_scrolled(&mut self, key: Key) -> Option<[f64; 2]> {
        let slid = self.slid.get_mut(&key.node)?;
        slid.asked_by_a_reader = [0.; 2];
        Some(slid.at)
    }

    fn write_elements(&mut self, stale: HashSet<NodeId>, first: bool) -> Changes {
        let mut changes = Changes::default();
        let Some(root) = self.root() else {
            return changes;
        };
        let mut left = vec![root];
        for id in stale {
            let shown = std::iter::once(id).chain(self.around(id)).map(Key::whole);
            left.extend(shown.filter(|key| self.shown.contains_key(key)));
        }
        let mut done = HashSet::new();
        let mut held = Vec::new();
        let mut slides = Vec::new();
        let mut gone = Vec::new();
        while let Some(key) = left.pop() {
            if !done.insert(key) {
                continue;
            }
            let shown = self.element(key);
            let before = self.shown.insert(key, shown.clone());
            let is_new = before.is_none();
            let mut before = before.unwrap_or_default();
            if is_new {
                changes.now.push(Edit::Make(key));
            }
            changes
                .now
                .extend(attributes(key, &before.attributes, &shown.attributes));
            let mut were: HashMap<Key, Option<Place>> = before.holds.iter().copied().collect();
            if self.wakes_empty(key.node) {
                changes.now.extend(emptied(key, &before));
                before = Shown::default();
            }
            let mut inside = Vec::new();
            if before.words != shown.words {
                inside.push(Edit::Words(key, shown.words.clone()));
            }
            let words_last = !shown.words.is_empty();
            let holds = shown.holds.iter().map(|(key, _)| *key).collect::<Vec<_>>();
            if !(before.holds.iter().map(|(key, _)| key)).eq(&holds) {
                inside.push(Edit::Hold(key, holds));
            }
            if words_last {
                inside.reverse();
            }
            for (child, place) in &shown.holds {
                self.holders.insert(*child, key);
                let was = were.remove(child).flatten();
                if let Some(place) = place.filter(|place| was != Some(*place)) {
                    held.push(Edit::Place(*child, place));
                }
                let is_to_be_written = child.node == key.node || !self.shown.contains_key(child);
                if is_to_be_written {
                    left.push(*child);
                }
            }
            gone.extend(were.into_keys().map(|child| (child, key)));
            if let Some(slide) = shown.slide.filter(|slide| before.slide != Some(*slide)) {
                slides.push(Edit::Slide(key, slide));
            }
            let comes = is_new && !first && self.spoken_unasked.contains(&key.node);
            match comes || self.waking.contains(&key.node) {
                true => changes.next_frame.extend(inside),
                false => held.extend(inside),
            }
        }
        changes.now.extend(held);
        for (child, holder) in gone {
            if self.holders.get(&child) == Some(&holder) {
                self.drop_element(child, &mut changes.now);
            }
        }
        changes.now.extend(slides);
        self.waking.clear();
        changes
    }

    fn wakes_empty(&self, id: NodeId) -> bool {
        let mut around = self.focus.into_iter().flat_map(|focus| self.around(focus));
        let has_the_keys = around.any(|around| around == id);
        self.waking.contains(&id) && !self.is_a_log(id) && !has_the_keys
    }

    fn drop_element(&mut self, key: Key, edits: &mut Vec<Edit>) {
        self.holders.remove(&key);
        let Some(shown) = self.shown.remove(&key) else {
            return;
        };
        if self.pressed == Some(key) {
            self.pressed = None;
            self.is_back_on_what_was_pressed = false;
        }
        for (child, _) in shown.holds {
            if self.holders.get(&child) == Some(&key) {
                self.drop_element(child, edits);
            }
        }
        edits.push(Edit::Drop(key));
    }

    fn with_all_in_it(&self, id: NodeId) -> Vec<NodeId> {
        let mut found = vec![id];
        let mut at = 0;
        while let Some(id) = found.get(at).copied() {
            found.extend(self.children(id));
            at += 1;
        }
        found
    }

    fn element(&mut self, key: Key) -> Shown {
        let id = key.node;
        match key.part {
            Part::Whole => self.whole(id),
            Part::Face => self.face(id),
            Part::Room => Shown {
                attributes: Attributes::from([("aria-hidden", "true".to_owned())]),
                ..Shown::default()
            },
            Part::Action(action) => {
                let actions = self.node(id).map(Node::custom_actions).unwrap_or_default();
                let called = actions.iter().find(|offered| offered.id == action);
                let name = called.map(|offered| offered.description.to_string());
                let mut attributes = Attributes::from([("role", "button".to_owned())]);
                attributes.extend(name.map(|name| ("aria-label", name)));
                Shown {
                    attributes,
                    ..Shown::default()
                }
            }
            Part::Words(at) => {
                let words = match self.cut_at_its_links(id) {
                    Some(pieces) => match pieces.into_iter().nth(at) {
                        Some(Piece::Words(words)) => words,
                        _ => String::new(),
                    },
                    None => self.words_of(id),
                };
                Shown {
                    words,
                    ..Shown::default()
                }
            }
        }
    }

    fn words_of(&self, id: NodeId) -> String {
        let Some(node) = self.node(id) else {
            return String::new();
        };
        let value = node.value().filter(|value| !value.trim().is_empty());
        let words = match self.told(id) {
            Told::Words => text_of(node),
            _ => label(node).or(value).unwrap_or_default(),
        };
        words.to_owned()
    }

    fn whole(&mut self, id: NodeId) -> Shown {
        let actions = self.actions_of(id);
        let mut shown = match self.told(id) {
            Told::Words => Shown {
                words: self.words_of(id),
                ..Shown::default()
            },
            Told::Bare => {
                let children = self.children(id);
                let holds = self.placed(id, children.into_iter().map(Key::whole));
                match self.is_scroller(id) {
                    true => self.scroller(id, holds),
                    false => Shown {
                        holds,
                        ..Shown::default()
                    },
                }
            }
            Told::Whole(_) => {
                let pressed = self.pressable_inside(id);
                match pressed.is_empty() && actions.is_empty() {
                    true => self.face(id),
                    false => self.with_a_face(id, pressed),
                }
            }
            Told::Field(_) => {
                let is_its_text =
                    |id: &NodeId| (self.node(*id)).is_some_and(|node| node.role() == Role::TextRun);
                let mut others = self.children(id);
                others.retain(|other| !is_its_text(other));
                self.with_a_face(id, others)
            }
            Told::Content(role) => self.content(id, role, true),
            Told::Frame(role) => self.content(id, role, false),
        };
        let makes_room_for_actions = !actions.is_empty() && !shown.words.is_empty();
        if makes_room_for_actions {
            shown.words.clear();
            shown.holds.push((Key::of(id, Part::Words(0)), None));
        }
        shown.holds.extend(actions);
        if self.is_behind_the_modal(id) {
            shown.attributes.insert("inert", String::new());
        }
        if self.modal == Some(id) {
            let speaker = crate::SPEAKER.to_owned();
            shown.attributes.insert("aria-owns", speaker);
        }
        shown
    }

    fn actions_of(&self, id: NodeId) -> Vec<(Key, Option<Place>)> {
        let actions = self.node(id).map(Node::custom_actions).unwrap_or_default();
        let button = |(at, action): (usize, &CustomAction)| {
            let pixel = Place {
                left: at as f64,
                top: 0.,
                width: 1.,
                height: 1.,
            };
            (Key::of(id, Part::Action(action.id)), Some(pixel))
        };
        actions.iter().enumerate().map(button).collect()
    }

    fn with_a_face(&self, id: NodeId, others: Vec<NodeId>) -> Shown {
        let mut attributes = Attributes::new();
        let is_typed = self.typed_field == Some(id);
        if is_typed {
            attributes.insert("aria-owns", crate::FIELD.to_owned());
        }
        let face = (!is_typed).then_some(Key::of(id, Part::Face));
        let others = others.into_iter().map(Key::whole);
        Shown {
            attributes,
            holds: self.placed(id, face.into_iter().chain(others)),
            ..Shown::default()
        }
    }

    fn face(&self, id: NodeId) -> Shown {
        let (Some(node), Told::Whole(role) | Told::Field(role)) = (self.node(id), self.told(id))
        else {
            return Shown::default();
        };
        let mut attributes = self.said_of(id, node, role);
        let name = match label(node) {
            Some(label) => label.to_owned(),
            None => self.texts_inside(id).join(" "),
        };
        let value = node.value().filter(|value| !value.is_empty());
        let mut words = String::new();
        if matches!(role, "textbox" | "searchbox" | "combobox") {
            words = match node.role() {
                Role::PasswordInput => "\u{2022}".repeat(value.unwrap_or_default().chars().count()),
                _ => value.unwrap_or_default().to_owned(),
            };
        } else if let Some(value) = value
            .filter(|value| !attributes.contains_key("aria-valuetext") && !name.contains(value))
        {
            describe(&mut attributes, value);
        }
        if role == "combobox" {
            let list = (self.children(id).into_iter()).find(|child| is_a_list(self.told(*child)));
            attributes
                .entry("aria-expanded")
                .or_insert_with(|| list.is_some().to_string());
            if let Some(list) = list {
                attributes.insert("aria-controls", Key::whole(list).id());
            }
        }
        let is_a_nameless_picture = name.is_empty() && role == "img";
        if is_a_nameless_picture {
            attributes = Attributes::from([("aria-hidden", "true".to_owned())]);
        } else if !name.is_empty() {
            attributes.insert("aria-label", name);
        }
        Shown {
            attributes,
            words,
            ..Shown::default()
        }
    }

    fn content(&self, id: NodeId, role: &'static str, reads_its_words: bool) -> Shown {
        let Some(node) = self.node(id) else {
            return Shown::default();
        };
        let mut attributes = self.said_of(id, node, role);
        let label = label(node);
        let value = node.value().filter(|value| !value.trim().is_empty());
        let children = self.children(id);
        let has_the_keys = self.focus == Some(id);
        let is_only_words = children.is_empty() && reads_its_words;
        if self.a_button_would_name_it(id, role) {
            attributes.insert("aria-label", self.name_without_its_buttons(id));
        }
        if is_only_words {
            return Shown {
                attributes,
                words: self.words_of(id),
                ..Shown::default()
            };
        }
        let mut is_named = false;
        let mut holds = None;
        if let Some(label) = label {
            let linked = self.cut_at_its_links(id);
            let is_a_row = matches!(role, "treeitem" | "menuitem");
            is_named = has_the_keys
                || linked.is_none() && (is_a_row || !self.only_repeats_its_words(id, label));
            holds = linked.map(|pieces| self.hold_pieces(id, pieces));
            if is_named {
                attributes.insert("aria-label", label.to_owned());
            }
        }
        if let Some(value) =
            value.filter(|value| label != Some(value) && !self.only_repeats_its_words(id, value))
        {
            describe(&mut attributes, value);
        }
        let groups_nothing_a_reader_meets =
            role == "group" && !is_named && !attributes.contains_key("tabindex");
        if groups_nothing_a_reader_meets {
            attributes.remove("role");
        }
        Shown {
            attributes,
            holds: holds.unwrap_or_else(|| self.placed(id, children.into_iter().map(Key::whole))),
            ..Shown::default()
        }
    }

    fn said_of(&self, id: NodeId, node: &Node, role: &'static str) -> Attributes {
        let mut attributes = states(node, role, self.size_of_its_set(id));
        let is_quiet = self.quiet.contains(&id);
        let role = match role {
            "alert" if is_quiet => "status",
            role => role,
        };
        attributes.insert("role", role.to_owned());
        attributes.extend(is_quiet.then(|| ("aria-live", "off".to_owned())));
        attributes
    }

    fn size_of_its_set(&self, id: NodeId) -> Option<usize> {
        let said = |id: NodeId| self.node(id)?.size_of_set();
        let holds_it = |id: &NodeId| holds_a_set(self.told(*id));
        said(id).or_else(|| said(self.around(id).find(holds_it)?))
    }

    fn a_button_would_name_it(&self, id: NodeId, role: &str) -> bool {
        let is_a_control = |id: &NodeId| matches!(self.told(*id), Told::Whole(_) | Told::Field(_));
        let offers = |node: &Node| !node.custom_actions().is_empty();
        let holds_one = || self.pressable_inside(id).iter().any(is_a_control);
        is_called_by_what_it_holds(role) && (self.node(id).is_some_and(offers) || holds_one())
    }

    fn name_without_its_buttons(&self, id: NodeId) -> String {
        let said = self.words_of(id);
        match said.is_empty() {
            true => self.texts_inside(id).join(" "),
            false => said,
        }
    }

    fn only_repeats_its_words(&self, id: NodeId, said: &str) -> bool {
        let drawn = self.texts_inside(id);
        let mut drawn = drawn.iter().flat_map(|words| words.split_whitespace());
        let mut next = drawn.next();
        if next.is_none() {
            return false;
        }
        let mut more = false;
        for word in said.split_whitespace() {
            match next == Some(word) {
                true => next = drawn.next(),
                false => more = true,
            }
        }
        next.is_none() && (!more || self.holds_a_scroller(id))
    }

    fn texts_inside(&self, id: NodeId) -> Vec<&str> {
        let mut drawn = Vec::new();
        let mut left = vec![id];
        while let Some(at) = left.pop() {
            let Some(node) = self.node(at) else {
                continue;
            };
            let is_a_text = told(node) == Told::Words || at != id && self.is_linked(at);
            match is_a_text {
                true => drawn.push(text_of(node)),
                false => left.extend(self.children(at).into_iter().rev()),
            }
        }
        drawn
    }

    fn holds_a_scroller(&self, id: NodeId) -> bool {
        let mut left = self.children(id);
        while let Some(at) = left.pop() {
            if self.is_scroller(at) {
                return true;
            }
            left.extend(self.children(at));
        }
        false
    }

    fn is_scroller(&self, id: NodeId) -> bool {
        let scrolls = |node: &Node| node.role() == Role::GenericContainer && node.clips_children();
        self.node(id).is_some_and(scrolls)
    }

    fn is_linked(&self, id: NodeId) -> bool {
        let children = self.children(id);
        let is_a_link = |child: &NodeId| self.told(*child) == Told::Content("link");
        !children.is_empty() && children.iter().all(is_a_link)
    }

    fn cut_at_its_links(&self, id: NodeId) -> Option<Vec<Piece>> {
        let mut left = self
            .is_linked(id)
            .then(|| self.node(id).and_then(label))??;
        let mut pieces = Vec::new();
        for link in self.children(id) {
            let link_words = self.node(link).and_then(label)?;
            let (before, after) = left.split_once(link_words)?;
            pieces.extend((!before.is_empty()).then(|| Piece::Words(before.to_owned())));
            pieces.push(Piece::Link(link));
            left = after;
        }
        pieces.extend((!left.is_empty()).then(|| Piece::Words(left.to_owned())));
        Some(pieces)
    }

    fn hold_pieces(&self, id: NodeId, pieces: Vec<Piece>) -> Vec<(Key, Option<Place>)> {
        let held = |(at, piece)| match piece {
            Piece::Words(_) => vec![(Key::of(id, Part::Words(at)), None)],
            Piece::Link(link) => self.placed(id, [Key::whole(link)]),
        };
        pieces.into_iter().enumerate().flat_map(held).collect()
    }

    fn pressable_inside(&self, id: NodeId) -> Vec<NodeId> {
        let mut pressed = Vec::new();
        let mut left = self.children(id);
        left.reverse();
        while let Some(at) = left.pop() {
            let takes = |node: &Node| {
                node.supports_action(Action::Click) || node.supports_action(Action::Focus)
            };
            match self.node(at).is_some_and(takes) {
                true => pressed.push(at),
                false => left.extend(self.children(at).into_iter().rev()),
            }
        }
        pressed
    }

    fn rect(&self, id: NodeId) -> Rect {
        self.node(id).and_then(Node::bounds).unwrap_or_default()
    }

    fn placed(&self, id: NodeId, keys: impl IntoIterator<Item = Key>) -> Vec<(Key, Option<Place>)> {
        let around = self.rect(id);
        let pixels = |length: f64| (length / self.scale * 100.).round() / 100.;
        (keys.into_iter())
            .map(|key| {
                let at = self.rect(key.node);
                let place = Place {
                    left: pixels(at.x0 - around.x0),
                    top: pixels(at.y0 - around.y0),
                    width: pixels(at.width()),
                    height: pixels(at.height()),
                };
                (key, Some(place))
            })
            .collect()
    }

    fn scroller(&mut self, id: NodeId, mut holds: Vec<(Key, Option<Place>)>) -> Shown {
        let shown = self.placed(id, [Key::whole(id)])[0].1.unwrap_or_default();
        let slid = self.slid.remove(&id);
        let is_new = slid.is_none();
        let Slid {
            mut at,
            corners: were,
            asked_by_a_reader: asked,
        } = slid.unwrap_or_default();
        let mut room = [0.; 2];
        for (axis, length) in [shown.width, shown.height].into_iter().enumerate() {
            let along = |place: &Place| match axis {
                0 => (place.left, place.width),
                _ => (place.top, place.height),
            };
            let places = || {
                holds
                    .iter()
                    .filter_map(|(key, place)| Some((key, (*place)?)))
            };
            let first = places().map(|(_, place)| along(&place).0);
            let first = first.fold(0_f64, f64::min);
            let last = places().map(|(_, place)| along(&place).0 + along(&place).1);
            let last = last.fold(0_f64, f64::max);
            let shows_all_it_holds = first > -LEAST_MOVE && last < length + LEAST_MOVE;
            let does_not_scroll = length <= 0. || shows_all_it_holds;
            if does_not_scroll {
                at[axis] = 0.;
                continue;
            }
            let moved = |(key, place): (&Key, Place)| Some(were.get(key)?[axis] - along(&place).0);
            at[axis] += places().find_map(moved).unwrap_or(asked[axis]);
            let screens = 4. * length;
            if at[axis] < -first - LEAST_MOVE {
                at[axis] = match is_new {
                    true => -first,
                    false => -first + screens,
                };
            }
            at[axis] = (at[axis].max(-first) * 100.).round() / 100.;
            room[axis] = ((at[axis] + length) / screens).ceil() * screens + screens;
        }
        let corner = |(key, place): &(Key, Option<Place>)| Some((*key, (*place)?));
        let were = holds.iter().filter_map(corner);
        let were = were
            .map(|(key, place)| (key, [place.left, place.top]))
            .collect();
        for place in holds.iter_mut().filter_map(|(_, place)| place.as_mut()) {
            place.left += at[0];
            place.top += at[1];
        }
        if room != [0.; 2] {
            let place = Place {
                left: 0.,
                top: 0.,
                width: room[0].max(1.),
                height: room[1].max(1.),
            };
            holds.push((Key::of(id, Part::Room), Some(place)));
        }
        let slid = Slid {
            at,
            corners: were,
            asked_by_a_reader: [0.; 2],
        };
        self.slid.insert(id, slid);
        let scrolls = [
            ("data-scrolls", String::new()),
            ("tabindex", "-1".to_owned()),
        ];
        Shown {
            attributes: Attributes::from(scrolls),
            holds,
            slide: Some(at),
            ..Shown::default()
        }
    }
}

enum Piece {
    Words(String),
    Link(NodeId),
}

fn request(target_node: NodeId, action: Action, data: Option<ActionData>) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node,
        data,
    }
}

fn label(node: &Node) -> Option<&str> {
    node.label().filter(|label| !label.trim().is_empty())
}

fn text_of(node: &Node) -> &str {
    let value = node.value().filter(|value| !value.is_empty());
    value.or(node.label()).unwrap_or_default()
}

fn holds_a_set(told: Told) -> bool {
    let is_another = matches!(
        told,
        Told::Frame("feed" | "list" | "menubar" | "radiogroup" | "table" | "tablist")
    );
    is_another || is_a_list(told)
}

fn is_a_list(told: Told) -> bool {
    matches!(
        told,
        Told::Frame("listbox" | "menu" | "tree" | "grid" | "treegrid")
    )
}

fn is_spoken_unasked(node: &Node) -> bool {
    let is_live = matches!(node.live(), Some(Live::Polite | Live::Assertive));
    let by_role = matches!(
        told(node),
        Told::Content("status" | "alert") | Told::Frame("log")
    );
    is_live || by_role
}

fn emptied(key: Key, shown: &Shown) -> impl Iterator<Item = Edit> + use<> {
    let words = (!shown.words.is_empty()).then(|| Edit::Words(key, String::new()));
    let holds = (!shown.holds.is_empty()).then(|| Edit::Hold(key, Vec::new()));
    words.into_iter().chain(holds)
}

fn describe(attributes: &mut Attributes, words: &str) {
    let said = attributes.entry("aria-description").or_default();
    *said = match said.is_empty() {
        true => words.to_owned(),
        false => format!("{words}, {said}"),
    };
}

fn attributes(key: Key, before: &Attributes, now: &Attributes) -> Vec<Edit> {
    let gone = before
        .keys()
        .filter(|attribute| !now.contains_key(*attribute));
    let gone = gone.map(|attribute| Edit::Attribute(key, attribute, None));
    let set = now
        .iter()
        .filter(|(attribute, value)| before.get(*attribute) != Some(value));
    let set = set.map(|(attribute, value)| Edit::Attribute(key, attribute, Some(value.clone())));
    gone.chain(set).collect()
}

#[cfg(test)]
mod tests;

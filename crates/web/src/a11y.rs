//! The page's own accessibility tree, as Chromium sends it while an assistive tool is
//! attached: kept per document, built into accesskit nodes once per change, and given to
//! gpui each frame as the page node's synthetic children, set in the window by the root.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::raw::c_int;
use std::rc::Rc;

use cef::ImplBrowser as _;
use gpui_kit::accesskit::{self, Action, Affine, NodeId, Role, Toggled};
use gpui_kit::{A11ySubtreeBuilder, FocusHandle, Window, WindowId};
use serde::Deserialize;
use serde::de::{IntoDeserializer, value::StrDeserializer};

use crate::page::Shared;

/// The page's tree while a window that holds the page is read: which windows those are, what Chromium
/// was asked, and what a frame was told.
#[derive(Default)]
pub(crate) struct Accessibility {
    pub(crate) tree: RefCell<PageTree>,
    /// The windows whose newest frame was read and holds the page, once for each [`InFrame`].
    read_in: RefCell<Vec<WindowId>>,
    /// The page's browser that was asked for the tree, while one is.
    asked: Cell<Option<c_int>>,
    /// The nodes the newest of those frames holds.
    built: RefCell<Option<Built>>,
    /// Each node a reader may Click and the page point it clicks, as the
    /// last build made them.
    clicks: RefCell<Vec<(NodeId, (f64, f64))>>,
}

impl Accessibility {
    /// Whether `browser` is to be asked for the tree: it is the page's now, and was not.
    pub(crate) fn asks(&self, browser: c_int) -> bool {
        self.asked.replace(Some(browser)) != Some(browser)
    }

    /// Ends the ask, and what came of it: the browser asked is told to stop, or is the page's no more.
    pub(crate) fn forgets(&self) {
        self.asked.set(None);
        self.tree.borrow_mut().goes();
        self.built.replace(None);
    }

    /// Whether the newest frame of one of `windows` holds the page and none of the tree it was asked for.
    pub(crate) fn is_owed_in(&self, windows: &[WindowId]) -> bool {
        let read_in = self.read_in.borrow();
        read_in.iter().any(|window| windows.contains(window)) && self.is_owed()
    }

    fn is_owed(&self) -> bool {
        let built = self.built.borrow();
        let is_untold = built.as_ref().is_some_and(|built| !built.has_document);
        self.asked.get().is_some() && is_untold
    }

    /// Whether what Chromium sent, read by `heard`, changes the tree asked of it.
    fn hears(&self, heard: impl FnOnce(&mut PageTree) -> bool) -> bool {
        self.asked.get().is_some() && heard(&mut self.tree.borrow_mut())
    }
}

/// The page in the frames of a window that is read, from the first that holds it to the last: gpui
/// keeps it with the page's element, and drops it as it draws one that does not.
struct InFrame {
    shared: Rc<Shared>,
    window: WindowId,
}

impl InFrame {
    fn begins(shared: &Rc<Shared>, window: WindowId) -> Self {
        shared.a11y.read_in.borrow_mut().push(window);
        Self {
            shared: shared.clone(),
            window,
        }
    }
}

impl Drop for InFrame {
    fn drop(&mut self) {
        let a11y = &self.shared.a11y;
        let mut read_in = a11y.read_in.borrow_mut();
        if let Some(at) = read_in.iter().position(|window| *window == self.window) {
            read_in.swap_remove(at);
        }
        let is_read = !read_in.is_empty();
        drop(read_in);
        if !is_read {
            stops(&self.shared);
        }
        crate::tell();
    }
}

/// Holds the page in the frame `window` draws, if that is read, and has Chromium send its tree.
pub(crate) fn follow(shared: &Rc<Shared>, window: &mut Window) {
    if !window.is_a11y_active() {
        return;
    }
    let this_window = window.window_handle().window_id();
    window.with_global_id("web-page-read".into(), |id, window| {
        window.with_element_state(id, |held: Option<InFrame>, _| {
            let held = held.unwrap_or_else(|| InFrame::begins(shared, this_window));
            ((), held)
        })
    });
    begins(shared);
}

/// Asks for the tree anew, once the page is back in sight. Chromium then forgets that CEF asked,
/// and sends no more of it: as a page comes in sight, its `OnWebContentsRevealed` gives the page
/// back the accessibility its own readers ask for, and CEF's is not counted among them.
pub(crate) fn asks_again(shared: &Shared) {
    if shared.a11y.asked.get().is_some() {
        stops(shared);
        begins(shared);
    }
}

/// Chromium builds a page's tree only once its browser is asked: it costs the renderer memory and
/// time on every change.
fn begins(shared: &Shared) {
    let browser = shared.browser.borrow();
    if let Some(browser) = browser.as_ref()
        && shared.a11y.asks(browser.identifier())
    {
        cef_side::set(browser, true);
    }
}

fn stops(shared: &Shared) {
    let was_asked = shared.a11y.asked.get().is_some();
    shared.a11y.forgets();
    if let (true, Some(browser)) = (was_asked, shared.browser.borrow().as_ref()) {
        cef_side::set(browser, false);
    }
}

pub(crate) fn children(shared: &Shared, tree: &mut A11ySubtreeBuilder) {
    let was_owed = shared.a11y.is_owed();
    let page = shared.a11y.tree.borrow();
    let parent = tree.synthetic_node_id(());
    let mut built = shared.a11y.built.borrow_mut();
    let is_current = built
        .as_ref()
        .is_some_and(|built| built.is_of(&page, parent));
    if !is_current {
        let id = |document: &str, node: i32| tree.synthetic_node_id((document, node));
        *built = Some(page.build(parent, &id));
    }
    let piece = tree.parent_node().bounds();
    let clicks = match (built.as_ref(), piece) {
        (Some(built), Some(piece)) => built.push(tree, piece, page.scroll, shared.density().told),
        _ => Vec::new(),
    };
    drop(built);
    shared.a11y.clicks.replace(clicks);
    if was_owed && !shared.a11y.is_owed() {
        crate::tell();
    }
}

/// A reader's Click on a page node: the page takes the keys, as a pointer's
/// press gives them, and a click at the node's centre. gpui keeps a node's
/// listeners for one frame, so each paint registers them again.
pub(crate) fn actions(shared: &Rc<Shared>, focus: &FocusHandle, window: &mut Window) {
    if !window.is_a11y_active() {
        return;
    }
    for &(id, at) in shared.a11y.clicks.borrow().iter() {
        let (shared, focus) = (shared.clone(), focus.clone());
        window.on_a11y_action(id, Action::Click, move |_, window, cx| {
            window.focus(&focus, cx);
            if let Some(host) = shared.host() {
                cef_side::click(&host, at);
            }
        });
    }
}

pub(crate) fn handler(shared: Rc<Shared>) -> cef::AccessibilityHandler {
    cef_side::handler(shared)
}

/// One Chromium accessibility notification: the updates of one document's
/// tree (`ax_tree_id`).
#[derive(Deserialize)]
struct TreeChange {
    ax_tree_id: String,
    #[serde(default)]
    updates: Vec<Update>,
}

/// Chromium's `AXTreeUpdate`: the nodes it sends replace the ones it held
/// (their children lists too); a node no longer reached from the root is
/// gone.
#[derive(Deserialize)]
struct Update {
    #[serde(default)]
    root_id: i32,
    #[serde(default)]
    node_id_to_clear: i32,
    tree_data: Option<TreeData>,
    #[serde(default)]
    nodes: Vec<Data>,
}

#[derive(Deserialize)]
struct TreeData {
    /// An iframe's document has its parent's; the page's top one has none.
    parent_tree_id: Option<String>,
    #[serde(default)]
    focus_id: i32,
    /// Set on the top document: the document holding the focus.
    focused_tree_id: Option<String>,
}

/// One node as Chromium serializes it (`AXNodeData`), with the attributes
/// this file reads; its location is relative to its offset container's.
#[derive(Clone, PartialEq, Deserialize)]
struct Data {
    id: i32,
    role: String,
    #[serde(default)]
    attributes: Attributes,
    #[serde(default)]
    state: Vec<String>,
    #[serde(default)]
    child_ids: Vec<i32>,
    #[serde(default)]
    location: Location,
    #[serde(default)]
    offset_container_id: i32,
}

impl Data {
    fn has(&self, state: &str) -> bool {
        self.state.iter().any(|held| held == state)
    }
}

#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    name: Option<String>,
    value: Option<String>,
    description: Option<String>,
    placeholder: Option<String>,
    hierarchical_level: Option<usize>,
    checked_state: Option<String>,
    restriction: Option<String>,
    input_type: Option<String>,
    default_action_verb: Option<String>,
    url: Option<String>,
    selected: Option<bool>,
    scroll_x: Option<f64>,
    scroll_y: Option<f64>,
    child_tree_id: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
struct Location {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// A node that moved without its tree changing.
#[derive(Deserialize)]
struct Moved {
    ax_tree_id: String,
    id: i32,
    new_location: NewLocation,
}

#[derive(Deserialize)]
struct NewLocation {
    bounds: Location,
    #[serde(default)]
    offset_container_id: i32,
}

/// One document's tree, as Chromium last sent it.
#[derive(Default)]
struct Tree {
    root: i32,
    nodes: HashMap<i32, Data>,
    focus: i32,
    focused_tree: Option<String>,
}

impl Tree {
    fn apply(&mut self, update: Update) -> bool {
        let mut changed = false;
        let cleared = match update.node_id_to_clear {
            0 => None,
            clear if clear == self.root => {
                changed |= !self.nodes.is_empty();
                self.nodes.clear();
                None
            }
            clear => Some(clear),
        };
        if update.root_id != 0 {
            changed |= self.root != update.root_id;
            self.root = update.root_id;
        }
        if let Some(data) = update.tree_data {
            let is_same_focus = self.focus == data.focus_id;
            let is_same_focused_tree = self.focused_tree == data.focused_tree_id;
            changed |= !(is_same_focus && is_same_focused_tree);
            self.focus = data.focus_id;
            self.focused_tree = data.focused_tree_id;
        }
        let mut cleared_is_resent = false;
        for mut node in update.nodes {
            let is_inline_text_box = node.role == "inlineTextBox";
            if is_inline_text_box {
                continue;
            }
            let is_static_text = node.role == "staticText";
            if is_static_text {
                node.child_ids.clear();
            }
            cleared_is_resent |= cleared == Some(node.id);
            changed |= self.nodes.get(&node.id) != Some(&node);
            self.nodes.insert(node.id, node);
        }
        let cleared_kept = cleared
            .filter(|_| !cleared_is_resent)
            .and_then(|clear| self.nodes.get_mut(&clear));
        if let Some(node) = cleared_kept {
            changed |= !node.child_ids.is_empty();
            node.child_ids.clear();
        }
        changed
    }

    /// Drops every node the root no longer reaches.
    fn prune(&mut self) {
        let mut reached = HashSet::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            if reached.insert(id)
                && let Some(node) = self.nodes.get(&id)
            {
                stack.extend(&node.child_ids);
            }
        }
        self.nodes.retain(|id, _| reached.contains(id));
    }
}

/// The page's accessibility tree: its top document's, and each iframe's
/// document's, by Chromium's tree id.
#[derive(Default)]
pub(crate) struct PageTree {
    top: Option<String>,
    trees: HashMap<String, Tree>,
    /// The top document's scroll offset. CEF passes Chromium's scroll
    /// updates on as an empty location change, so it comes from the render
    /// handler's `on_scroll_offset_changed`.
    scroll: (f64, f64),
    changes_applied: u64,
}

impl PageTree {
    /// Lets the documents go. Where the page is scrolled to is told as it scrolls, whether or not
    /// anything reads it.
    fn goes(&mut self) {
        *self = Self {
            scroll: self.scroll,
            ..Self::default()
        };
    }

    /// Chromium's `OnAccessibilityTreeChange`, as JSON.
    pub(crate) fn changed(&mut self, json: &str) -> bool {
        let Ok(change) = serde_json::from_str::<TreeChange>(json) else {
            return false;
        };
        let mut changed = false;
        for update in change.updates {
            let top = update
                .tree_data
                .as_ref()
                .is_some_and(|data| data.parent_tree_id.is_none());
            // a new top document (a navigation): what came before goes
            if top && self.top.as_ref() != Some(&change.ax_tree_id) {
                self.trees.clear();
                self.top = Some(change.ax_tree_id.clone());
                changed = true;
            }
            // ponytail: an iframe's tree stays until the next top document,
            // even once its iframe is gone; prune by `childTreeId` if pages
            // that churn iframes grow it
            changed |= self
                .trees
                .entry(change.ax_tree_id.clone())
                .or_default()
                .apply(update);
        }
        let changed_tree = self.trees.get_mut(&change.ax_tree_id).filter(|_| changed);
        if let Some(tree) = changed_tree {
            tree.prune();
        }
        self.count(changed)
    }

    /// Chromium's `OnAccessibilityLocationChange`, as JSON.
    pub(crate) fn moved(&mut self, json: &str) -> bool {
        let Ok(moves) = serde_json::from_str::<Vec<Moved>>(json) else {
            return false;
        };
        let mut changed = false;
        for moved in moves {
            let node = self
                .trees
                .get_mut(&moved.ax_tree_id)
                .and_then(|tree| tree.nodes.get_mut(&moved.id));
            if let Some(node) = node {
                let held = (node.location, node.offset_container_id);
                let told = (
                    moved.new_location.bounds,
                    moved.new_location.offset_container_id,
                );
                changed |= held != told;
                (node.location, node.offset_container_id) = told;
            }
        }
        self.count(changed)
    }

    /// The top document scrolled to `x`, `y`.
    pub(crate) fn scrolled(&mut self, x: f64, y: f64) -> bool {
        let is_new_scroll = self.scroll != (x, y);
        self.scroll = (x, y);
        is_new_scroll
    }

    fn build(&self, parent: NodeId, id: &dyn Fn(&str, i32) -> NodeId) -> Built {
        let mut build = Build {
            page: self,
            id,
            nodes: Vec::new(),
            seen: HashSet::new(),
        };
        let top = self
            .top
            .as_deref()
            .and_then(|top| self.trees.get_key_value(top))
            .map(|(top, document)| (top.as_str(), document));
        let roots = top
            .map(|(top, document)| build.node(top, document.root, (0., 0.)))
            .unwrap_or_default();
        let focus = top.map(|(top, document)| {
            let held = document.focused_tree.as_deref().unwrap_or(top);
            let focus = self.trees.get(held).map_or(0, |held| held.focus);
            id(held, focus)
        });
        let focus = focus.filter(|focus| build.nodes.iter().any(|built| built.id == *focus));
        for built in &mut build.nodes {
            built.root = roots.contains(&built.id);
        }
        Built {
            has_document: top.is_some(),
            changes_applied: self.changes_applied,
            parent,
            nodes: build.nodes,
            roots,
            focus,
        }
    }

    fn count(&mut self, changed: bool) -> bool {
        self.changes_applied += u64::from(changed);
        changed
    }
}

/// The page's nodes as one change of its tree made them, placed on the page unscrolled.
struct Built {
    has_document: bool,
    changes_applied: u64,
    parent: NodeId,
    nodes: Vec<BuiltNode>,
    roots: Vec<NodeId>,
    focus: Option<NodeId>,
}

/// One built node, with the unscrolled page place a reader's Click on it clicks.
struct BuiltNode {
    id: NodeId,
    node: accesskit::Node,
    root: bool,
    viewport: Option<accesskit::Rect>,
    centre: Option<(f64, f64)>,
}

impl Built {
    fn is_of(&self, page: &PageTree, parent: NodeId) -> bool {
        let is_same_change = self.changes_applied == page.changes_applied;
        is_same_change && self.parent == parent
    }

    fn push(
        &self,
        tree: &mut A11ySubtreeBuilder,
        piece: accesskit::Rect,
        scroll: (f64, f64),
        scale: f32,
    ) -> Vec<(NodeId, (f64, f64))> {
        let scale = f64::from(scale);
        let onto_page = Affine::new([1., 0., 0., 1., piece.x0 - scroll.0, piece.y0 - scroll.1]);
        let mut clicks = Vec::new();
        for built in &self.nodes {
            let mut node = built.node.clone();
            if built.root {
                node.set_transform(onto_page);
            }
            if let Some(viewport) = built.viewport {
                node.set_bounds(accesskit::Rect {
                    x0: viewport.x0 + scroll.0,
                    y0: viewport.y0 + scroll.1,
                    x1: viewport.x1 + scroll.0,
                    y1: viewport.y1 + scroll.1,
                });
            }
            let at = built.centre.map(|(x, y)| (x - scroll.0, y - scroll.1));
            if let Some(at) = at.filter(|&at| shows(piece, at)) {
                node.add_action(Action::Click);
                clicks.push((built.id, (at.0 / scale, at.1 / scale)));
            }
            tree.push_child(built.id, node);
        }
        let parent = tree.parent_node();
        parent.set_children(self.roots.clone());
        if let Some(focus) = self.focus {
            parent.set_active_descendant(focus);
        }
        clicks
    }
}

/// One build of a page's nodes.
struct Build<'a> {
    page: &'a PageTree,
    id: &'a dyn Fn(&str, i32) -> NodeId,
    nodes: Vec<BuiltNode>,
    seen: HashSet<NodeId>,
}

impl Build<'_> {
    /// The nodes that stand for node `node` of document `tree`: itself, or,
    /// for a node Chromium marks ignored, its kept descendants. `origin` is
    /// the document's place on the page (an iframe's, for its document).
    fn node(&mut self, tree: &str, node: i32, origin: (f64, f64)) -> Vec<NodeId> {
        let Some(document) = self.page.trees.get(tree) else {
            return Vec::new();
        };
        let Some(data) = document.nodes.get(&node) else {
            return Vec::new();
        };
        let id = (self.id)(tree, node);
        let is_reached_twice = !self.seen.insert(id);
        if is_reached_twice {
            return Vec::new();
        }
        let top = self.page.top.as_deref() == Some(tree);
        let place = self.place(document, data, top, origin);
        let mut children: Vec<NodeId> = data
            .child_ids
            .iter()
            .flat_map(|&child| self.node(tree, child, origin))
            .collect();
        if let Some(inner) = &data.attributes.child_tree_id
            && let Some(document) = self.page.trees.get(inner)
        {
            let inner = inner.clone();
            children.extend(self.node(&inner, document.root, (place.x, place.y)));
        }
        if data.has("ignored") || data.has("invisible") {
            return children;
        }
        let mut converted = convert(data);
        converted.set_children(children);
        converted.set_bounds(rect(place));
        let is_top_root = top && node == document.root;
        if is_top_root {
            converted.set_clips_children();
        }
        let centre = (place.x + place.width / 2., place.y + place.height / 2.);
        self.nodes.push(BuiltNode {
            id,
            node: converted,
            root: false,
            viewport: is_top_root.then(|| rect(place)),
            centre: data.attributes.default_action_verb.as_ref().map(|_| centre),
        });
        vec![id]
    }

    fn place(&self, document: &Tree, data: &Data, top: bool, origin: (f64, f64)) -> Location {
        let (mut x, mut y) = (data.location.x + origin.0, data.location.y + origin.1);
        let (mut at, mut container) = (data.id, data.offset_container_id);
        // ponytail: CSS transforms are not applied; a transformed box reads
        // at its untransformed place
        for _ in 0..64 {
            if container == at {
                break;
            }
            let Some(holder) = document.nodes.get(&container) else {
                break;
            };
            // ponytail: an inner scroller's offset is as of its last update;
            // only the top document's follows every scroll
            let (scroll_x, scroll_y) = match top && container == document.root {
                true => (0., 0.),
                false => (
                    holder.attributes.scroll_x.unwrap_or(0.),
                    holder.attributes.scroll_y.unwrap_or(0.),
                ),
            };
            x += holder.location.x - scroll_x;
            y += holder.location.y - scroll_y;
            (at, container) = (container, holder.offset_container_id);
        }
        Location {
            x,
            y,
            ..data.location
        }
    }
}

fn rect(place: Location) -> accesskit::Rect {
    accesskit::Rect {
        x0: place.x,
        y0: place.y,
        x1: place.x + place.width,
        y1: place.y + place.height,
    }
}

fn shows(piece: accesskit::Rect, (x, y): (f64, f64)) -> bool {
    let is_across_the_page = (0.0..piece.x1 - piece.x0).contains(&x);
    let is_down_the_page = (0.0..piece.y1 - piece.y0).contains(&y);
    is_across_the_page && is_down_the_page
}

/// A Chromium node as an accesskit node: role, name, value and states.
fn convert(data: &Data) -> accesskit::Node {
    let attributes = &data.attributes;
    let role = role(data);
    let mut node = accesskit::Node::new(role);
    if let Some(name) = attributes.name.as_deref().filter(|name| !name.is_empty()) {
        node.set_label(name);
        // the adapters name a Label by its value
        if role == Role::Label {
            node.set_value(name);
        }
    }
    if let Some(value) = &attributes.value {
        node.set_value(value.as_str());
    }
    if let Some(description) = &attributes.description {
        node.set_description(description.as_str());
    }
    if let Some(placeholder) = &attributes.placeholder {
        node.set_placeholder(placeholder.as_str());
    }
    let level = attributes.hierarchical_level;
    if let Some(from_zero) = level.and_then(|level| level.checked_sub(1)) {
        node.set_level(from_zero);
    }
    if let Some(url) = &attributes.url {
        node.set_url(url.as_str());
    }
    if let Some(selected) = attributes.selected {
        node.set_selected(selected);
    }
    match attributes.checked_state.as_deref() {
        Some("true") => node.set_toggled(Toggled::True),
        Some("false") => node.set_toggled(Toggled::False),
        Some("mixed") => node.set_toggled(Toggled::Mixed),
        _ => {}
    }
    match attributes.restriction.as_deref() {
        Some("disabled") => node.set_disabled(),
        Some("readOnly") => node.set_read_only(),
        _ => {}
    }
    if data.has("required") {
        node.set_required();
    }
    if data.has("expanded") {
        node.set_expanded(true);
    } else if data.has("collapsed") {
        node.set_expanded(false);
    }
    node
}

/// Chromium's role as accesskit's: the same names (accesskit took
/// Chromium's), but for text and its fields; one accesskit lacks is a plain
/// container.
fn role(data: &Data) -> Role {
    match data.role.as_str() {
        "staticText" | "labelText" => Role::Label,
        "textField" => match data.attributes.input_type.as_deref() {
            Some("password") => Role::PasswordInput,
            Some("email") => Role::EmailInput,
            Some("tel") => Role::PhoneNumberInput,
            Some("url") => Role::UrlInput,
            _ if data.has("multiline") => Role::MultilineTextInput,
            _ => Role::TextInput,
        },
        "searchBox" => Role::SearchInput,
        "textFieldWithComboBox" => Role::EditableComboBox,
        "comboBoxSelect" | "comboBoxMenuButton" | "popUpButton" => Role::ComboBox,
        "toggleButton" => Role::Button,
        role => {
            let named: StrDeserializer<'_, serde::de::value::Error> = role.into_deserializer();
            Role::deserialize(named).unwrap_or(Role::GenericContainer)
        }
    }
}

/// Everything here that names CEF's own types (they clash with gpui's).
mod cef_side {
    use crate::page::Shared;
    use cef::*;
    use std::rc::Rc;

    pub(super) fn set(browser: &Browser, on: bool) {
        if let Some(host) = browser.host() {
            host.set_accessibility_state(if on { State::ENABLED } else { State::DISABLED });
        }
    }

    /// A left click at page point `at`.
    pub(super) fn click(host: &BrowserHost, (x, y): (f64, f64)) {
        let event = MouseEvent {
            x: x as i32,
            y: y as i32,
            modifiers: 0,
        };
        host.send_mouse_move_event(Some(&event), 0);
        for up in [0, 1] {
            host.send_mouse_click_event(Some(&event), MouseButtonType::LEFT, up, 1);
        }
    }

    pub(super) fn handler(shared: Rc<Shared>) -> AccessibilityHandler {
        PageAccessibility::new(shared)
    }

    fn json(value: Option<&mut Value>) -> String {
        CefString::from(&write_json(value, JsonWriterOptions::DEFAULT)).to_string()
    }

    wrap_accessibility_handler! {
        struct PageAccessibility {
            shared: Rc<Shared>,
        }

        impl AccessibilityHandler {
            fn on_accessibility_tree_change(&self, value: Option<&mut Value>) {
                let changed = self.shared.a11y.hears(|tree| tree.changed(&json(value)));
                if changed {
                    self.shared.tell();
                }
            }

            fn on_accessibility_location_change(&self, value: Option<&mut Value>) {
                let moved = self.shared.a11y.hears(|tree| tree.moved(&json(value)));
                if moved {
                    self.shared.tell();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{"ax_tree_id":"top","updates":[{"root_id":1,"tree_data":{"focus_id":1},"nodes":[{"id":1,"role":"rootWebArea","child_ids":[2],"location":{"x":0,"y":0,"width":800,"height":600}},{"id":2,"role":"link","attributes":{"name":"Next","defaultActionVerb":"jump"},"location":{"x":10,"y":900,"width":40,"height":20},"offset_container_id":1}]}]}"#;

    const LINK_MOVED: &str = r#"[{"ax_tree_id":"top","id":2,"new_location":{"bounds":{"x":10,"y":950,"width":40,"height":20},"offset_container_id":1}}]"#;

    fn id(document: &str, node: i32) -> NodeId {
        let document = u64::from(document != "top");
        NodeId((document << 32) | u64::from(node.unsigned_abs()))
    }

    #[test]
    fn a_tree_sent_again_changes_nothing() {
        let mut page = PageTree::default();
        assert!(page.changed(PAGE));
        assert!(!page.changed(PAGE));
        assert_eq!(page.changes_applied, 1);
    }

    #[test]
    fn a_text_box_chromium_makes_anew_changes_nothing() {
        let text = |box_id: i32| {
            format!(
                r#"{{"ax_tree_id":"top","updates":[{{"root_id":1,"tree_data":{{"focus_id":1}},"nodes":[{{"id":1,"role":"rootWebArea","child_ids":[3]}},{{"id":3,"role":"staticText","attributes":{{"name":"Save"}},"child_ids":[{box_id}]}},{{"id":{box_id},"role":"inlineTextBox"}}]}}]}}"#
            )
        };
        let mut page = PageTree::default();
        assert!(page.changed(&text(-7)));
        assert!(!page.changed(&text(-8)));
        let held = &page.trees["top"];
        assert!(held.nodes[&3].child_ids.is_empty());
        assert!(!held.nodes.contains_key(&-8));
    }

    #[test]
    fn a_place_told_again_changes_nothing() {
        let mut page = PageTree::default();
        page.changed(PAGE);
        assert!(page.moved(LINK_MOVED));
        assert!(!page.moved(LINK_MOVED));
        assert!(!page.moved("[]"));
        assert_eq!(page.changes_applied, 2);
    }

    #[test]
    fn a_tree_that_goes_and_comes_back_is_where_the_page_is_scrolled_to() {
        let mut page = PageTree::default();
        page.changed(PAGE);
        page.scrolled(0., 300.);
        page.goes();
        assert!(page.build(NodeId(0), &id).roots.is_empty());
        assert_eq!(page.scroll, (0., 300.));
        assert!(page.changed(PAGE));
        assert!(!page.build(NodeId(0), &id).roots.is_empty());
    }

    /// A frame of a window that is read, as the page's node is given its children.
    fn is_drawn(a11y: &Accessibility) {
        let built = a11y.tree.borrow().build(NodeId(0), &id);
        a11y.built.replace(Some(built));
    }

    #[test]
    fn a_page_owes_its_tree_from_when_it_is_asked_for_until_a_frame_tells_it() {
        let a11y = Accessibility::default();
        assert!(!a11y.hears(|tree| tree.changed(PAGE)), "nobody asked");
        is_drawn(&a11y);
        assert!(!a11y.is_owed());
        assert!(a11y.asks(1));
        assert!(a11y.is_owed());
        assert!(!a11y.asks(1), "asked once");
        assert!(a11y.hears(|tree| tree.changed(PAGE)));
        assert!(a11y.is_owed(), "no frame has it yet");
        is_drawn(&a11y);
        assert!(!a11y.is_owed());
    }

    #[test]
    fn a_browser_given_up_takes_its_tree_along_and_the_next_is_asked_for_its_own() {
        let a11y = Accessibility::default();
        a11y.asks(1);
        a11y.hears(|tree| tree.changed(PAGE));
        is_drawn(&a11y);
        a11y.forgets();
        assert!(!a11y.hears(|tree| tree.changed(PAGE)), "the old one's");
        is_drawn(&a11y);
        assert!(!a11y.is_owed(), "there is no browser to owe it");
        assert!(a11y.asks(2));
        assert!(a11y.is_owed());
        assert!(a11y.hears(|tree| tree.changed(PAGE)));
        is_drawn(&a11y);
        assert!(!a11y.is_owed());
    }

    #[test]
    fn a_scroll_leaves_the_built_nodes_unscrolled() {
        let mut page = PageTree::default();
        page.changed(PAGE);
        let before = page.build(NodeId(0), &id);
        page.scrolled(0., 300.);
        let after = page.build(NodeId(0), &id);
        let link = |built: &Built| {
            let link = built.nodes.iter().find(|node| node.id == id("top", 2));
            link.map(|link| (link.node.bounds(), link.centre))
        };
        assert_eq!(link(&before), link(&after));
        let unscrolled = accesskit::Rect {
            x0: 10.,
            y0: 900.,
            x1: 50.,
            y1: 920.,
        };
        assert_eq!(link(&after), Some((Some(unscrolled), Some((30., 910.)))));
        let root = after.nodes.iter().find(|node| node.root);
        assert!(root.is_some_and(|root| root.node.clips_children() && root.viewport.is_some()));
    }
}

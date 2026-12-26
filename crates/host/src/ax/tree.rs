//! The door's view of one window: the tree gpui last sent turned into the node
//! list every read serves. [`snapshot`] walks the tree in paint order under
//! the topmost modal, drops what is hidden, zero-sized or off the viewport,
//! masks what is secret, and words the states and actions; [`door_ids`]
//! gives each node its stable id, which names the window a view stands in only
//! where two windows of one program would share it. The rest are the shapes of
//! answers: [`compact`], [`offers`], [`delta`], [`nearest`].
use super::*;
use gpui_kit::accesskit::{Affine, HasPopup, Invalid, Live, Orientation, Rect};

pub(super) const ACTIONS: [(Action, &str); 9] = [
    (Action::Click, "press"),
    (Action::Focus, "focus"),
    (Action::SetValue, "set_value"),
    (Action::Increment, "increment"),
    (Action::Decrement, "decrement"),
    (Action::Expand, "expand"),
    (Action::Collapse, "collapse"),
    (Action::ShowContextMenu, "context_menu"),
    (Action::ScrollIntoView, "scroll_into_view"),
];

pub(super) const COMPOSITES: [&str; 8] = [
    "Tree",
    "ListBox",
    "Menu",
    "MenuBar",
    "Grid",
    "EditableComboBox",
    "RadioGroup",
    "TabList",
];

const MASK: &str = "•••";
const TEXT_MAX: usize = 120;

/// One visible node, as the door reports it.
#[derive(Clone, Debug, Serialize)]
pub struct AxNode {
    pub id: String,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub state: Vec<&'static str>,
    pub actions: Vec<&'static str>,
    #[serde(flatten)]
    pub more: Properties,
    #[serde(rename = "in")]
    pub(super) scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) bounds: Option<[i32; 4]>,
    #[serde(skip)]
    pub(super) node: NodeId,
    #[serde(skip)]
    pub(super) synthetic: bool,
}

impl AxNode {
    pub fn bounds(&self) -> Option<[i32; 4]> {
        self.bounds
    }
}

/// What a node says beyond its role, name, value, states and actions: each
/// key only when the node has it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Properties {
    /// `polite` or `assertive`: how a change inside it is announced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub modal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard_shortcut: Option<String>,
    /// The door id of the focused node inside this composite, or of the row
    /// a field with the keys walks in a list beside it: gpui moves the
    /// tree's focus to the row that claims it, and sets the AccessKit
    /// property only on a web page's node, for the page's own focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_descendant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_in_set: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_of_set: Option<usize>,
    /// `true`, `grammar` or `spelling`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// A field whose text is read and selected, never changed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// `menu`, `listbox`, `tree`, `grid` or `dialog`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_popup: Option<&'static str>,
    /// `horizontal` or `vertical`, on any node that has one; AX-107's probe
    /// presses a composite's arrows by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<&'static str>,
    /// The door id of the nearest ancestor the snapshot has; none at its root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

fn counted(from_zero: Option<usize>) -> Option<usize> {
    from_zero.map(|held| held + 1)
}

impl Properties {
    fn of(node: &gpui_kit::accesskit::Node) -> Self {
        Self {
            live: node.live().and_then(|live| match live {
                Live::Off => None,
                Live::Polite => Some("polite"),
                Live::Assertive => Some("assertive"),
            }),
            modal: node.is_modal(),
            level: counted(node.level()),
            placeholder: node.placeholder().map(truncate),
            keyboard_shortcut: node.keyboard_shortcut().map(str::to_owned),
            position_in_set: counted(node.position_in_set()),
            size_of_set: node.size_of_set(),
            invalid: node.invalid().map(|invalid| match invalid {
                Invalid::True => "true",
                Invalid::Grammar => "grammar",
                Invalid::Spelling => "spelling",
            }),
            required: node.is_required(),
            read_only: node.is_read_only(),
            has_popup: node.has_popup().map(|popup| match popup {
                HasPopup::Menu => "menu",
                HasPopup::Listbox => "listbox",
                HasPopup::Tree => "tree",
                HasPopup::Grid => "grid",
                HasPopup::Dialog => "dialog",
            }),
            orientation: node.orientation().map(|orientation| match orientation {
                Orientation::Horizontal => "horizontal",
                Orientation::Vertical => "vertical",
            }),
            ..Default::default()
        }
    }
}

pub(super) fn in_window(
    node: &gpui_kit::accesskit::Node,
    inherited: Affine,
) -> (Affine, Option<Rect>) {
    let transform = node.transform().map_or(inherited, |own| inherited * *own);
    let rect = node
        .bounds()
        .map(|rect| transform.transform_rect_bbox(rect));
    (transform, rect)
}

/// What stands under `id` as a platform tells it: a scroller's node is one no platform tells, and
/// what it scrolls stands in its place.
fn children(id: NodeId, nodes: &HashMap<NodeId, &gpui_kit::accesskit::Node>) -> Vec<NodeId> {
    let held = nodes.get(&id).map_or(&[][..], |node| node.children());
    held.iter()
        .flat_map(|child| match nodes.get(child).map(|child| child.role()) {
            Some(Role::GenericContainer) => children(*child, nodes),
            _ => vec![*child],
        })
        .collect()
}

/// The visible nodes of `window`'s last tree, in tree order; empty before
/// the window has built one. An active modal returns only its reachable
/// subtree, matching what the door promises a screen reader can reach.
pub fn snapshot(
    name: &str,
    update: Option<&TreeUpdate>,
    window: &Window,
    bounds: bool,
) -> Vec<AxNode> {
    let Some(update) = update else {
        return Vec::new();
    };
    let nodes: HashMap<NodeId, &gpui_kit::accesskit::Node> =
        update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let scale = f64::from(window.scale_factor());
    let viewport = window.viewport_size();
    let (width, height) = (
        f64::from(viewport.width) * scale,
        f64::from(viewport.height) * scale,
    );
    let mut out: Vec<AxNode> = Vec::new();
    let mut paths: Vec<(String, Vec<String>)> = Vec::new();
    let mut parents: Vec<Option<usize>> = Vec::new();
    type Frame = (
        NodeId,
        String,
        String,
        Vec<String>,
        Option<usize>,
        String,
        Affine,
    );
    let mut stack: Vec<Frame> = Vec::new();
    let root = update.tree.as_ref().map_or(NodeId(0), |tree| tree.root);
    let push_children = |stack: &mut Vec<Frame>,
                         id: NodeId,
                         prefix: &str,
                         scope: &str,
                         path: &[String],
                         parent: Option<usize>,
                         transform: Affine| {
        let children = children(id, &nodes);
        let mut seen: HashMap<Role, usize> = HashMap::new();
        let segments: Vec<String> = children
            .iter()
            .map(
                |child| match nodes.get(child).filter(|child| child.author_id().is_none()) {
                    Some(child) => {
                        let nth = seen.entry(child.role()).or_default();
                        *nth += 1;
                        match *nth {
                            1 => format!("{:?}", child.role()),
                            nth => format!("{:?}{nth}", child.role()),
                        }
                    }
                    _ => String::new(),
                },
            )
            .collect();
        for (child, segment) in children.into_iter().zip(segments).rev() {
            stack.push((
                child,
                prefix.to_owned(),
                scope.to_owned(),
                path.to_vec(),
                parent,
                segment,
                transform,
            ));
        }
    };
    let focused = nodes
        .get(&update.focus)
        .and_then(|node| node.active_descendant())
        .filter(|id| nodes.contains_key(id))
        .unwrap_or(update.focus);
    let modal = last_reachable_painted_modal(root, &nodes);
    match modal {
        Some(id) => stack.push((
            id,
            format!("{name}:"),
            name.to_owned(),
            Vec::new(),
            None,
            String::new(),
            Affine::IDENTITY,
        )),
        None => push_children(
            &mut stack,
            root,
            &format!("{name}:"),
            name,
            &[],
            None,
            Affine::IDENTITY,
        ),
    }
    while let Some((id, prefix, scope, mut path, parent, segment, inherited)) = stack.pop() {
        let Some(node) = nodes.get(&id) else { continue };
        if node.is_hidden() {
            continue;
        }
        let synthetic = node.author_id().is_none();
        let (prefix, scope, path) = match node.author_id() {
            Some(author) => match crate::render::view_author(author) {
                Some((program, own)) => {
                    let view = format!("{name}/{program}");
                    if scope != view {
                        let outside = path.join(".");
                        path.clear();
                        path.extend(Some(outside).filter(|outside| !outside.is_empty()));
                    }
                    path.push(own.to_owned());
                    (format!("{name}:{program}/"), view, path)
                }
                None => {
                    path.push(author.to_owned());
                    (prefix, scope, path)
                }
            },
            None => {
                path.push(segment);
                (prefix, scope, path)
            }
        };
        let (transform, rect) = in_window(node, inherited);
        let shown = rect.is_none_or(|r| {
            r.width() > 0.
                && r.height() > 0.
                && r.x1 > 0.
                && r.y1 > 0.
                && r.x0 < width
                && r.y0 < height
        });
        let is_off_the_window = rect.is_some_and(|r| r.y1 <= 0. || r.y0 >= height);
        let takes_its_buttons = node.role() == Role::RadioGroup && is_off_the_window;
        if takes_its_buttons {
            continue;
        }
        let ancestor = if shown { Some(out.len()) } else { parent };
        push_children(&mut stack, id, &prefix, &scope, &path, ancestor, transform);
        if !shown {
            continue;
        }
        let role = node.role();
        let private = node.class_name() == Some(crate::a11y::AX_PRIVATE);
        let secret = private || role == Role::PasswordInput;
        let label = match role {
            Role::Label => node.value().or(node.label()),
            _ => node.label(),
        };
        let name = match (private && !is_text_input(role), label) {
            (true, Some(_)) => MASK.to_owned(),
            (_, label) if node.class_name() == Some(crate::a11y::AX_WHOLE) => {
                label.unwrap_or_default().to_owned()
            }
            (_, label) => truncate(label.unwrap_or_default()),
        };
        let description = node.description().map(|text| {
            if private {
                MASK.to_owned()
            } else {
                truncate(text)
            }
        });
        let value = node
            .value()
            .map(truncate)
            .or_else(|| node.numeric_value().map(|value| value.to_string()))
            .map(|value| if secret { MASK.to_owned() } else { value });
        let mut state = Vec::new();
        if focused == id {
            state.push("focused");
        }
        if node.is_disabled() {
            state.push("disabled");
        }
        match node.is_selected() {
            Some(true) => state.push("selected"),
            Some(false) => state.push("unselected"),
            None => {}
        }
        match node.toggled() {
            Some(Toggled::True) => state.push("checked"),
            Some(Toggled::False) => state.push("unchecked"),
            Some(Toggled::Mixed) => state.push("mixed"),
            None => {}
        }
        match node.is_expanded() {
            Some(true) => state.push("expanded"),
            Some(false) => state.push("collapsed"),
            None => {}
        }
        if node.is_busy() {
            state.push("busy");
        }
        let mut actions = Vec::new();
        if !node.is_disabled() {
            for (action, word) in ACTIONS {
                if node.supports_action(action) {
                    actions.push(word);
                }
            }
            if node.supports_action(Action::Focus) && is_text_input(role) && !node.is_read_only() {
                actions.push("type");
            }
        }
        paths.push((prefix, path));
        parents.push(parent);
        out.push(AxNode {
            id: String::new(),
            role: format!("{role:?}"),
            name,
            description,
            value,
            state,
            actions,
            more: Properties::of(node),
            scope,
            bounds: bounds
                .then_some(())
                .and(rect)
                .map(|r| [r.x0, r.y0, r.x1, r.y1].map(|edge| (edge / scale).round() as i32)),
            node: id,
            synthetic,
        });
    }
    for (node, id) in out.iter_mut().zip(door_ids(&paths)) {
        node.id = id;
    }
    for (index, parent) in parents.iter().enumerate() {
        out[index].more.parent = parent.map(|parent| out[parent].id.clone());
        if out[index].state.contains(&"focused") {
            let focused = out[index].id.clone();
            let mut above = *parent;
            while let Some(at) = above {
                if COMPOSITES.contains(&out[at].role.as_str()) {
                    out[at].more.active_descendant = Some(focused.clone());
                }
                above = parents[at];
            }
        }
    }
    let is_a_field = |id: &NodeId| nodes.get(id).is_some_and(|node| is_text_input(node.role()));
    let field = window.a11y_node_with_keys().filter(is_a_field);
    let walked = field.filter(|field| *field != focused);
    let row = out.iter().find(|node| node.node == focused);
    let row = row.map(|row| row.id.clone());
    if let Some(field) = out.iter_mut().find(|node| Some(node.node) == walked) {
        field.more.active_descendant = row;
    }
    out
}

/// How many headings of level 1 the shell has in the tree, those its page is scrolled past too:
/// a reader still goes to them.
pub fn screen_names(update: Option<&TreeUpdate>) -> usize {
    let Some(update) = update else {
        return 0;
    };
    let nodes: HashMap<NodeId, &gpui_kit::accesskit::Node> =
        update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let root = update.tree.as_ref().map_or(NodeId(0), |tree| tree.root);
    let mut stack = vec![root];
    let mut names = 0;
    while let Some(id) = stack.pop() {
        let Some(node) = nodes.get(&id) else { continue };
        let of_a_view = node.author_id().and_then(crate::render::view_author);
        let passed_by = node.is_hidden() || of_a_view.is_some();
        if passed_by {
            continue;
        }
        let named = node.role() == Role::Heading && counted(node.level()) == Some(1);
        names += usize::from(named);
        stack.extend(node.children());
    }
    names
}

pub fn modal_active(update: Option<&TreeUpdate>) -> bool {
    update.is_some_and(|update| {
        let nodes = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let root = update.tree.as_ref().map_or(NodeId(0), |tree| tree.root);
        last_reachable_painted_modal(root, &nodes).is_some()
    })
}

fn last_reachable_painted_modal(
    root: NodeId,
    nodes: &HashMap<NodeId, &gpui_kit::accesskit::Node>,
) -> Option<NodeId> {
    let mut modal = None;
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(node) = nodes.get(&id) else { continue };
        if node.is_hidden() {
            continue;
        }
        if node.is_modal() {
            modal = Some(id);
        }
        stack.extend(node.children().iter().rev().copied());
    }
    modal
}

pub(super) fn door_ids(paths: &[(String, Vec<String>)]) -> Vec<String> {
    let mut take = vec![1usize; paths.len()];
    let mut ids = loop {
        let ids: Vec<String> = paths
            .iter()
            .zip(&take)
            .map(|((prefix, path), take)| {
                format!(
                    "{prefix}{}",
                    path[path.len().saturating_sub(*take)..].join(".")
                )
            })
            .collect();
        let mut count: HashMap<&str, usize> = HashMap::new();
        for id in &ids {
            *count.entry(id).or_default() += 1;
        }
        let mut widened = false;
        for (index, id) in ids.iter().enumerate() {
            if count[id.as_str()] > 1 && take[index] < paths[index].1.len() {
                take[index] += 1;
                widened = true;
            }
        }
        if !widened {
            break ids;
        }
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    for id in &mut ids {
        let count = seen.entry(id.clone()).or_default();
        *count += 1;
        if *count > 1 {
            *id = format!("{id}~{count}");
        }
    }
    ids
}

fn is_text_input(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::EditableComboBox
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PasswordInput
            | Role::PhoneNumberInput
            | Role::UrlInput
    )
}

fn truncate(text: &str) -> String {
    match text.char_indices().nth(TEXT_MAX) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

pub(super) fn compact(nodes: &[AxNode]) -> Vec<&AxNode> {
    nodes
        .iter()
        .filter(|node| {
            !node.name.is_empty()
                || node.description.is_some()
                || node.value.is_some()
                || !node.state.is_empty()
                || !node.actions.is_empty()
        })
        .collect()
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) struct Offer {
    id: String,
    action: &'static str,
    label: String,
}

pub(super) fn offers(nodes: &[AxNode]) -> Vec<Offer> {
    nodes
        .iter()
        .flat_map(|node| {
            let label = format!("{} {}", node.role, node.name).trim_end().to_owned();
            node.actions.iter().map(move |action| Offer {
                id: node.id.clone(),
                action,
                label: label.clone(),
            })
        })
        .collect()
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Delta {
    appeared: Vec<AxNode>,
    disappeared: Vec<String>,
    changed: Vec<AxNode>,
}

pub(super) fn delta(before: &[AxNode], after: &[AxNode]) -> Delta {
    let old: HashMap<&str, String> = before
        .iter()
        .map(|node| {
            (
                node.id.as_str(),
                serde_json::to_string(node).unwrap_or_default(),
            )
        })
        .collect();
    let new: HashMap<&str, ()> = after.iter().map(|node| (node.id.as_str(), ())).collect();
    let mut delta = Delta::default();
    for node in after {
        match old.get(node.id.as_str()) {
            None => delta.appeared.push(node.clone()),
            Some(was) if *was != serde_json::to_string(node).unwrap_or_default() => {
                delta.changed.push(node.clone())
            }
            Some(_) => {}
        }
    }
    delta.disappeared = before
        .iter()
        .filter(|node| !new.contains_key(node.id.as_str()))
        .map(|node| node.id.clone())
        .collect();
    delta
}

pub(super) fn nearest(id: &str, nodes: &[AxNode]) -> Vec<String> {
    let tail = id
        .split_once(':')
        .map_or(id, |(_, path)| path)
        .to_lowercase();
    let words: Vec<&str> = tail
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut scored: Vec<(usize, &AxNode)> = nodes
        .iter()
        .map(|node| {
            let hay = format!("{} {}", node.name, node.id).to_lowercase();
            (
                words.iter().filter(|word| hay.contains(*word)).count(),
                node,
            )
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored
        .into_iter()
        .take(5)
        .map(|(_, node)| node.id.clone())
        .collect()
}

#[cfg(test)]
mod in_window_tests {
    use super::*;

    #[test]
    fn a_node_is_placed_by_every_transform_above_it() {
        let mut root = gpui_kit::accesskit::Node::new(Role::Group);
        root.set_transform(Affine::translate((100., -300.)));
        let mut link = gpui_kit::accesskit::Node::new(Role::Link);
        link.set_bounds(Rect::new(10., 900., 50., 920.));
        let (onto_page, _) = in_window(&root, Affine::IDENTITY);
        let (_, placed) = in_window(&link, onto_page);
        assert_eq!(placed, Some(Rect::new(110., 600., 150., 620.)));
    }
}

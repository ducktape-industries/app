//! Where the keys go when what held them is drawn no more (AX-127): to the list whose row they were
//! in, else to the Tab stop that stood next after it and still stands, else to the one before it,
//! inside the dialog they were in. The view SDK's `testing/focus.rs` moves a test's keys by this rule.

use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Held {
    View(u64),
    Path(AuthoredPath),
    Field(AuthoredPath),
    Text(AuthoredPath),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stand {
    takes_tab: bool,
    dialog: Option<AuthoredPath>,
}

/// Each with what takes the keys for the list whose row it stands in, where the arrows walk that
/// list.
type Stands = Vec<(Held, Stand, Option<Held>)>;

pub(super) struct Heir {
    lost: FocusHandle,
    to: FocusHandle,
    is_field: bool,
}

pub(super) fn has_links(node: &wire::Node) -> bool {
    matches!(
        node,
        wire::Node::RichText { on_click: Some(_), clickable_ranges, .. }
            if !clickable_ranges.is_empty()
    )
}

/// The child of `node` that is the inside of a dialog.
fn dialog_inside(node: &wire::Node) -> Option<usize> {
    match node {
        wire::Node::Overlay {
            label, children, ..
        } if named_overlay(label, children) => Some(1),
        wire::Node::Sheet { label, .. } if named_sheet(label) => Some(0),
        _ => None,
    }
}

pub(super) fn is_a_dialog(node: &wire::Node) -> bool {
    dialog_inside(node).is_some()
}

/// Whether the Tab key stops anywhere in `root`.
pub(super) fn holds_a_stop(root: &wire::Node, styles: &DrawnStyles) -> bool {
    fn stops(
        node: &wire::Node,
        row: Option<usize>,
        path: &mut AuthoredPath,
        mut around: Around,
        styles: &DrawnStyles,
    ) -> bool {
        let entered_scope = enter_scope(node, row, path);
        let is_a_stop =
            |(held, stand, _): &(Held, Stand, _)| stand.takes_tab || matches!(held, Held::Text(_));
        let found = around.meets(node, path, styles).iter().any(is_a_stop)
            || (node.children().iter().enumerate()).any(|(at, child)| {
                let inside = around.inside(node, at, path);
                stops(child, wire::identity::row(node, at), path, inside, styles)
            });
        if entered_scope {
            path.pop();
        }
        found
    }
    stops(root, None, &mut Vec::new(), Around::default(), styles)
}

/// What takes the keys at the node at `at`, by all that is around it from the root down.
fn stands_at(tree: &wire::Held, at: &[u32], styles: &DrawnStyles) -> Stands {
    let (mut node, mut path) = (tree.root(), Vec::new());
    enter_scope(node, None, &mut path);
    let mut around = Around::default();
    let mut found = around.meets(node, &path, styles);
    for step in at {
        let step = *step as usize;
        let Some(child) = node.children().get(step) else {
            return Vec::new();
        };
        around = around.inside(node, step, &path);
        enter_scope(child, wire::identity::row(node, step), &mut path);
        found = around.meets(child, &path, styles);
        node = child;
    }
    found
}

/// What of the nodes around a node decides whether Tab stops at it, and where its keys go.
#[derive(Clone, Default)]
struct Around {
    dialog: Option<AuthoredPath>,
    list: Option<List>,
    row_of: Option<Held>,
    is_passed: bool,
}

/// The nearest node that holds rows: what takes its keys, where the arrows walk it.
#[derive(Clone)]
struct List {
    walked: Option<Held>,
}

impl Around {
    /// What takes the keys at `node`, which stands at `path`; what is around it is around its
    /// children from here on.
    fn meets(&mut self, node: &wire::Node, path: &AuthoredPath, styles: &DrawnStyles) -> Stands {
        let hidden = Some(gpui_kit::Visibility::Hidden);
        let style = node.style().map(|style| &styles[style]);
        self.is_passed |= style.is_some_and(|style| style.visibility == hidden);
        let interactivity = node.interactivity().unwrap_or(wire::Interactivity::none());
        let takes_the_keys = keys::takes_the_keys(interactivity);
        let is_a_row = interactivity.role.is_some_and(keys::is_a_row) && !takes_the_keys;
        let walked = self.list.as_ref().filter(|_| is_a_row);
        if let Some(walked) = walked.and_then(|list| list.walked.clone()) {
            self.row_of = Some(walked);
            self.is_passed |= !reached::claims(node);
        }
        let stops = (interactivity.tab_stop).unwrap_or(interactivity.tab_index.is_some());
        let mut out = Vec::new();
        match node {
            wire::Node::Field { options, .. } => {
                out.push(self.stands(Held::Field(path.clone()), !options.disabled))
            }
            _ if has_links(node) => out.push(self.stands(Held::Text(path.clone()), false)),
            _ if node.interactivity().is_some() => {
                if node.identity().is_some() {
                    let takes_tab = takes_the_keys && stops;
                    out.push(self.stands(Held::Path(path.clone()), takes_tab));
                }
                if let Some(id) = interactivity.focus_handle {
                    out.push(self.stands(Held::View(id), stops));
                }
            }
            _ => {}
        }
        if interactivity.role.is_some_and(keys::holds_rows) {
            let itself = out.first().map(|(held, ..)| held.clone());
            let walked = itself.filter(|_| takes_the_keys);
            self.list = Some(List { walked });
        }
        out
    }

    fn stands(&self, held: Held, takes_tab: bool) -> (Held, Stand, Option<Held>) {
        let stand = Stand {
            takes_tab: takes_tab && !self.is_passed,
            dialog: self.dialog.clone(),
        };
        (held, stand, self.row_of.clone())
    }

    /// What is around the child of `node` at `at`.
    fn inside(&self, node: &wire::Node, at: usize, path: &AuthoredPath) -> Self {
        match dialog_inside(node) == Some(at) {
            true => Self {
                dialog: Some(path.clone()),
                ..Default::default()
            },
            false => self.clone(),
        }
    }
}

fn heirs(was: &Stands, stays: &[bool]) -> Vec<Option<usize>> {
    let mut heirs = vec![None; was.len()];
    let itself = (was.iter().enumerate()).map(|(at, (held, ..))| (held, at));
    let itself: HashMap<&Held, usize> = itself.collect();
    let mut nearest = HashMap::new();
    for (at, (_, stand, _)) in was.iter().enumerate() {
        heirs[at] = nearest.get(&stand.dialog).copied();
        if stays[at] {
            nearest.insert(&stand.dialog, at);
        }
    }
    nearest.clear();
    for (at, (_, stand, list)) in was.iter().enumerate().rev() {
        let list = (list.as_ref()).and_then(|list| itself.get(list).copied());
        let list = list.filter(|list| stays[*list]);
        let after = nearest.get(&stand.dialog).copied();
        heirs[at] = list.or(after).or(heirs[at]);
        if stays[at] {
            nearest.insert(&stand.dialog, at);
        }
    }
    heirs
}

/// Where the node of the name `path` stands that takes the keys by the view's handle `id`.
fn at_focus_id(tree: &wire::Held, path: &AuthoredPath, id: u64) -> Option<Vec<u32>> {
    let mut found = None;
    tree.each_own(path, &mut |place, node| {
        if index::focus_id(node) == Some(id) {
            found = Some(place.at.clone());
        }
    });
    found
}

impl ViewTree {
    fn handles(&self, held: &Held, cx: &App) -> Vec<FocusHandle> {
        match held {
            Held::View(id) => self
                .view_focus_targets
                .get(id)
                .cloned()
                .into_iter()
                .collect(),
            Held::Path(path) => {
                let target = self.focus_targets.get(path);
                target
                    .map(|(_, handle)| handle.clone())
                    .into_iter()
                    .collect()
            }
            Held::Field(path) => {
                let field = self.fields.get(path);
                field
                    .map(|field| field.focus_handle(cx))
                    .into_iter()
                    .collect()
            }
            Held::Text(path) => (self.links.iter())
                .filter(|(key, _)| {
                    *key == path || key.split_last().is_some_and(|(_, at)| at == path)
                })
                .map(|(_, links)| links.focus.clone())
                .collect(),
        }
    }

    /// What took the keys of `tree`, of all that has a handle, in the order of the document. `ids`
    /// says where the view's handles were that a frame moved since.
    fn took_the_keys(
        &self,
        tree: &wire::Held,
        styles: &DrawnStyles,
        ids: &HashMap<u64, AuthoredPath>,
    ) -> Stands {
        let mut at = BTreeSet::new();
        for path in self.focus_targets.keys().chain(self.fields.keys()) {
            at.extend(tree.at(path));
        }
        for path in self.links.keys() {
            at.extend(tree.at(path));
            at.extend(path.split_last().and_then(|(_, holder)| tree.at(holder)));
        }
        for id in self.view_focus_targets.keys() {
            let path = (ids.get(id)).or_else(|| self.index.with_focus_id(tree, *id));
            at.extend(path.and_then(|path| at_focus_id(tree, path, *id)));
        }
        let stands = at.iter().flat_map(|at| stands_at(tree, at, styles));
        stands.collect()
    }

    /// How `held` stands in the tree now, if it does.
    fn stands_now(&self, held: &Held) -> Option<Stand> {
        let at = match held {
            Held::View(id) => {
                let path = self.index.with_focus_id(&self.tree, *id)?;
                at_focus_id(&self.tree, path, *id)?
            }
            Held::Path(path) | Held::Field(path) | Held::Text(path) => self.tree.at(path)?,
        };
        let stands = stands_at(&self.tree, &at, &self.styles).into_iter();
        let mut itself = stands.filter(|(stands, ..)| stands == held);
        itself.next().map(|(_, stand, _)| stand)
    }

    /// The dialog that takes and gives back the keys around what `command` gives them to: none in one
    /// that another dialog is open in.
    pub(super) fn dialog_around(&self, command: &wire::WidgetCommand) -> Option<AuthoredPath> {
        use wire::WidgetCommand as C;
        let held = match command {
            C::FocusHandle { handle } => Held::View(*handle),
            C::Focus { target } => match frame::is_a_field(self.tree.find(target)) {
                true => Held::Field(target.to_vec()),
                false => Held::Path(target.to_vec()),
            },
            _ => return None,
        };
        let path = self.stands_now(&held)?.dialog?;
        let dialog = self.tree.find(&path)?;
        let inside = dialog.children().get(dialog_inside(dialog)?)?;
        (!has_named_overlay(inside)).then_some(path)
    }

    pub(super) fn names_heirs(
        &mut self,
        before: &wire::Held,
        styles: &DrawnStyles,
        ids: &HashMap<u64, AuthoredPath>,
        cx: &App,
    ) {
        let was = self.took_the_keys(before, styles, ids);
        let now: Vec<_> = was.iter().map(|(held, ..)| self.stands_now(held)).collect();
        let handles = was.iter().map(|(held, ..)| self.handles(held, cx));
        let handles: Vec<_> = handles.collect();
        let stays = |(at, (_, stand, _)): (usize, &(Held, Stand, _))| {
            stand.takes_tab && now[at].as_ref() == Some(stand) && !handles[at].is_empty()
        };
        let stays: Vec<_> = was.iter().enumerate().map(stays).collect();
        let heirs = heirs(&was, &stays);
        for (at, (_, stand, _)) in was.iter().enumerate() {
            if now[at].is_some() {
                continue;
            }
            let entry = || {
                let dialog = stand
                    .dialog
                    .as_ref()
                    .filter(|dialog| self.tree.find(dialog).is_some_and(is_a_dialog))?;
                Some((self.dialogs.get(dialog)?.entry.clone(), false))
            };
            let heir = heirs[at].map(|at| {
                let is_field = matches!(was[at].0, Held::Field(_));
                (handles[at][0].clone(), is_field)
            });
            let Some((to, is_field)) = heir.or_else(entry) else {
                continue;
            };
            for lost in &handles[at] {
                self.names_heir(lost, &to, is_field);
            }
        }
    }

    fn names_heir(&mut self, lost: &FocusHandle, to: &FocusHandle, is_field: bool) {
        for heir in self.heirs.iter_mut().filter(|heir| heir.to == *lost) {
            (heir.to, heir.is_field) = (to.clone(), is_field);
        }
        let openers = (self.dialogs.values_mut())
            .filter_map(|dialog| dialog.opener.as_mut())
            .chain(self.opener.as_mut().map(|(_, opener)| opener));
        for opener in openers.filter(|opener| **opener == *lost) {
            *opener = to.downgrade();
        }
        self.heirs.push(Heir {
            lost: lost.clone(),
            to: to.clone(),
            is_field,
        });
    }

    /// Moves the keys on from what went with the newest frame: from a dialog to its opener, from
    /// anything else to its heir.
    pub(super) fn keys_leave_what_went(&mut self, window: &mut Window, cx: &mut App) {
        if let Some((entry, opener)) = self.opener.take() {
            super::commands::dialog_exit(&entry, opener, window, cx);
        }
        self.heir_takes_the_keys(window, cx);
    }

    /// A field takes the keys from what went only after a key was pressed: under a pointer or a
    /// finger its caret and its keyboard come up where nobody asked for them.
    fn heir_takes_the_keys(&mut self, window: &mut Window, cx: &mut App) {
        let heirs = std::mem::take(&mut self.heirs);
        let Some(heir) = heirs.iter().find(|heir| heir.lost.is_focused(window)) else {
            return;
        };
        if !heir.is_field || window.last_input_was_keyboard() {
            window.focus(&heir.to, cx);
        }
    }
}

//! Where the keys go when what held them is drawn no more (AX-127): to the Tab stop that stood next
//! after it and still stands, else to the one before it, inside the dialog they were in. The view
//! SDK's `testing/focus.rs` moves a test's keys by the same rule.

use super::*;
use std::collections::HashSet;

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

type Stands = Vec<(Held, Stand)>;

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

/// Whether the Tab key stops anywhere in `root`.
pub(super) fn holds_a_stop(root: &wire::Node) -> bool {
    let is_a_stop =
        |(held, stand): &(Held, Stand)| stand.takes_tab || matches!(held, Held::Text(_));
    stands(root).iter().any(is_a_stop)
}

fn stands(root: &wire::Node) -> Stands {
    let mut out = Vec::new();
    stand(root, None, &mut Vec::new(), None, &mut out);
    out
}

fn stand(
    node: &wire::Node,
    row: Option<usize>,
    path: &mut AuthoredPath,
    dialog: Option<&AuthoredPath>,
    out: &mut Stands,
) {
    let entered_scope = enter_scope(node, row, path);
    let mut stands = |held, takes_tab| {
        let dialog = dialog.cloned();
        out.push((held, Stand { takes_tab, dialog }));
    };
    match node {
        wire::Node::Field { options, .. } => stands(Held::Field(path.clone()), !options.disabled),
        _ if has_links(node) => stands(Held::Text(path.clone()), false),
        _ => {
            if let Some(interactivity) = node.interactivity() {
                let holds = interactivity.focusable || interactivity.focus_handle.is_some();
                let stops = (interactivity.tab_stop).unwrap_or(interactivity.tab_index.is_some());
                if node.identity().is_some() {
                    stands(Held::Path(path.clone()), holds && stops);
                }
                if let Some(id) = interactivity.focus_handle {
                    stands(Held::View(id), stops);
                }
            }
        }
    }
    let layer = match node {
        wire::Node::Overlay {
            label, children, ..
        } if named_overlay(label, children) => Some(1),
        wire::Node::Sheet { label, .. } if named_sheet(label) => Some(0),
        _ => None,
    };
    let itself = layer.map(|_| path.clone());
    for (at, child) in node.children().iter().enumerate() {
        let inside = itself.as_ref().filter(|_| layer == Some(at)).or(dialog);
        stand(child, wire::identity::row(node, at), path, inside, out);
    }
    if entered_scope {
        path.pop();
    }
}

/// For each of `was`, the nearest one after it that stays in its dialog, else before it.
fn heirs(was: &Stands, stays: &[bool]) -> Vec<Option<usize>> {
    let mut heirs = vec![None; was.len()];
    let mut nearest = HashMap::new();
    for (at, (_, stand)) in was.iter().enumerate() {
        heirs[at] = nearest.get(&stand.dialog).copied();
        if stays[at] {
            nearest.insert(&stand.dialog, at);
        }
    }
    nearest.clear();
    for (at, (_, stand)) in was.iter().enumerate().rev() {
        heirs[at] = nearest.get(&stand.dialog).copied().or(heirs[at]);
        if stays[at] {
            nearest.insert(&stand.dialog, at);
        }
    }
    heirs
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

    /// `root` comes in the place of the tree drawn now, and leaves out something of it that can hold
    /// the keys; `dialogs` are those it shows.
    pub(super) fn names_heirs(
        &mut self,
        root: &wire::Node,
        dialogs: &HashSet<AuthoredPath>,
        cx: &App,
    ) {
        let was = stands(&self.root);
        let now: HashMap<Held, Stand> = stands(root).into_iter().collect();
        let handles: Vec<_> = was.iter().map(|(held, _)| self.handles(held, cx)).collect();
        let stays = |(at, (held, stand)): (usize, &(Held, Stand))| {
            stand.takes_tab && now.get(held) == Some(stand) && !handles[at].is_empty()
        };
        let stays: Vec<_> = was.iter().enumerate().map(stays).collect();
        let heirs = heirs(&was, &stays);
        for (at, (held, stand)) in was.iter().enumerate() {
            if now.contains_key(held) {
                continue;
            }
            let entry = || {
                let dialog = stand
                    .dialog
                    .as_ref()
                    .filter(|dialog| dialogs.contains(*dialog))?;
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

    /// A field takes the keys from what went only after a key was pressed: under a pointer or a
    /// finger its caret and its keyboard come up where nobody asked for them.
    pub(super) fn heir_takes_the_keys(&mut self, window: &mut Window, cx: &mut App) {
        let heirs = std::mem::take(&mut self.heirs);
        let Some(heir) = heirs.iter().find(|heir| heir.lost.is_focused(window)) else {
            return;
        };
        if !heir.is_field || window.last_input_was_keyboard() {
            window.focus(&heir.to, cx);
        }
    }
}

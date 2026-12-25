//! Where the keys go when what held them is drawn no more (AX-127): to the list whose row they were
//! in, else to the Tab stop that stood next after it and still stands, else to the one before it,
//! inside the dialog they were in. The view SDK's `testing/focus.rs` moves a test's keys by this rule.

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

/// Each with the place in this of the list whose row it stands in, where the arrows walk that list.
type Stands = Vec<(Held, Stand, Option<usize>)>;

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
pub(super) fn holds_a_stop(root: &wire::Node, styles: &DrawnStyles) -> bool {
    let is_a_stop =
        |(held, stand, _): &(Held, Stand, _)| stand.takes_tab || matches!(held, Held::Text(_));
    stands(root, styles).iter().any(is_a_stop)
}

fn stands(root: &wire::Node, styles: &DrawnStyles) -> Stands {
    let mut walk = Walk {
        styles,
        path: Vec::new(),
        out: Vec::new(),
    };
    walk.stand(root, None, Around::default());
    walk.out
}

/// What of the nodes around a node decides whether Tab stops at it, and where its keys go.
#[derive(Clone, Copy, Default)]
struct Around<'a> {
    dialog: Option<&'a AuthoredPath>,
    list: Option<List>,
    row_of: Option<usize>,
    is_passed: bool,
}

/// The nearest node that holds rows: its place among the stands, where the arrows walk it.
#[derive(Clone, Copy)]
struct List {
    walked: Option<usize>,
}

struct Walk<'a> {
    styles: &'a DrawnStyles,
    path: AuthoredPath,
    out: Stands,
}

impl Walk<'_> {
    fn stand(&mut self, node: &wire::Node, row: Option<usize>, mut around: Around) {
        let entered_scope = enter_scope(node, row, &mut self.path);
        let hidden = Some(gpui_kit::Visibility::Hidden);
        let style = node.style().map(|style| &self.styles[style]);
        around.is_passed |= style.is_some_and(|style| style.visibility == hidden);
        let interactivity = node.interactivity().unwrap_or(wire::Interactivity::none());
        let takes_the_keys = keys::takes_the_keys(interactivity);
        let is_a_row = interactivity.role.is_some_and(keys::is_a_row) && !takes_the_keys;
        let walked = around.list.filter(|_| is_a_row);
        if let Some(walked) = walked.and_then(|list| list.walked) {
            around.row_of = Some(walked);
            around.is_passed |= !reached::claims(node);
        }
        let itself = self.out.len();
        let stops = (interactivity.tab_stop).unwrap_or(interactivity.tab_index.is_some());
        match node {
            wire::Node::Field { options, .. } => {
                self.stands(Held::Field(self.path.clone()), !options.disabled, around)
            }
            _ if has_links(node) => self.stands(Held::Text(self.path.clone()), false, around),
            _ if node.interactivity().is_some() => {
                if node.identity().is_some() {
                    let takes_tab = takes_the_keys && stops;
                    self.stands(Held::Path(self.path.clone()), takes_tab, around);
                }
                if let Some(id) = interactivity.focus_handle {
                    self.stands(Held::View(id), stops, around);
                }
            }
            _ => {}
        }
        if interactivity.role.is_some_and(keys::holds_rows) {
            let walked = takes_the_keys.then_some(itself);
            around.list = Some(List { walked });
        }
        let layer = match node {
            wire::Node::Overlay {
                label, children, ..
            } if named_overlay(label, children) => Some(1),
            wire::Node::Sheet { label, .. } if named_sheet(label) => Some(0),
            _ => None,
        };
        let dialog = layer.map(|_| self.path.clone());
        for (at, child) in node.children().iter().enumerate() {
            let inside = dialog.as_ref().filter(|_| layer == Some(at));
            let inside = inside.map_or(around, |dialog| Around {
                dialog: Some(dialog),
                ..Default::default()
            });
            self.stand(child, wire::identity::row(node, at), inside);
        }
        if entered_scope {
            self.path.pop();
        }
    }

    fn stands(&mut self, held: Held, takes_tab: bool, around: Around) {
        let stand = Stand {
            takes_tab: takes_tab && !around.is_passed,
            dialog: around.dialog.cloned(),
        };
        self.out.push((held, stand, around.row_of));
    }
}

fn heirs(was: &Stands, stays: &[bool]) -> Vec<Option<usize>> {
    let mut heirs = vec![None; was.len()];
    let mut nearest = HashMap::new();
    for (at, (_, stand, _)) in was.iter().enumerate() {
        heirs[at] = nearest.get(&stand.dialog).copied();
        if stays[at] {
            nearest.insert(&stand.dialog, at);
        }
    }
    nearest.clear();
    for (at, (_, stand, list)) in was.iter().enumerate().rev() {
        let list = list.filter(|list| stays[*list]);
        let after = nearest.get(&stand.dialog).copied();
        heirs[at] = list.or(after).or(heirs[at]);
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

    pub(super) fn names_heirs(
        &mut self,
        root: &wire::Node,
        styles: &DrawnStyles,
        dialogs: &HashSet<AuthoredPath>,
        cx: &App,
    ) {
        let was = stands(&self.root, &self.styles);
        let now: HashMap<Held, Stand> = (stands(root, styles).into_iter())
            .map(|(held, stand, _)| (held, stand))
            .collect();
        let handles = was.iter().map(|(held, ..)| self.handles(held, cx));
        let handles: Vec<_> = handles.collect();
        let stays = |(at, (held, stand, _)): (usize, &(Held, Stand, _))| {
            stand.takes_tab && now.get(held) == Some(stand) && !handles[at].is_empty()
        };
        let stays: Vec<_> = was.iter().enumerate().map(stays).collect();
        let heirs = heirs(&was, &stays);
        for (at, (held, stand, _)) in was.iter().enumerate() {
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

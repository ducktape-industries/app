//! Where the keys go when what held them is drawn no more (AX-127): to the list whose row they were
//! in, else to the next Tab stop that still stands, else to the one before, in the same dialog and
//! never to a line that parts two panes. The view SDK's `testing/focus.rs` moves a test's keys so.

use super::*;
use gpui_kit::Role;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

#[cfg(test)]
mod tests;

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
    parts_panes: bool,
    dialog: Option<AuthoredPath>,
}

/// Each with what takes the keys for the list whose row it stands in, where the arrows walk that
/// list.
type Stands = Vec<(Held, Stand, Option<Held>)>;

/// What took the keys before a frame and has them no more: where each stood, and its handles.
#[derive(Default)]
struct Lost {
    at: BTreeSet<Vec<u32>>,
    handles: HashMap<Held, Vec<FocusHandle>>,
}

impl Lost {
    fn takes(&mut self, held: Held, at: Option<Vec<u32>>, handle: FocusHandle) {
        if let Some(at) = at {
            self.at.insert(at);
            self.handles.entry(held).or_default().push(handle);
        }
    }
}

pub(super) struct Heir {
    lost: FocusHandle,
    to: FocusHandle,
    is_field: bool,
}

fn heir_of<'a>(heirs: &'a [Heir], lost: &FocusHandle) -> Option<&'a Heir> {
    let mut last: Option<&Heir> = None;
    for heir in heirs {
        let has_them = last.map_or(lost, |last| &last.to);
        if heir.lost == *has_them {
            last = Some(heir);
        }
    }
    last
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

fn is_a_stop_by_itself(node: &wire::Node) -> bool {
    if let wire::Node::Field { options, .. } = node {
        return !options.disabled;
    }
    node.interactivity().is_some_and(|interactivity| {
        let stops = (interactivity.tab_stop).unwrap_or(interactivity.tab_index.is_some());
        stops && keys::takes_the_keys(interactivity)
    })
}

fn stands_at(tree: &wire::Held, places: &[&[u32]], styles: &DrawnStyles) -> Stands {
    let mut descent = Descent {
        styles,
        path: Vec::new(),
        found: Vec::new(),
    };
    descent.goes_down(tree.root(), None, 0, places, Around::default());
    descent.found
}

/// One way down a tree to several places in it.
struct Descent<'a> {
    styles: &'a DrawnStyles,
    path: AuthoredPath,
    found: Stands,
}

impl Descent<'_> {
    fn goes_down(
        &mut self,
        node: &wire::Node,
        row: Option<usize>,
        depth: usize,
        places: &[&[u32]],
        mut around: Around,
    ) {
        let entered_scope = enter_scope(node, row, &mut self.path);
        let stands = around.meets(node, &self.path, self.styles);
        let here = places.iter().filter(|at| at.len() == depth).count();
        if here > 0 {
            self.found.extend(stands);
        }
        for below in places[here..].chunk_by(|a, b| a[depth] == b[depth]) {
            let step = below[0][depth] as usize;
            if let Some(child) = node.children().get(step) {
                let row = wire::identity::row(node, step);
                let inside = around.inside(node, step, &self.path);
                self.goes_down(child, row, depth + 1, below, inside);
            }
        }
        if entered_scope {
            self.path.pop();
        }
    }
}

fn walked_lists_around(tree: &wire::Held, at: &[u32]) -> Vec<Vec<u32>> {
    let is_walked = |node: &wire::Node| {
        node.interactivity().is_some_and(|interactivity| {
            let holds_rows = interactivity.role.is_some_and(keys::holds_rows);
            holds_rows && keys::takes_the_keys(interactivity)
        })
    };
    let mut lists = Vec::new();
    let mut node = tree.root();
    for (depth, step) in at.iter().enumerate() {
        if is_walked(node) {
            lists.push(at[..depth].to_vec());
        }
        let Some(child) = node.children().get(*step as usize) else {
            break;
        };
        node = child;
    }
    lists
}

#[derive(Clone, Copy)]
enum Side {
    After,
    Before,
}

fn nearest_in_its_dialog(
    tree: &wire::Held,
    from: &[u32],
    side: Side,
    is_one: &mut dyn FnMut(&wire::Node, &[u32]) -> bool,
) -> Option<Vec<u32>> {
    let mut itself = tree.root();
    let mut around = Vec::new();
    for step in from {
        around.push(itself);
        itself = itself.children().get(*step as usize)?;
    }
    let mut beside = Beside {
        side,
        at: from.to_vec(),
        is_one,
    };
    let is_below = match side {
        Side::After => beside.meets_among(itself, 0..itself.children().len()),
        Side::Before => false,
    };
    if is_below {
        return Some(beside.at);
    }
    for holder in around.into_iter().rev() {
        let step = beside.at.pop()? as usize;
        if dialog_inside(holder) == Some(step) {
            return None;
        }
        let is_met = match side {
            Side::After => beside.meets_among(holder, step + 1..holder.children().len()),
            Side::Before => beside.meets_among(holder, 0..step) || beside.is_at_one(holder),
        };
        if is_met {
            return Some(beside.at);
        }
    }
    None
}

/// The way through the document from a node to one side of it, which ends at the first that `is_one`.
struct Beside<'a> {
    side: Side,
    at: Vec<u32>,
    is_one: &'a mut dyn FnMut(&wire::Node, &[u32]) -> bool,
}

impl Beside<'_> {
    fn is_at_one(&mut self, node: &wire::Node) -> bool {
        (self.is_one)(node, &self.at)
    }

    fn meets_among(&mut self, holder: &wire::Node, mut steps: Range<usize>) -> bool {
        match self.side {
            Side::After => steps.any(|step| self.meets(holder, step)),
            Side::Before => steps.rev().any(|step| self.meets(holder, step)),
        }
    }

    fn meets(&mut self, holder: &wire::Node, step: usize) -> bool {
        if dialog_inside(holder) == Some(step) {
            return false;
        }
        let node = &holder.children()[step];
        let below = 0..node.children().len();
        self.at.push(step as u32);
        let is_met = match self.side {
            Side::After => self.is_at_one(node) || self.meets_among(node, below),
            Side::Before => self.meets_among(node, below) || self.is_at_one(node),
        };
        if !is_met {
            self.at.pop();
        }
        is_met
    }
}

/// What of the nodes around a node decides whether Tab stops at it, and where its keys go.
#[derive(Clone, Default)]
struct Around {
    dialog: Option<AuthoredPath>,
    list: Option<List>,
    row_of: Option<Held>,
    is_passed: bool,
    parts_panes: bool,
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
        self.is_passed |= styles.hides(node);
        let interactivity = node.interactivity().unwrap_or(wire::Interactivity::none());
        let takes_the_keys = keys::takes_the_keys(interactivity);
        let is_a_row = interactivity.role.is_some_and(keys::is_a_row) && !takes_the_keys;
        let walked = self.list.as_ref().filter(|_| is_a_row);
        if let Some(walked) = walked.and_then(|list| list.walked.clone()) {
            self.row_of = Some(walked);
            self.is_passed |= !reached::claims(node);
        }
        self.parts_panes = interactivity.role == Some(Role::Splitter);
        let stops = is_a_stop_by_itself(node);
        let mut out = Vec::new();
        match node {
            wire::Node::Field { .. } => out.push(self.stands(Held::Field(path.clone()), stops)),
            _ if has_links(node) => out.push(self.stands(Held::Text(path.clone()), false)),
            _ if node.interactivity().is_some() => {
                if node.identity().is_some() {
                    out.push(self.stands(Held::Path(path.clone()), stops));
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
            parts_panes: self.parts_panes,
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
    fn tab_handle(&self, held: &Held) -> Option<FocusHandle> {
        match held {
            Held::View(id) => self.view_focus_targets.get(id).cloned(),
            Held::Path(path) => (self.focus_targets.get(path)).map(|(_, handle)| handle.clone()),
            Held::Field(path) => (self.fields.get(path)).map(|field| field.focus_handle().clone()),
            Held::Text(_) => None,
        }
    }

    fn lost(&self, was: &wire::Held, paths: &HashSet<AuthoredPath>, turn: &index::Turn) -> Lost {
        let has_links = |node: Option<&wire::Node>| node.is_some_and(has_links);
        let mut lost = Lost::default();
        let mut texts: HashSet<&[wire::ElementIdWire]> = HashSet::new();
        for path in paths {
            let now = self.tree.find(path);
            let target = self.focus_targets.get(path);
            if let Some((_, handle)) = target.filter(|(kind, _)| !frame::takes_focus(now, *kind)) {
                lost.takes(Held::Path(path.clone()), was.at(path), handle.clone());
            }
            let field = self.fields.get(path);
            if let Some(field) = field.filter(|_| !frame::is_a_field(now)) {
                lost.takes(
                    Held::Field(path.clone()),
                    was.at(path),
                    field.focus_handle().clone(),
                );
            }
            let loses_links = !has_links(now) && has_links(was.find(path));
            texts.extend(loses_links.then_some(path.as_slice()));
        }
        if !texts.is_empty() {
            for (key, links) in &self.links {
                let of_a_row = || texts.get(key.split_last()?.1);
                if let Some(text) = texts.get(key.as_slice()).or_else(of_a_row) {
                    lost.takes(Held::Text(text.to_vec()), was.at(text), links.focus.clone());
                }
            }
        }
        for id in &turn.focus_ids {
            let handle = self.view_focus_targets.get(id);
            if let Some((handle, path)) = handle.zip(turn.stood.get(id)) {
                lost.takes(Held::View(*id), at_focus_id(was, path, *id), handle.clone());
            }
        }
        lost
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
        let stands = stands_at(&self.tree, &[&at], &self.styles).into_iter();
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

    fn stops_still(&self, held: &Held, stand: &Stand) -> bool {
        stand.takes_tab
            && !stand.parts_panes
            && self.tab_handle(held).is_some()
            && self.stands_now(held).as_ref() == Some(stand)
    }

    fn places_that_decide(
        &self,
        was: &wire::Held,
        styles: &DrawnStyles,
        lost: &BTreeSet<Vec<u32>>,
    ) -> BTreeSet<Vec<u32>> {
        let stops_still = |node: &wire::Node, at: &[u32]| {
            is_a_stop_by_itself(node)
                && (stands_at(was, &[at], styles).iter())
                    .any(|(held, stand, _)| self.stops_still(held, stand))
        };
        let mut ends_a_side =
            |node: &wire::Node, at: &[u32]| lost.contains(at) || stops_still(node, at);
        let mut places = lost.clone();
        for from in lost {
            places.extend(walked_lists_around(was, from));
            for side in [Side::After, Side::Before] {
                places.extend(nearest_in_its_dialog(was, from, side, &mut ends_a_side));
            }
        }
        places
    }

    pub(super) fn names_heirs(
        &mut self,
        was: &wire::Held,
        styles: &DrawnStyles,
        paths: &HashSet<AuthoredPath>,
        turn: &index::Turn,
    ) {
        let Lost { at, handles } = self.lost(was, paths, turn);
        if at.is_empty() {
            return;
        }
        let places = self.places_that_decide(was, styles, &at);
        let places: Vec<_> = places.iter().map(Vec::as_slice).collect();
        let stood = stands_at(was, &places, styles);
        let stays = |(held, stand, _): &(Held, Stand, _)| {
            !handles.contains_key(held) && self.stops_still(held, stand)
        };
        let stays: Vec<_> = stood.iter().map(stays).collect();
        for ((held, stand, _), heir) in stood.iter().zip(heirs(&stood, &stays)) {
            let Some(lost) = handles.get(held) else {
                continue;
            };
            let entry = || {
                let dialog = stand
                    .dialog
                    .as_ref()
                    .filter(|dialog| self.tree.find(dialog).is_some_and(is_a_dialog))?;
                Some((self.dialogs.get(dialog)?.entry.clone(), false))
            };
            let heir = heir.and_then(|at| {
                let (heir, ..) = &stood[at];
                Some((self.tab_handle(heir)?, matches!(heir, Held::Field(_))))
            });
            let Some((to, is_field)) = heir.or_else(entry) else {
                continue;
            };
            self.heirs.extend(lost.iter().map(|lost| Heir {
                lost: lost.clone(),
                to: to.clone(),
                is_field,
            }));
        }
    }

    fn openers_follow_their_heirs(&mut self) {
        let openers = (self.dialogs.values_mut())
            .filter_map(|dialog| dialog.opener.as_mut())
            .chain(self.opener.as_mut().map(|(_, opener)| opener));
        for opener in openers {
            let heir = opener
                .upgrade()
                .and_then(|lost| heir_of(&self.heirs, &lost));
            if let Some(heir) = heir {
                *opener = heir.to.downgrade();
            }
        }
    }

    /// Moves the keys on from what went with the newest frame: from a dialog to its opener, from
    /// anything else to its heir.
    pub(super) fn keys_leave_what_went(&mut self, window: &mut Window, cx: &mut App) {
        self.openers_follow_their_heirs();
        if let Some((entry, opener)) = self.opener.take() {
            super::commands::dialog_exit(&entry, opener, window, cx);
        }
        self.heir_takes_the_keys(window, cx);
    }

    /// A field takes the keys from what went only after a key was pressed: under a pointer or a
    /// finger its caret and its keyboard come up where nobody asked for them.
    fn heir_takes_the_keys(&mut self, window: &mut Window, cx: &mut App) {
        let heirs = std::mem::take(&mut self.heirs);
        let went = heirs.iter().find(|heir| heir.lost.is_focused(window));
        let Some(heir) = went.and_then(|went| heir_of(&heirs, &went.lost)) else {
            return;
        };
        if !heir.is_field || window.last_input_was_keyboard() {
            window.focus(&heir.to, cx);
        }
    }
}

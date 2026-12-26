//! Who reads a window's accessibility tree, and the tree while any of them does: the OS adapter, from
//! when it comes on to when it goes, and each [`Reading`] of the host's. gpui builds the tree from the
//! first of them to the last.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::A11yCallbacks;
use gpui::accesskit::{self, ActionRequest, TreeUpdate};
use parking_lot::{Mutex, MutexGuard};

/// A window's readers, whichever thread each of them reads on.
#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Readers>>);

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Readers> {
        self.0.lock()
    }

    pub(crate) fn read(&self) -> Reading {
        let mut readers = self.lock();
        if !readers.any() {
            readers.ask_for_the_tree();
        }
        readers.readings += 1;
        drop(readers);
        Reading(self.clone())
    }

    /// Takes gpui's callbacks, and answers those the adapter comes on, acts and goes by.
    pub(crate) fn serve(&self, gpui: A11yCallbacks) -> A11yCallbacks {
        self.lock().gpui = Some(gpui);
        let [coming, acting, going] = [(); 3].map(|()| self.clone());
        A11yCallbacks {
            activation: Box::new(move || coming.lock().adapter_comes()),
            action: Box::new(move |request| {
                acting.lock().act(request);
            }),
            deactivation: Box::new(move || going.lock().adapter_goes()),
        }
    }
}

/// One reading of a window's tree by the host, which ends as this is dropped.
#[must_use]
pub struct Reading(Shared);

impl Drop for Reading {
    fn drop(&mut self) {
        let mut readers = self.0.lock();
        readers.readings -= 1;
        readers.one_went();
    }
}

#[derive(Default)]
pub(crate) struct Readers {
    /// What gpui builds the tree by, while the window is open.
    gpui: Option<A11yCallbacks>,
    readings: usize,
    has_adapter: bool,
    adapter_needs_whole: bool,
    tree: Option<Held>,
}

impl Readers {
    pub(crate) fn any(&self) -> bool {
        self.readings > 0 || self.has_adapter
    }

    pub(crate) fn act(&self, request: ActionRequest) -> bool {
        let Some(gpui) = &self.gpui else {
            return false;
        };
        (gpui.action)(request);
        true
    }

    pub(crate) fn tree(&self) -> Option<TreeUpdate> {
        self.tree.as_ref().map(Held::whole)
    }

    pub(crate) fn has_tree(&self) -> bool {
        self.tree.is_some()
    }

    pub(crate) fn window_closes(&mut self) {
        self.gpui = None;
    }

    /// Takes what a draw tells of the tree, and answers what of it the adapter is told. A draw of a part
    /// tells the part alone, which is no tree to begin with.
    pub(crate) fn hears(&mut self, update: TreeUpdate) -> Option<TreeUpdate> {
        let is_whole = update.tree.is_some();
        let has_a_place = self.any() && (is_whole || self.has_tree());
        if !has_a_place {
            return None;
        }
        let held = self.tree.get_or_insert_with(|| Held::empty(&update));
        let changed = held.apply(update);
        if !self.has_adapter {
            return None;
        }
        match std::mem::take(&mut self.adapter_needs_whole) {
            true => Some(held.whole()),
            false => Some(changed),
        }
    }

    fn adapter_comes(&mut self) -> Option<TreeUpdate> {
        self.has_adapter = true;
        self.adapter_needs_whole = true;
        self.ask_for_the_tree()
    }

    fn adapter_goes(&mut self) {
        self.has_adapter = false;
        self.one_went();
    }

    fn ask_for_the_tree(&self) -> Option<TreeUpdate> {
        self.gpui.as_ref().and_then(|gpui| (gpui.activation)())
    }

    fn one_went(&mut self) {
        if self.any() {
            return;
        }
        self.tree = None;
        if let Some(gpui) = &self.gpui {
            (gpui.deactivation)();
        }
    }
}

struct Held {
    nodes: HashMap<accesskit::NodeId, accesskit::Node>,
    tree: Option<accesskit::Tree>,
    tree_id: accesskit::TreeId,
    focus: accesskit::NodeId,
}

impl Held {
    fn empty(update: &TreeUpdate) -> Self {
        Self {
            nodes: HashMap::new(),
            tree: None,
            tree_id: update.tree_id,
            focus: update.focus,
        }
    }

    fn apply(&mut self, update: TreeUpdate) -> TreeUpdate {
        let changed: Vec<(accesskit::NodeId, accesskit::Node)> = update
            .nodes
            .into_iter()
            .filter(|(id, node)| self.nodes.get(id) != Some(node))
            .collect();
        let adopted: HashSet<accesskit::NodeId> = changed
            .iter()
            .flat_map(|(_, node)| node.children().iter().copied())
            .collect();
        let mut dropped = Vec::new();
        for (id, node) in &changed {
            if let Some(old) = self.nodes.insert(*id, node.clone()) {
                dropped.extend_from_slice(old.children());
            }
        }
        while let Some(id) = dropped.pop() {
            if adopted.contains(&id) {
                continue;
            }
            if let Some(old) = self.nodes.remove(&id) {
                dropped.extend_from_slice(old.children());
            }
        }
        if update.tree.is_some() {
            self.tree.clone_from(&update.tree);
        }
        self.tree_id = update.tree_id;
        self.focus = update.focus;
        TreeUpdate {
            nodes: changed,
            ..update
        }
    }

    fn whole(&self) -> TreeUpdate {
        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<(accesskit::NodeId, bool)> =
            self.tree.iter().map(|tree| (tree.root, false)).collect();
        while let Some((id, below_done)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if below_done {
                nodes.push((id, node.clone()));
            } else {
                stack.push((id, true));
                stack.extend(node.children().iter().rev().map(|child| (*child, false)));
            }
        }
        TreeUpdate {
            nodes,
            tree: self.tree.clone(),
            tree_id: self.tree_id,
            focus: self.focus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::accesskit::{Node, NodeId, Role, Tree};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn update(nodes: Vec<(NodeId, Node)>) -> TreeUpdate {
        TreeUpdate {
            nodes,
            tree: Some(Tree::new(NodeId(0))),
            tree_id: accesskit::TreeId::ROOT,
            focus: NodeId(0),
        }
    }

    fn parent(children: &[u64]) -> Node {
        let mut node = Node::new(Role::Group);
        node.set_children(children.iter().copied().map(NodeId).collect::<Vec<_>>());
        node
    }

    fn named(label: &str) -> Node {
        let mut node = Node::new(Role::Label);
        node.set_label(label);
        node
    }

    fn ids(update: &TreeUpdate) -> Vec<u64> {
        update.nodes.iter().map(|(id, _)| id.0).collect()
    }

    #[test]
    fn a_frame_hands_on_only_the_nodes_it_changed() {
        let first = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("two")),
        ]);
        let mut held = Held::empty(&first);
        assert_eq!(ids(&held.apply(first)), vec![0, 1, 2]);
        let second = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("deux")),
        ]);
        assert_eq!(ids(&held.apply(second)), vec![2]);
        assert_eq!(ids(&held.whole()), vec![1, 2, 0]);
    }

    #[test]
    fn a_child_its_parent_lets_go_leaves_the_held_tree() {
        let first = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("two")),
        ]);
        let mut held = Held::empty(&first);
        held.apply(first);
        let second = update(vec![(NodeId(0), parent(&[1])), (NodeId(1), named("one"))]);
        assert_eq!(ids(&held.apply(second)), vec![0]);
        assert_eq!(ids(&held.whole()), vec![1, 0]);
        assert!(!held.nodes.contains_key(&NodeId(2)));
    }

    fn whole(label: &str) -> TreeUpdate {
        update(vec![(NodeId(0), parent(&[1])), (NodeId(1), named(label))])
    }

    /// The same tree as it is held: each node after those in it.
    fn ordered(label: &str) -> TreeUpdate {
        update(vec![(NodeId(1), named(label)), (NodeId(0), parent(&[1]))])
    }

    fn part(label: &str) -> TreeUpdate {
        TreeUpdate {
            tree: None,
            ..update(vec![(NodeId(1), named(label))])
        }
    }

    /// A window's readers, the adapter's callbacks, and whether gpui builds the tree.
    fn served() -> (Shared, A11yCallbacks, Arc<AtomicBool>) {
        let readers = Shared::default();
        let builds = Arc::new(AtomicBool::new(false));
        let [on, off] = [(); 2].map(|()| builds.clone());
        let adapter = readers.serve(A11yCallbacks {
            activation: Box::new(move || {
                on.store(true, Ordering::SeqCst);
                None
            }),
            action: Box::new(|_| {}),
            deactivation: Box::new(move || off.store(false, Ordering::SeqCst)),
        });
        (readers, adapter, builds)
    }

    #[test]
    fn a_tree_is_built_from_the_first_reading_to_the_end_of_the_last() {
        let (readers, _adapter, builds) = served();
        assert!(!builds.load(Ordering::SeqCst));
        let first = readers.read();
        assert!(builds.load(Ordering::SeqCst), "it is read");
        assert!(!readers.lock().has_tree(), "nothing was drawn for it yet");
        readers.lock().hears(whole("one"));
        let second = readers.read();
        assert!(readers.lock().has_tree(), "the second finds it standing");
        drop(first);
        assert!(builds.load(Ordering::SeqCst), "the second still reads");
        assert!(readers.lock().has_tree());
        drop(second);
        assert!(!builds.load(Ordering::SeqCst), "nobody reads it");
        assert!(!readers.lock().any());
        assert!(!readers.lock().has_tree(), "it is as old as the last frame");
    }

    #[test]
    fn an_adapter_keeps_its_tree_when_a_reading_ends() {
        let (readers, adapter, builds) = served();
        (adapter.activation)();
        assert_eq!(readers.lock().hears(whole("one")), Some(ordered("one")));
        drop(readers.read());
        assert!(builds.load(Ordering::SeqCst), "the adapter still reads");
        let told = readers.lock().hears(part("two"));
        assert_eq!(told.as_ref().map(ids), Some(vec![1]));
        (adapter.deactivation)();
        assert!(!builds.load(Ordering::SeqCst), "nobody reads it");
        assert!(!readers.lock().has_tree());
    }

    #[test]
    fn a_reading_keeps_its_tree_when_the_adapter_goes_and_gives_one_that_comes_the_whole() {
        let (readers, adapter, builds) = served();
        let reading = readers.read();
        assert_eq!(readers.lock().hears(whole("one")), None, "no adapter");
        (adapter.activation)();
        let told = readers.lock().hears(part("two"));
        assert_eq!(told, Some(ordered("two")), "all of it, not the part");
        (adapter.deactivation)();
        assert!(builds.load(Ordering::SeqCst), "it is still read");
        assert_eq!(readers.lock().tree(), Some(ordered("two")));
        assert_eq!(readers.lock().hears(part("three")), None, "it went");
        drop(reading);
        assert!(!builds.load(Ordering::SeqCst), "nobody reads it");
    }

    #[test]
    fn a_part_drawn_between_two_readings_is_no_tree_of_the_second() {
        let (readers, _adapter, _builds) = served();
        let first = readers.read();
        readers.lock().hears(whole("one"));
        drop(first);
        readers.lock().hears(part("two"));
        assert!(!readers.lock().has_tree(), "nobody reads it");
        let _second = readers.read();
        readers.lock().hears(part("three"));
        assert!(!readers.lock().has_tree(), "a part is no tree");
        readers.lock().hears(whole("four"));
        assert_eq!(readers.lock().tree(), Some(ordered("four")));
    }

    #[test]
    fn a_reading_ends_after_its_window_as_before_it() {
        let (readers, adapter, builds) = served();
        let reading = readers.read();
        readers.lock().window_closes();
        builds.store(false, Ordering::SeqCst);
        drop(reading);
        assert!((adapter.activation)().is_none());
        assert!(!builds.load(Ordering::SeqCst), "gpui is asked nothing more");
        assert!(!readers.lock().act(ActionRequest {
            action: accesskit::Action::Focus,
            target_tree: accesskit::TreeId::ROOT,
            target_node: NodeId(1),
            data: None,
        }));
    }
}

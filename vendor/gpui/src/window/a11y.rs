//! Accessibility support, provided by [AccessKit][accesskit].
//!
//! For a guide to making your app accessible, see the
//! [Accessibility chapter](https://gpui.rs/docs/app/accessibility/) of the GPUI
//! documentation.
//!
//! ## Architecture
//!
//! ```text
//!                              ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           ┌─▶│ AccessKit Adapter (MacOS)      │◀─▶│ MacOS System APIs   │
//!                           │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//! ┌──────┐   ┌───────────┐  │  ┌────────────────────────────────┐   ┌─────────────────────┐
//! │ GPUI │◀─▶│ AccessKit │◀─┼─▶│ AccessKit Adapter (Windows)    │◀─▶│ Windows System APIs │
//! └──────┘   └───────────┘  │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//!                           │  ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           └─▶│ AccessKit Adapter (Linux)      │◀─▶│ dbus                │
//!                              └────────────────────────────────┘   └─────────────────────┘
//! ```
//!
//! In order for GPUI apps to be usable for people using assistive technology,
//! we must do a few things:
//! - Inform the system when the UI changes meaningfully. This includes:
//!   - Reporting new/removed/changed UI elements
//!   - *Not* reporting irrelevant UI changes, e.g. an invisible `div()` being
//!     added.
//!   - Reporting the appearance and capabilities of each UI element. For example:
//!     - What does this piece of text say?
//!     - How far along is this progress bar?
//!     - Can this node be focused?
//!     - Can this node have a value directly assigned? (e.g. a slider)
//! - Allowing the system to interact with the UI by dispatching actions to
//!   nodes. Note that AccessKit has its own [`Action`] type, which is not the
//!   [`crate::Action`] trait.
//! - Activate and deactivate accessibility features when requested by the
//!   system.
//!
//! Activating and deactivating at the right time is trivial, so I won't go into
//! detail here. The other two are almost orthogonal in implementation.
//!
//! The state for both lives in the [`A11y`] struct in this module.
//!
//! ### Reporting UI changes
//!
//! Every frame, we build a [`TreeUpdate`] and send it to the platform-specific
//! adapter. A [`TreeUpdate`] is a representation of a subset of the UI tree.
//! When the adapter receives the update, it diffs it against the previous
//! update, and calls platform-specific APIs to inform screen readers about the
//! changes. Nodes may have been created, destroyed, or updated.
//!
//! Each node has an ID, and this ID *should* be stable across frames. If a
//! node's ID changes, then, from AccessKit's point of view, it is a different
//! node.
//!
//! We derive the node ID from the [`GlobalElementId`] in
//! [`GlobalElementId::accesskit_node_id`]. Nodes without [`GlobalElementId`]s
//! cannot produce an AccessKit [`NodeId`], and so are not included in the
//! accessibility tree. We try to warn when using accessibility APIs on
//! [`div()`] without setting an ID.
//!
//! This all happens in [`Drawable::prepaint`]. The [`A11y`] struct maintains a
//! stack of nodes during prepainting, which we can use to calculate the
//! [`NodeId`]s, and record parent-child relationships. Once all [`Element`]s in
//! a frame have been prepainted, we send the resulting [`TreeUpdate`] object to
//! the adapter and the screen reader can announce the changes.
//!
//! #### Synthetic children
//!
//! Additionally, some nodes can register "synthetic children" using
//! [`Element::a11y_synthetic_children`]. Normally, one accesskit node is pushed
//! for every [`Element`] with a role and id. However, sometimes a single
//! element may want to produce many accesskit nodes. These extra nodes are
//! referred to as "synthetic children" of the element providing a non-default
//! [`Element::a11y_synthetic_children`] implementation.
//!
//! The user is provided a builder-style API using [`A11ySubtreeBuilder`], which
//! allows them to create push nodes that are children of the current node, as
//! well as modify the current node itself. A child that stands somewhere of its
//! own is pushed with its bounds, and is then held as an element's node is.
//!
//! GPUI calls this callback *after* prepainting (and just before popping the
//! corresponding element), since this step may need prepaint information to be
//! available. In the future, we may want to add prepaint information more
//! generally to [`Element::write_a11y_info`], but for now that's not necessary.
//!
//! ### Responding to actions
//!
//! On adapter creation, we provide a callback to the adapter, which can be used
//! to dispatch actions. This callback forwards to [`A11y::action_listeners`], a
//! mapping from [`NodeId`]s to action handlers (basically just `Box<dyn
//! Fn()>`).
//!
//! This is populated in:
//! - [`Window::on_a11y_action`], which is called by:
//! - [`Interactivity::paint`], which is called by:
//! - [`StatefulInteractiveElement::on_a11y_action`], which is a public-facing API
//!
//! These are cleared at the start of a frame, and re-populated during painting.
//!
//! [`NodeId`]: accesskit::NodeId

use crate::*;

pub(crate) mod debug;

use crate::{
    App, Bounds, FocusId, Hitbox, HitboxId, Pixels, Point, ScrollTargetId, SharedString, Window,
};
use accesskit::{Action, NodeId, TreeUpdate};
use gpui_util::collections::{FxHashMap, FxHashSet, FxHasher};
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{mem, ops::Range};

/// The fixed AccessKit node ID used for the root of every window's a11y tree.
pub(crate) const ROOT_NODE_ID: NodeId = NodeId(0);

/// A listener for an accessibility action on a specific node.
pub(crate) type A11yActionListener =
    Box<dyn FnMut(Option<&accesskit::ActionData>, &mut Window, &mut App) + 'static>;

/// Per-window accessibility state.
///
/// Manages the AccessKit tree that is built each frame and the mappings
/// needed to dispatch incoming action requests back to the right elements.
pub(crate) struct A11y {
    /// Whether accessibility has been [forcibly disabled] for this window.
    ///
    /// [forcibly disabled]: crate::Application::new_inaccessible
    force_disabled: bool,
    /// Whether a11y features have been requested by the system.
    ///
    /// Updated by AccessKit using callbacks provided to the adapter. Can change
    /// halfway through a frame.
    active_flag: Arc<AtomicBool>,
    /// Whether a11y features are active for *this specific frame*.
    ///
    /// At the start of each frame, we load [`Self::active_flag`] (using
    /// [`Self::sync_active_flag`]) and use this to determine whether we
    /// should construct a [`TreeUpdate`] for this frame. It's important that
    /// this value is stable within a frame, because the builder API exposed by
    /// this type maintains a stack of nodes and each must be pushed and popped
    /// exactly once.
    ///
    /// At the end of the frame, we re-call [`Self::sync_active_flag`] to
    /// determine whether we should actually send the finished [`TreeUpdate`].
    active_this_frame: bool,
    pub(crate) nodes: A11yNodeBuilder,
    pub(crate) focus_ids: FxHashMap<NodeId, FocusId>,
    pub(crate) node_bounds: FxHashMap<NodeId, Placed>,
    /// The innermost node around each hitbox.
    stands_in: FxHashMap<HitboxId, NodeId>,
    pub(crate) action_listeners: FxHashMap<NodeId, Vec<(Action, A11yActionListener)>>,
    /// The window's title, used to label the root node so assistive
    /// technology can tell windows apart.
    window_title: Option<SharedString>,
    /// The focus id we most recently reported as having no accessibility node,
    /// used to log at most once per focus change rather than every frame.
    last_focus_without_node: Option<FocusId>,
    /// Retains the last tree update (and, in debug builds, per-node provenance)
    /// so it can be dumped via [`crate::Window::debug_a11y_tree_json`].
    debug: debug::A11yDebug,
    /// Whether the last frame built a tree, start to end.
    built: bool,
    last: LastTree,
    part: Option<PartOfTree>,
    /// Maps a view's [`EntityId`] to its `Render` type name
    #[cfg(debug_assertions)]
    pub(crate) view_type_names: FxHashMap<EntityId, &'static str>,
}

/// Where a node was drawn, in the window, and what it stands in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    pub(crate) bounds: Bounds<Pixels>,
    /// The innermost scroller around it.
    pub(crate) scroller: Option<ScrollTargetId>,
    /// The innermost node around it.
    pub(crate) within: Option<NodeId>,
    /// What takes the presses made on it, if it takes any.
    pub(crate) hitbox: Option<HitboxId>,
}

impl Placed {
    fn moved(self, by: Point<Pixels>) -> Self {
        Self {
            bounds: self.bounds + by,
            ..self
        }
    }

    pub(crate) fn rect(&self, scale_factor: f32) -> accesskit::Rect {
        let scaled = |at: Pixels| f64::from(at.0 * scale_factor);
        let (from, to) = (self.bounds.origin, self.bounds.bottom_right());
        accesskit::Rect {
            x0: scaled(from.x),
            y0: scaled(from.y),
            x1: scaled(to.x),
            y1: scaled(to.y),
        }
    }
}

/// The node that stands for a scroller around what it scrolls.
pub(crate) fn scroller_node_id(scroller: ScrollTargetId) -> NodeId {
    let mut hasher = FxHasher::default();
    ("scroller", scroller).hash(&mut hasher);
    NodeId(hasher.finish())
}

/// What a reused view takes from the last frame's tree, beside its nodes.
#[derive(Default)]
struct LastTree {
    whole: bool,
    focus_ids: FxHashMap<NodeId, FocusId>,
    node_bounds: FxHashMap<NodeId, Placed>,
    stands_in: FxHashMap<HitboxId, NodeId>,
    action_listeners: FxHashMap<NodeId, Vec<(Action, A11yActionListener)>>,
}

/// The part of the last frame's tree that a part of the window drawn alone takes the place of.
struct PartOfTree {
    nodes: Range<usize>,
    /// Those of the nodes that no other of them has as a child.
    outermost: Vec<NodeId>,
    /// The innermost node around it.
    around: Option<NodeId>,
    /// What takes the presses made on that one, if it is in the part.
    hitbox: Option<HitboxId>,
    /// Whether it was told something only the tree around it can take.
    outgrew: bool,
}

/// Which of `nodes`, in the order they were completed, none of them has as a child.
fn outermost(nodes: &[(NodeId, accesskit::Node)]) -> Vec<NodeId> {
    let under = (nodes.iter())
        .flat_map(|(_, node)| node.children().iter().copied())
        .collect::<FxHashSet<_>>();
    (nodes.iter())
        .map(|(id, _)| *id)
        .filter(|id| !under.contains(id))
        .collect()
}

impl A11y {
    pub(crate) fn new(
        active_flag: Arc<AtomicBool>,
        force_disabled: bool,
        window_title: Option<SharedString>,
    ) -> Self {
        Self {
            force_disabled,
            active_flag,
            active_this_frame: false,
            nodes: A11yNodeBuilder::new(),
            focus_ids: FxHashMap::default(),
            node_bounds: FxHashMap::default(),
            stands_in: FxHashMap::default(),
            action_listeners: FxHashMap::default(),
            window_title,
            last_focus_without_node: None,
            debug: debug::A11yDebug::default(),
            built: false,
            last: LastTree::default(),
            part: None,
            #[cfg(debug_assertions)]
            view_type_names: FxHashMap::default(),
        }
    }

    /// Logs (once per focus change) that the focused element is not exposed to
    /// assistive technology because it has no accessibility node. When this
    /// happens, screen readers fall back to announcing the whole window instead
    /// of the focused element. The fix is to give the element both an
    /// `.id(...)` and a `.role(...)`.
    pub(crate) fn note_focus_without_node(&mut self, focus_id: FocusId, reason: &str) {
        if self.last_focus_without_node != Some(focus_id) {
            self.last_focus_without_node = Some(focus_id);
            log::info!(
                "a11y: focused element ({focus_id:?}) has no accessibility node \
                 ({reason}); assistive technology will announce the whole window \
                 instead. Give it both an `.id(...)` and a `.role(...)` to expose it."
            );
        }
    }

    pub(crate) fn set_window_title(&mut self, title: impl Into<SharedString>) {
        self.window_title = Some(title.into());
    }

    /// Ensures that [`Self::is_active`] returns up to date information.
    ///
    /// See the docs for [`Self::active_flag`] and [`Self::active_this_frame`]
    /// for more commentary.
    pub(crate) fn sync_active_flag(&mut self) {
        self.active_this_frame = self.is_enabled() && self.active_flag.load(Ordering::SeqCst);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn activate(&self) {
        self.active_flag.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_enabled(&self) -> bool {
        !self.force_disabled
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active_this_frame
    }

    /// Opens the node of a scroller, for what it scrolls to stand in. Its role is the one that
    /// platforms leave out of what they tell, so a list's rows are still the list's own.
    ///
    /// Returns `false` where it opened none: no tree is built, or something else was told since the
    /// scroller's own node closed.
    pub(crate) fn push_scroller(
        &mut self,
        scroller: ScrollTargetId,
        placed: Placed,
        scale_factor: f32,
    ) -> bool {
        let id = scroller_node_id(scroller);
        if !self.is_active() {
            return false;
        }
        if self.nodes.has_node(id) {
            return self.nodes.reopen(id);
        }
        let mut node = accesskit::Node::new(accesskit::Role::GenericContainer);
        node.set_clips_children();
        node.set_bounds(placed.rect(scale_factor));
        self.node_bounds.insert(id, placed);
        self.nodes.push(id, node)
    }

    /// The node that what is drawn now stands in.
    pub(crate) fn innermost(&self) -> Option<NodeId> {
        match &self.part {
            Some(part) if self.nodes.is_at_root() => part.around,
            _ => self.nodes.innermost(),
        }
    }

    /// Holds `hitbox` with the innermost node, if it is over the node's whole box: its element's.
    pub(crate) fn take_hitbox(&mut self, hitbox: &Hitbox) {
        let Some(innermost) = self.innermost().filter(|_| self.is_active()) else {
            return;
        };
        self.stands_in.insert(hitbox.id, innermost);
        let part = (self.part.as_mut()).filter(|_| self.nodes.is_at_root());
        if let Some(part) = part {
            let placed = self.last.node_bounds.get(&innermost);
            if placed.is_some_and(|placed| placed.bounds == hitbox.bounds) {
                part.hitbox.get_or_insert(hitbox.id);
            }
            return;
        }
        let placed = self.node_bounds.get_mut(&innermost);
        if let Some(placed) = placed.filter(|placed| placed.bounds == hitbox.bounds) {
            placed.hitbox.get_or_insert(hitbox.id);
        }
    }

    pub(crate) fn set_focusable(&mut self, node_id: NodeId, focus_id: FocusId) {
        self.focus_ids.insert(node_id, focus_id);
    }

    /// Offers assistive technology the focus of a node that is found to be a
    /// Tab stop only once what it holds is painted.
    pub(crate) fn offer_focus(&mut self, node_id: NodeId) {
        if self.is_active() {
            self.nodes.offer_focus(node_id);
        }
    }

    /// Report `node_id` as the currently-focused node, if it is present in the
    /// tree.
    ///
    /// Must only be called once per frame.
    pub(crate) fn set_focus(&mut self, node_id: NodeId) {
        // A focused node must have been registered as focusable this frame.
        if !self.focus_ids.contains_key(&node_id) {
            if cfg!(debug_assertions) {
                panic!("set_focus called for a node that was not registered with set_focusable");
            } else {
                log::warn!(
                    "a11y: set_focus called for a node that was not registered with \
                     set_focusable ({node_id:?})"
                );
            }
        }
        if self.nodes.has_node(node_id) {
            // The focused element is properly exposed; reset the dedup so a
            // later focus on a node-less element logs again.
            self.last_focus_without_node = None;
            self.nodes.set_focus(node_id);
        } else {
            // The element registered a focus handle and an id, but never got a
            // node because it has no role.
            if let Some(focus_id) = self.focus_ids.get(&node_id).copied() {
                self.note_focus_without_node(focus_id, "it has an id but no role");
            }
        }
    }

    pub(crate) fn set_active_descendant(&mut self, node_id: NodeId) {
        // The active descendant must be a descendant of the focused container,
        // not the focused node itself.
        if self.nodes.node_is_focused(node_id) {
            if cfg!(debug_assertions) {
                panic!("set_active_descendant called on the focused node");
            } else {
                log::warn!("a11y: set_active_descendant called on the focused node ({node_id:?})");
            }
            return;
        }
        if self.nodes.has_node(node_id) && self.nodes.focus_is_ancestor_of_current() {
            self.nodes.set_active_descendant(node_id);
        } else if let Some(part) = &mut self.part
            && self.nodes.focus.is_none()
        {
            part.outgrew = true;
        }
    }

    /// The node an element that names the focused element as its owner claims for it.
    pub(crate) fn stand_for_focus(&mut self, node_id: NodeId) {
        if self.nodes.has_node(node_id) {
            self.nodes.set_active_descendant(node_id);
        }
    }

    pub(crate) fn node_with_keys(&self) -> Option<NodeId> {
        self.debug.focus().0
    }

    /// Clear per-frame state and push the root node to start a new frame.
    pub(crate) fn begin_frame(&mut self) {
        self.last = LastTree {
            whole: mem::take(&mut self.built),
            focus_ids: mem::take(&mut self.focus_ids),
            node_bounds: mem::take(&mut self.node_bounds),
            stands_in: mem::take(&mut self.stands_in),
            action_listeners: mem::take(&mut self.action_listeners),
        };
        self.nodes.begin_frame(self.window_title.as_ref());
    }

    /// Notes that this frame builds no tree, so the next has none to take nodes from.
    pub(crate) fn skip_frame(&mut self) {
        self.built = false;
    }

    /// Whether the nodes at `range` of the last frame's tree can stand in this one.
    pub(crate) fn can_replay(&self, range: Range<usize>) -> bool {
        !self.is_active()
            || self.last.whole
                && (self.debug.nodes(range).iter()).all(|(id, _)| !self.nodes.has_node(*id))
    }

    /// Takes the nodes at `range` of the last frame's tree, which hold every node under them, as
    /// children of the current one, each told where a scroll has it now, or the box `refitted` has for
    /// it. Those of `hitboxes`, which come with them, that stand in none of them stand in the current
    /// one now.
    pub(crate) fn replay(
        &mut self,
        range: Range<usize>,
        hitboxes: &[Hitbox],
        scrolled: Point<Pixels>,
        refitted: &FxHashMap<NodeId, Bounds<Pixels>>,
        scale_factor: f32,
    ) {
        if !self.is_active() {
            return;
        }
        let nodes = self.debug.take_nodes(range);
        let under = (nodes.iter())
            .flat_map(|(_, node)| node.children().iter().copied())
            .collect::<FxHashSet<_>>();
        let taken = nodes.iter().map(|(id, _)| *id).collect::<FxHashSet<_>>();
        let [x, y] = [scrolled.x, scrolled.y].map(|by| f64::from(by.0 * scale_factor));
        let last = &mut self.last;
        for (id, mut node) in nodes {
            if let Some(told) = node.bounds() {
                node.set_bounds(accesskit::Rect {
                    x0: told.x0 + x,
                    y0: told.y0 + y,
                    x1: told.x1 + x,
                    y1: told.y1 + y,
                });
            }
            self.focus_ids
                .extend(last.focus_ids.remove(&id).map(|focus| (id, focus)));
            let mut placed = last.node_bounds.remove(&id);
            if let Some(placed) = &mut placed {
                *placed = placed.moved(scrolled);
                if let Some(bounds) = refitted.get(&id) {
                    placed.bounds = *bounds;
                    node.set_bounds(placed.rect(scale_factor));
                }
            }
            self.node_bounds.extend(placed.map(|placed| (id, placed)));
            let listeners = last.action_listeners.remove(&id);
            self.action_listeners
                .extend(listeners.map(|listeners| (id, listeners)));
            #[cfg(debug_assertions)]
            if let Some(info) = self.debug.take_node_info(&id) {
                self.nodes.record_node_info(id, info);
            }
            self.nodes.take_in(id, node, !under.contains(&id));
        }
        for hitbox in hitboxes {
            let stood_in = self.last.stands_in.get(&hitbox.id).copied();
            match stood_in.filter(|node| taken.contains(node)) {
                Some(node) => {
                    self.stands_in.insert(hitbox.id, node);
                }
                None => self.take_hitbox(hitbox),
            }
        }
        let (focus, active_descendant) = self.debug.focus();
        let was_taken = |id: &NodeId| taken.contains(id);
        let focus = focus.filter(was_taken);
        let active_descendant = active_descendant.filter(was_taken);
        self.nodes.carry_focus(focus, active_descendant);
    }

    /// Finalize the tree and produce a [`TreeUpdate`] for the platform adapter.
    pub(crate) fn end_frame(&mut self, frame: debug::FrameDebugInfo) -> TreeUpdate {
        let update = self.nodes.finalize();
        self.debug.capture(
            &update,
            self.nodes.focus,
            self.nodes.active_descendant,
            self.window_title.as_ref(),
            frame,
        );
        #[cfg(debug_assertions)]
        self.debug.capture_node_info(&self.nodes.node_info);
        self.built = true;
        update
    }

    /// Begins to build a part of the last frame's tree again, in the place of its nodes at `range`.
    /// False where the tree around them goes by one of them.
    pub(crate) fn begin_part(&mut self, range: Range<usize>, around: Option<NodeId>) -> bool {
        if !self.is_active() {
            return true;
        }
        let nodes = self.debug.nodes(range.clone());
        let (_, active_descendant) = self.debug.focus();
        if (nodes.iter()).any(|(id, _)| Some(*id) == active_descendant) {
            return false;
        }
        let outermost = outermost(nodes);
        self.begin_frame();
        self.part = Some(PartOfTree {
            nodes: range,
            outermost,
            around,
            hitbox: None,
            outgrew: false,
        });
        true
    }

    /// The nodes outside the part that go by what it is now, by their places in the last frame's tree,
    /// with None for the root. There are none where the part can stand where it stood, with what is
    /// around it as it is.
    pub(crate) fn reached_by_part(&self) -> Vec<Option<usize>> {
        let Some(part) = &self.part else {
            return Vec::new();
        };
        let was = self.debug.nodes(part.nodes.clone());
        let was = was.iter().map(|(id, _)| *id).collect::<FxHashSet<_>>();
        let came = (self.nodes.all_nodes.iter()).filter(|(id, _)| !was.contains(id));
        let mut reached = (came.filter_map(|(id, _)| self.debug.place_of(*id)))
            .map(Some)
            .collect::<Vec<_>>();
        if part.outgrew || self.nodes.under_root() != part.outermost {
            reached.push(part.around.and_then(|around| self.debug.place_of(around)));
        }
        reached
    }

    /// Puts the part in the last frame's tree, and answers what is told of it, if anything is.
    pub(crate) fn graft(&mut self, hitboxes: &[Hitbox]) -> Option<TreeUpdate> {
        let part = self.part.take()?;
        let nodes = self.nodes.end_part();
        let was = self.debug.graft(part.nodes, nodes.clone());
        #[cfg(debug_assertions)]
        self.debug.graft_node_info(&was, &self.nodes.node_info);

        self.built = mem::take(&mut self.last.whole);
        let mut last = mem::take(&mut self.last);
        for id in &was {
            last.focus_ids.remove(id);
            last.node_bounds.remove(id);
            last.action_listeners.remove(id);
        }
        self.join(last);
        let hitboxes = hitboxes.iter().map(|hitbox| hitbox.id);
        let hitboxes = hitboxes.collect::<FxHashSet<_>>();
        self.stands_in.retain(|id, _| hitboxes.contains(id));
        let stands = |id: HitboxId| hitboxes.contains(&id);
        let around = (part.around).and_then(|node| self.node_bounds.get_mut(&node));
        if let Some(placed) = around.filter(|placed| !placed.hitbox.is_some_and(stands)) {
            placed.hitbox = part.hitbox;
        }

        let stands = |id: &NodeId| !was.contains(id);
        let (was_focused, was_active) = self.debug.focus();
        let focus = self.nodes.focus.or(was_focused.filter(stands));
        let active = (self.nodes.active_descendant).or(was_active.filter(stands));
        self.debug.set_focus(focus, active);
        let is_told = !nodes.is_empty() || !was.is_empty();
        is_told.then(|| TreeUpdate {
            nodes,
            tree: None,
            tree_id: accesskit::TreeId::ROOT,
            focus: active.or(focus).unwrap_or(ROOT_NODE_ID),
        })
    }

    /// Leaves the last frame's tree as it was before the part.
    pub(crate) fn take_back_part(&mut self) {
        let Some(part) = self.part.take() else {
            return;
        };
        let nodes = self.nodes.end_part();
        self.debug.put_back(part.nodes, nodes);
        self.built = mem::take(&mut self.last.whole);
        let last = mem::take(&mut self.last);
        self.join(last);
    }

    /// Takes the rest of the last frame's tree to the nodes built since.
    fn join(&mut self, mut last: LastTree) {
        last.focus_ids.extend(self.focus_ids.drain());
        last.node_bounds.extend(self.node_bounds.drain());
        last.stands_in.extend(self.stands_in.drain());
        last.action_listeners.extend(self.action_listeners.drain());
        self.focus_ids = last.focus_ids;
        self.node_bounds = last.node_bounds;
        self.stands_in = last.stands_in;
        self.action_listeners = last.action_listeners;
    }

    /// Every node a reader is told of, with where it stands and which of `hitboxes` takes its press.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn told(&self, hitboxes: &[Hitbox]) -> Vec<String> {
        let mut told = (self.debug.every_node().iter())
            .map(|(id, node)| {
                let placed = self.node_bounds.get(id);
                let pressed = placed.and_then(|placed| placed.hitbox);
                let pressed = pressed.map(|pressed| {
                    let mut ids = hitboxes.iter().map(|hitbox| hitbox.id);
                    ids.position(|id| id == pressed)
                });
                let stands = placed.map(|at| (at.bounds, at.scroller, at.within));
                let listens = self.action_listeners.get(id).map_or(0, Vec::len);
                format!("{id:?} {node:?} at {stands:?}, pressed by {pressed:?}, hears {listens}")
            })
            .collect::<Vec<_>>();
        told.sort();
        told.push(format!("{:?} has the focus", self.debug.focus()));
        told
    }

    pub(crate) fn debug_tree_json(&self) -> Option<String> {
        self.debug.to_json()
    }
}

/// Builder API for synthetic children. See the docs for
/// [`Element::a11y_synthetic_children`].
pub struct A11ySubtreeBuilder<'a> {
    parent_id: NodeId,
    nodes: &'a mut A11yNodeBuilder,
    node_bounds: &'a mut FxHashMap<NodeId, Placed>,
    /// What a child stands in, at the parent's own bounds.
    placed: Placed,
    scale_factor: f32,
    /// Provenance of the real element whose `a11y_synthetic_children` is
    /// running.
    #[cfg(debug_assertions)]
    creator: debug::NodeCreator,
}

impl<'a> A11ySubtreeBuilder<'a> {
    pub(crate) fn new(
        parent_id: NodeId,
        a11y: &'a mut A11y,
        placed: Placed,
        scale_factor: f32,
    ) -> Self {
        Self {
            parent_id,
            nodes: &mut a11y.nodes,
            node_bounds: &mut a11y.node_bounds,
            placed,
            scale_factor,
            #[cfg(debug_assertions)]
            creator: debug::NodeCreator::default(),
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn with_creator(mut self, creator: debug::NodeCreator) -> Self {
        self.creator = creator;
        self
    }

    /// Derive a [`NodeId`] for a synthetic child.
    ///
    /// The generated ID is based on the hash of `key`, as well as the parent's
    /// ID. This means that `key`s must be unique within the same
    /// [`Element::a11y_synthetic_children`] call, but may be duplicated across
    /// different calls.
    pub fn synthetic_node_id(&self, key: impl Hash) -> NodeId {
        let mut hasher = std::hash::DefaultHasher::default();
        self.parent_id.0.hash(&mut hasher);
        key.hash(&mut hasher);
        NodeId(hasher.finish())
    }

    /// Append a synthetic leaf node as a child of this element's node.
    ///
    /// Returns `false` if a node with this id is already present in the tree,
    /// in which case the node is discarded.
    pub fn push_child(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        let pushed = self.nodes.push_leaf(id, node);
        #[cfg(debug_assertions)]
        if pushed {
            self.nodes.record_node_info(
                id,
                debug::NodeDebugInfo {
                    synthetic: true,
                    view: self.creator.view,
                    element_id: self.creator.element_id.clone(),
                    source_location: self.creator.source_location,
                },
            );
        }
        pushed
    }

    /// Append a synthetic leaf node that stands at `bounds` in the window, as an
    /// element's own node does: it is moved with what is scrolled, and
    /// [`Action::ScrollIntoView`] shows it.
    ///
    /// Returns `false` where [`Self::push_child`] does.
    pub fn push_child_at(
        &mut self,
        id: NodeId,
        mut node: accesskit::Node,
        bounds: Bounds<Pixels>,
    ) -> bool {
        let placed = Placed {
            bounds,
            ..self.placed
        };
        node.set_bounds(placed.rect(self.scale_factor));
        let pushed = self.push_child(id, node);
        if pushed {
            self.node_bounds.insert(id, placed);
        }
        pushed
    }

    /// Report a synthetic child as the focused one while this element, or one
    /// around it, has the focus, as
    /// [`StatefulInteractiveElement::aria_active_descendant`] reports an element.
    pub fn set_active_descendant(&mut self, id: NodeId) {
        let has_the_focus = |focus: NodeId| self.nodes.ids_stack.contains(&focus);
        if self.nodes.has_node(id) && self.nodes.focus.is_some_and(has_the_focus) {
            self.nodes.set_active_descendant(id);
        }
    }

    /// A mutable reference to the parent node.
    pub fn parent_node(&mut self) -> &mut accesskit::Node {
        self.nodes
            .current_node_mut()
            .expect("A11ySubtreeBuilder exists only while its element's node is on the stack")
    }
}

pub(crate) struct A11yNodeBuilder {
    ids_stack: SmallVec<[NodeId; 16]>,
    nodes_stack: SmallVec<[accesskit::Node; 16]>,
    /// This is the exact type required by accesskit, so we can't just make it a
    /// `FxHashMap<NodeId, Node>` to remove the need for `seen_ids`
    all_nodes: Vec<(NodeId, accesskit::Node)>,
    seen_ids: FxHashSet<NodeId>,
    /// The node that GPUI considers focused. Note that this may be different to
    /// what is reported to accesskit - see [`Self::active_descendant`]
    focus: Option<NodeId>,
    /// If a node calls `.aria_active_descendant()`, AND an ancestor is focused,
    /// override it as the focused node. This supports the "active descendant"
    /// pattern, which allows a focused container to act as if a descendant is
    /// focused.
    active_descendant: Option<NodeId>,
    #[cfg(debug_assertions)]
    node_info: FxHashMap<NodeId, debug::NodeDebugInfo>,
}

/// How far the tree was built at a point in a frame.
pub(crate) struct A11yMark {
    nodes: usize,
    children: usize,
    focus: Option<NodeId>,
    active_descendant: Option<NodeId>,
}

impl A11yNodeBuilder {
    /// How many nodes are complete.
    pub(crate) fn len(&self) -> usize {
        self.all_nodes.len()
    }

    pub(crate) fn mark(&self) -> A11yMark {
        A11yMark {
            nodes: self.len(),
            children: (self.nodes_stack.last()).map_or(0, |node| node.children().len()),
            focus: self.focus,
            active_descendant: self.active_descendant,
        }
    }

    /// Takes back every node made under the current one since `mark`.
    pub(crate) fn rewind(&mut self, mark: A11yMark) {
        for (id, _) in self.all_nodes.drain(mark.nodes..) {
            self.seen_ids.remove(&id);
        }
        if let Some(node) = self.nodes_stack.last_mut() {
            let children = node.children()[..mark.children].to_vec();
            node.set_children(children);
        }
        self.focus = mark.focus;
        self.active_descendant = mark.active_descendant;
    }

    /// Adds a node that is complete, with the nodes under it added on their own.
    fn take_in(&mut self, id: NodeId, node: accesskit::Node, to_current: bool) {
        self.seen_ids.insert(id);
        if to_current && let Some(parent) = self.nodes_stack.last_mut() {
            parent.push_child(id);
        }
        self.all_nodes.push((id, node));
    }

    /// Reports the focus of the last frame's tree among the nodes just taken in.
    fn carry_focus(&mut self, focus: Option<NodeId>, active_descendant: Option<NodeId>) {
        self.focus = self.focus.or(focus);
        self.active_descendant = self.active_descendant.or(active_descendant);
    }

    fn under_root(&self) -> &[NodeId] {
        (self.nodes_stack.first()).map_or(&[], |root| root.children())
    }

    /// The nodes of a part, without the root it was built under.
    fn end_part(&mut self) -> Vec<(NodeId, accesskit::Node)> {
        self.ids_stack.clear();
        self.nodes_stack.clear();
        mem::take(&mut self.all_nodes)
    }

    fn new() -> Self {
        Self {
            ids_stack: SmallVec::new(),
            nodes_stack: SmallVec::new(),
            all_nodes: Vec::new(),
            seen_ids: FxHashSet::default(),
            focus: None,
            active_descendant: None,
            #[cfg(debug_assertions)]
            node_info: FxHashMap::default(),
        }
    }

    /// Records provenance for a node already pushed this frame. Debug builds only.
    #[cfg(debug_assertions)]
    pub(crate) fn record_node_info(&mut self, id: NodeId, info: debug::NodeDebugInfo) {
        self.node_info.insert(id, info);
    }

    #[must_use]
    fn can_push(&mut self, id: NodeId) -> bool {
        debug_assert!(!self.ids_stack.is_empty(), "node pushed before push_root");

        if !self.seen_ids.insert(id) {
            debug_assert!(
                false,
                "Duplicate a11y node id: {id:?}. In a release build, this node would be silently discarded from the a11y tree."
            );
            return false;
        }

        true
    }

    /// Push a new node onto the stack. It becomes a child of the current
    /// top-of-stack node.
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.nodes_stack.last_mut() {
            parent.push_child(id);
        }
        self.ids_stack.push(id);
        self.nodes_stack.push(node);
        true
    }

    fn innermost(&self) -> Option<NodeId> {
        self.ids_stack.last().copied()
    }

    fn is_at_root(&self) -> bool {
        self.ids_stack.len() <= 1
    }

    /// Puts the node popped last back on the stack, if it is `id`.
    fn reopen(&mut self, id: NodeId) -> bool {
        let last = self.all_nodes.pop_if(|(last, _)| *last == id);
        if let Some((id, node)) = last {
            self.ids_stack.push(id);
            self.nodes_stack.push(node);
            return true;
        }
        false
    }

    /// Add a leaf node as a child of the current top-of-stack node, without
    /// pushing it onto the stack. Semantically equivalent to a [`Self::push`]
    /// followed by a [`Self::pop`].
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push_leaf(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.nodes_stack.last_mut() {
            parent.push_child(id);
        }
        self.all_nodes.push((id, node));
        true
    }

    pub(crate) fn current_node_mut(&mut self) -> Option<&mut accesskit::Node> {
        self.nodes_stack.last_mut()
    }

    /// Pop the current node off the stack and finalize it into the all_nodes
    /// list.
    pub(crate) fn pop(&mut self) {
        debug_assert!(self.ids_stack.len() > 1, "pop would remove the root node");

        if let (Some(id), Some(node)) = (self.ids_stack.pop(), self.nodes_stack.pop()) {
            self.all_nodes.push((id, node));
        }
    }

    fn offer_focus(&mut self, id: NodeId) {
        let mut built = self.all_nodes.iter_mut().rev();
        if let Some((_, node)) = built.find(|(built, _)| *built == id) {
            node.add_action(accesskit::Action::Focus);
        }
    }

    /// Push the root node to start a new frame.
    fn begin_frame(&mut self, window_title: Option<&SharedString>) {
        self.all_nodes.clear();
        self.ids_stack.clear();
        self.nodes_stack.clear();
        self.seen_ids.clear();
        #[cfg(debug_assertions)]
        self.node_info.clear();
        let mut root_node = accesskit::Node::new(accesskit::Role::Window);
        if let Some(title) = window_title {
            root_node.set_label(title.to_string());
        }

        self.ids_stack.push(ROOT_NODE_ID);
        self.nodes_stack.push(root_node);
        self.focus = None;
        self.active_descendant = None;
    }

    /// Returns whether a node with the given ID has been pushed in this frame.
    pub(crate) fn has_node(&self, id: NodeId) -> bool {
        id == ROOT_NODE_ID || self.seen_ids.contains(&id)
    }

    /// Returns whether `id` is the node currently reported as focused.
    pub(crate) fn node_is_focused(&self, id: NodeId) -> bool {
        self.focus == Some(id)
    }

    pub(crate) fn focus_is_ancestor_of_current(&self) -> bool {
        let Some(focus) = self.focus else {
            return false;
        };

        // The current node is on top of the stack; everything below it is an
        // ancestor.
        let ancestor_count = self.ids_stack.len().saturating_sub(1);
        self.ids_stack[..ancestor_count].contains(&focus)
    }

    pub(crate) fn set_active_descendant(&mut self, id: NodeId) {
        if self
            .active_descendant
            .is_some_and(|existing| existing != id)
        {
            if cfg!(debug_assertions) {
                panic!("active descendant claimed by multiple nodes in one frame");
            } else {
                log::warn!(
                    "a11y: multiple nodes claimed the active descendant this frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.active_descendant = Some(id);
    }

    pub(crate) fn set_focus(&mut self, id: NodeId) {
        if self.focus.is_some() {
            if cfg!(debug_assertions) {
                panic!("set_focus called more than once in a single frame");
            } else {
                log::warn!(
                    "a11y: set_focus called more than once in a single frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.focus = Some(id);
    }

    fn finalize(&mut self) -> TreeUpdate {
        // Stack should contain only the root node
        debug_assert_eq!(self.ids_stack.len(), 1);
        debug_assert_eq!(self.ids_stack[0], ROOT_NODE_ID);

        if self.ids_stack.len() != 1 {
            log::error!(
                "a11y: Stack imbalance at end of frame: expected 1 (root), got {}. \
                 Some elements may have pushed without popping.",
                self.ids_stack.len()
            );
        }

        // Pop remaining nodes (should just be the root).
        while !self.ids_stack.is_empty() {
            if let (Some(id), Some(node)) = (self.ids_stack.pop(), self.nodes_stack.pop()) {
                self.all_nodes.push((id, node));
            }
        }

        let focus = match self.active_descendant {
            Some(id) if self.has_node(id) => id,
            Some(id) => {
                if cfg!(debug_assertions) {
                    panic!("active_descendant set to {id:?}, which is not in the tree");
                } else {
                    log::warn!("active_descendant set to {id:?}, which is not in the tree");
                    self.focus.unwrap_or(ROOT_NODE_ID)
                }
            }

            _ => self.focus.unwrap_or(ROOT_NODE_ID),
        };

        let nodes = std::mem::take(&mut self.all_nodes);
        let update = TreeUpdate {
            nodes,
            tree: Some(accesskit::Tree::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus,
        };

        Self::repair_tree_update(update)
    }

    /// Accesskit panics on invalid [`TreeUpdate`]s. This function defensively
    /// checks invariants that accesskit panics on, and tries to fix them.
    fn repair_tree_update(mut update: TreeUpdate) -> TreeUpdate {
        let node_ids: FxHashSet<NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();

        // Focus must point to a node in the tree.
        if !node_ids.contains(&update.focus) {
            log::error!(
                "a11y: Focused node {:?} is not in the tree ({} nodes). \
                 Falling back to root. This is a bug in the a11y tree builder.",
                update.focus,
                update.nodes.len()
            );
            update.focus = ROOT_NODE_ID;
        }

        // Every child reference must point to a node in the update.
        for (id, node) in &mut update.nodes {
            let has_invalid_child = node
                .children()
                .iter()
                .any(|child_id| !node_ids.contains(child_id));
            if has_invalid_child {
                let children = node.children();
                let invalid_count = children
                    .iter()
                    .filter(|child_id| !node_ids.contains(child_id))
                    .count();
                log::error!(
                    "a11y: Node {:?} references {} children not present in the tree. \
                     Stripping invalid child references.",
                    id,
                    invalid_count
                );
                let valid: Vec<NodeId> = children
                    .iter()
                    .copied()
                    .filter(|child_id| node_ids.contains(child_id))
                    .collect();
                node.set_children(valid);
            }
        }

        update
    }
}

#[cfg(test)]
mod tests {
    // Import specific items rather than glob-importing `super`, which would pull
    // in gpui's own `test` attribute macro and shadow the standard one.
    use super::{A11y, A11yNodeBuilder, A11ySubtreeBuilder, Placed, ROOT_NODE_ID};
    use crate::{Bounds, FocusId, Pixels, point, px, size};
    use accesskit::{NodeId, Role};
    use std::sync::{Arc, atomic::AtomicBool};

    fn test_node() -> accesskit::Node {
        accesskit::Node::new(Role::GenericContainer)
    }

    fn new_builder() -> A11yNodeBuilder {
        let mut builder = A11yNodeBuilder::new();
        builder.begin_frame(None);
        builder
    }

    fn new_a11y() -> A11y {
        let mut a11y = A11y::new(Arc::new(AtomicBool::new(true)), false, None);
        a11y.begin_frame();
        a11y
    }

    #[test]
    fn accessibility_enabled_is_independent_of_activation() {
        for force_disabled in [false, true] {
            for active in [false, true] {
                let mut a11y = A11y::new(Arc::new(AtomicBool::new(active)), force_disabled, None);
                a11y.sync_active_flag();

                assert_eq!(a11y.is_enabled(), !force_disabled);
                assert_eq!(a11y.is_active(), !force_disabled && active);
            }
        }
    }

    #[test]
    fn active_descendant_honored_when_container_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(item, test_node()));

        // The item is on top of the stack; the focused container is its
        // ancestor, so the claim is honored.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // container
        let update = builder.finalize();
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_honored_for_deep_descendant() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let group = NodeId(2);
        let item = NodeId(3);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(group, test_node()));
        assert!(builder.push(item, test_node()));

        // The item is a grandchild of the focused container; depth doesn't
        // matter, the focused ancestor is still on the stack.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // group
        builder.pop(); // container
        let update = builder.finalize();
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_ignored_when_focus_in_other_subtree() {
        let mut builder = new_builder();
        let focused_container = NodeId(1);
        let focused_leaf = NodeId(2);
        let other_container = NodeId(3);
        let other_item = NodeId(4);

        // First subtree holds real focus.
        assert!(builder.push(focused_container, test_node()));
        assert!(builder.push(focused_leaf, test_node()));
        builder.set_focus(focused_leaf);
        builder.pop(); // focused_leaf
        builder.pop(); // focused_container

        // Second subtree: its item would claim the active descendant, but the
        // focus is not on any of its ancestors, so the gate rejects it.
        assert!(builder.push(other_container, test_node()));
        assert!(builder.push(other_item, test_node()));
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop(); // other_item
        builder.pop(); // other_container

        let update = builder.finalize();
        assert_eq!(update.focus, focused_leaf);
    }

    #[test]
    fn active_descendant_ignored_when_nothing_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        assert!(builder.push(item, test_node()));

        // Nothing is focused (focus defaults to the root window node), so the
        // gate rejects the claim.
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop();
        builder.pop();

        let update = builder.finalize();
        assert_eq!(update.focus, ROOT_NODE_ID);
    }

    #[test]
    fn regular_focus_used_when_no_active_descendant() {
        let mut builder = new_builder();
        let focused = NodeId(1);

        assert!(builder.push(focused, test_node()));
        builder.set_focus(focused);
        builder.pop();

        let update = builder.finalize();
        assert_eq!(update.focus, focused);
    }

    #[test]
    fn focus_is_ancestor_excludes_self_and_non_ancestors() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);

        // With the focused container itself on top, it is not its own (strict)
        // ancestor, so the gate is false.
        assert!(!builder.focus_is_ancestor_of_current());

        assert!(builder.push(item, test_node()));
        // Now the focused container is a strict ancestor of the item on top.
        assert!(builder.focus_is_ancestor_of_current());

        builder.pop();
        builder.pop();
    }

    // The double-claim guard panics only in debug builds; in release it falls
    // back to last-wins with a warning.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn multiple_active_descendant_claims_panic_in_debug() {
        let mut builder = new_builder();
        builder.set_active_descendant(NodeId(1));
        builder.set_active_descendant(NodeId(2));
    }

    // Setting focus twice in one frame means two elements both claimed window
    // focus; that panics in debug and falls back to last-wins in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "set_focus called more than once")
    )]
    fn setting_focus_twice_panics_in_debug() {
        let mut builder = new_builder();
        builder.set_focus(NodeId(1));
        builder.set_focus(NodeId(2));
    }

    // Focusing a node that was never registered as focusable is a bug: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "was not registered with set_focusable")
    )]
    fn set_focus_without_set_focusable() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        // set_focusable was never called for `node`.
        a11y.set_focus(node);
    }

    // The focused node cannot also be its own active descendant: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "on the focused node"))]
    fn set_active_descendant_on_focused_node() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        a11y.set_focusable(node, FocusId::default());
        a11y.set_focus(node);
        a11y.set_active_descendant(node);
    }

    // Two sibling children of a focused container both claim the active
    // descendant (both pass the focus gate). The second claim is a bug: panic
    // in debug, last-wins + warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn two_siblings_claiming_active_descendant() {
        let mut a11y = new_a11y();
        let container = NodeId(1);
        let first = NodeId(2);
        let second = NodeId(3);

        assert!(a11y.nodes.push(container, test_node()));
        a11y.set_focusable(container, FocusId::default());
        a11y.set_focus(container);

        assert!(a11y.nodes.push(first, test_node()));
        a11y.set_active_descendant(first);
        a11y.nodes.pop(); // first

        assert!(a11y.nodes.push(second, test_node()));
        a11y.set_active_descendant(second);
        a11y.nodes.pop(); // second

        a11y.nodes.pop(); // container
    }

    // Node A is focused; node C (a child of the unfocused node B) claims the
    // active descendant. The final tree must still report A as focused.
    #[test]
    fn active_descendant_in_unfocused_subtree_keeps_real_focus() {
        let mut a11y = new_a11y();
        let a = NodeId(1);
        let b = NodeId(2);
        let c = NodeId(3);

        assert!(a11y.nodes.push(a, test_node()));
        a11y.set_focusable(a, FocusId::default());
        a11y.set_focus(a);
        a11y.nodes.pop(); // a

        assert!(a11y.nodes.push(b, test_node()));
        assert!(a11y.nodes.push(c, test_node()));
        a11y.set_active_descendant(c);
        a11y.nodes.pop(); // c
        a11y.nodes.pop(); // b

        let update = a11y.end_frame(Default::default());
        assert_eq!(update.focus, a);
    }

    fn placed(bounds: Bounds<Pixels>, within: NodeId) -> Placed {
        Placed {
            bounds,
            scroller: None,
            within: Some(within),
            hitbox: None,
        }
    }

    #[test]
    fn a_synthetic_child_is_held_as_an_elements_node_is() {
        let mut a11y = new_a11y();
        let parent = NodeId(1);
        let child = NodeId(2);
        let around = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(40.)));
        let its_own = Bounds::new(point(px(10.), px(20.)), size(px(30.), px(10.)));

        assert!(a11y.nodes.push(parent, test_node()));
        let mut builder = A11ySubtreeBuilder::new(parent, &mut a11y, placed(around, parent), 2.);
        assert!(builder.push_child_at(child, test_node(), its_own));
        a11y.nodes.pop();

        let held = a11y.node_bounds[&child];
        assert_eq!(held.bounds, its_own);
        assert_eq!(held.within, Some(parent));
        let update = a11y.end_frame(Default::default());
        let told = update.nodes.iter().find(|(id, _)| *id == child);
        let told = told.and_then(|(_, node)| node.bounds());
        assert_eq!(told, Some(accesskit::Rect::new(20., 40., 80., 60.)));
    }

    #[test]
    fn a_synthetic_child_has_the_focus_only_while_its_element_does() {
        for is_focused in [true, false] {
            let mut a11y = new_a11y();
            let parent = NodeId(1);
            let child = NodeId(2);

            assert!(a11y.nodes.push(parent, test_node()));
            if is_focused {
                a11y.set_focusable(parent, FocusId::default());
                a11y.set_focus(parent);
            }
            let around = placed(Bounds::default(), parent);
            let mut builder = A11ySubtreeBuilder::new(parent, &mut a11y, around, 1.);
            assert!(builder.push_child(child, test_node()));
            builder.set_active_descendant(child);
            a11y.nodes.pop();

            let update = a11y.end_frame(Default::default());
            let expected = if is_focused { child } else { ROOT_NODE_ID };
            assert_eq!(update.focus, expected);
        }
    }
}

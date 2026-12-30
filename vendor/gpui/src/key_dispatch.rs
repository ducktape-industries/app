//! KeyDispatch is where GPUI deals with binding actions to key events.
//!
//! The key pieces to making a key binding work are to define an action,
//! implement a method that takes that action as a type parameter,
//! and then to register the action during render on a focused node
//! with a keymap context:
//!
//! ```ignore
//! actions!(editor,[Undo, Redo]);
//!
//! impl Editor {
//!   fn undo(&mut self, _: &Undo, _window: &mut Window, _cx: &mut Context<Self>) { ... }
//!   fn redo(&mut self, _: &Redo, _window: &mut Window, _cx: &mut Context<Self>) { ... }
//! }
//!
//! impl Render for Editor {
//!   fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
//!     div()
//!       .track_focus(&self.focus_handle(cx))
//!       .key_context("Editor")
//!       .on_action(cx.listener(Editor::undo))
//!       .on_action(cx.listener(Editor::redo))
//!     ...
//!    }
//! }
//!```
//!
//! The keybindings themselves are managed independently by calling cx.bind_keys().
//! (Though mostly when developing Zed itself, you just need to add a new line to
//!  assets/keymaps/default-{platform}.json).
//!
//! ```ignore
//! cx.bind_keys([
//!   KeyBinding::new("cmd-z", Editor::undo, Some("Editor")),
//!   KeyBinding::new("cmd-shift-z", Editor::redo, Some("Editor")),
//! ])
//! ```
//!
//! With all of this in place, GPUI will ensure that if you have an Editor that contains
//! the focus, hitting cmd-z will Undo.
//!
//! In real apps, it is a little more complicated than this, because typically you have
//! several nested views that each register keyboard handlers. In this case action matching
//! bubbles up from the bottom. For example in Zed, the Workspace is the top-level view, which contains Pane's, which contain Editors. If there are conflicting keybindings defined
//! then the Editor's bindings take precedence over the Pane's bindings, which take precedence over the Workspace.
//!
//! In GPUI, keybindings are not limited to just single keystrokes, you can define
//! sequences by separating the keys with a space:
//!
//!  KeyBinding::new("cmd-k left", pane::SplitLeft, Some("Pane"))

use crate::{
    Action, ActionRegistry, App, Bounds, ContentMask, DispatchPhase, EntityId, FocusId,
    GlobalElementId, KeyBinding, KeyContext, Keymap, Keystroke, LayoutId, ModifiersChangedEvent,
    Pixels, Point, Window,
    window::fit::{Apart, LaidBox, Shows, Taking},
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use slotmap::SlotMap;
use smallvec::SmallVec;
use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    hash::Hash,
    iter::successors,
    mem,
    ops::Range,
    rc::Rc,
};

/// ID of a node within `DispatchTree`. Note that these are **not** stable between frames, and so a
/// `DispatchNodeId` should only be used with the `DispatchTree` that provided it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct DispatchNodeId(usize);

pub(crate) struct DispatchTree {
    node_stack: Vec<DispatchNodeId>,
    pub(crate) context_stack: Vec<KeyContext>,
    view_stack: Vec<EntityId>,
    nodes: Vec<DispatchNode>,
    more: SlotMap<MoreId, More>,
    focusable_node_ids: FxHashMap<FocusId, DispatchNodeId>,
    view_node_ids: FxHashMap<EntityId, DispatchNodeId>,
    /// The views drawn in more than one place.
    drawn_twice: FxHashSet<EntityId>,
    keymap: Rc<RefCell<Keymap>>,
    action_registry: Rc<ActionRegistry>,
}

slotmap::new_key_type! {
    struct MoreId;
}

/// Every element of a frame has one, and it is taken from each frame to the next: what few elements
/// have stands apart, so nothing goes over the nodes of a frame that is over.
#[derive(Clone, Copy, Default)]
struct DispatchNode {
    parent: Option<DispatchNodeId>,
    /// The box of the node's element.
    laid: Option<LaidBox>,
    focus_id: Option<FocusId>,
    more: Option<MoreId>,
}

/// What few elements have.
#[derive(Default)]
struct More {
    context: Option<Rc<KeyContext>>,
    listeners: Listeners,
    /// Set where a view is drawn.
    view: Option<ViewNode>,
    /// Set for an element that has one.
    place: Option<KeptPlace>,
    /// Set for an element that floats from another: the handle of that one.
    floats_from: Option<FocusId>,
}

/// Where the box of an element stands, for whoever asks that past the frame it was drawn in. The tree
/// of each frame tells it, as the element is drawn and as its node is taken on without a drawing.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptPlace(Rc<Cell<Option<Bounds<Pixels>>>>);

impl KeptPlace {
    /// None before the element is drawn.
    pub(crate) fn get(&self) -> Option<Bounds<Pixels>> {
        self.0.get()
    }

    fn tell(&self, laid: Option<&LaidBox>) {
        self.0.set(laid.map(|laid| laid.bounds));
    }
}

/// What an element listens to at the keyboard.
#[derive(Default)]
struct Listeners {
    key: Vec<KeyListener>,
    action: Vec<DispatchActionListener>,
    modifiers_changed: Vec<ModifiersChangedListener>,
}

/// What a tree has of a view, at the node of its element.
#[derive(Default)]
struct ViewNode {
    /// None where the same view is around it.
    id: Option<EntityId>,
    /// Set for a view that keeps its drawing, by which its state is found.
    kept_as: Option<GlobalElementId>,
    /// How far the view was taken from where it was drawn.
    scrolled: Point<Pixels>,
    /// Set for a view that keeps its drawing.
    clip: Option<Clip>,
    /// Whether the view was given another size since it was drawn.
    is_fitted: bool,
}

impl More {
    /// The same in the next frame, where `within` clips what is in the element around it. A view's id is
    /// said there anew, and what is asked of the frame before stays.
    fn taken(&mut self, taking: &Taking, within: ContentMask<Pixels>) -> Self {
        let view = self.view.as_mut().map(|view| ViewNode {
            id: None,
            kept_as: view.kept_as.take(),
            scrolled: view.scrolled + taking.by,
            clip: view.clip.map(|clip| {
                let own = clip.own.moved(taking.by);
                let within = own.intersect(&within);
                Clip { own, within }
            }),
            is_fitted: view.is_fitted || !taking.boxes.is_empty(),
        });
        Self {
            context: self.context.clone(),
            listeners: mem::take(&mut self.listeners),
            view,
            place: self.place.clone(),
            floats_from: self.floats_from,
        }
    }
}

/// What clips a view from around it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Clip {
    /// The clip it stands in, inside the view around it, which a scroll of that view takes along.
    pub(crate) own: ContentMask<Pixels>,
    /// The same as everything around that view clips it in turn.
    pub(crate) within: ContentMask<Pixels>,
}

/// Goes through the nodes of a view as this tree takes them from the last one, a run at a time: what
/// lies between two runs is drawn in the element that the first of them ends at.
#[derive(Default)]
pub(crate) struct TakingNodes {
    /// The nodes that the one taken next may lie in, by where they were, and what clips all that lies
    /// in each.
    within: Vec<(DispatchNodeId, ContentMask<Pixels>)>,
    apart: Apart,
    pub(crate) taken: usize,
}

pub(crate) struct ReusedSubtree {
    old_range: Range<usize>,
    new_range: Range<usize>,
    contains_focus: bool,
}

impl ReusedSubtree {
    pub fn refresh_node_id(&self, node_id: DispatchNodeId) -> DispatchNodeId {
        debug_assert!(
            self.old_range.contains(&node_id.0),
            "node {} was not part of the reused subtree {:?}",
            node_id.0,
            self.old_range
        );
        DispatchNodeId((node_id.0 - self.old_range.start) + self.new_range.start)
    }

    pub fn contains_focus(&self) -> bool {
        self.contains_focus
    }
}

/// Where the nodes of a part drawn alone came to lie in the tree they were put in.
pub(crate) struct GraftedNodes {
    under: usize,
    was: Range<usize>,
    count: usize,
}

impl GraftedNodes {
    fn within(&self, node: DispatchNodeId) -> DispatchNodeId {
        DispatchNodeId(node.0 + self.under)
    }

    /// Where a node outside the part is now.
    pub fn moved(&self, node: DispatchNodeId) -> DispatchNodeId {
        match node.0 < self.was.end {
            true => node,
            false => DispatchNodeId(node.0 - self.was.len() + self.count),
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct Replay {
    pub(crate) keystroke: Keystroke,
    pub(crate) bindings: SmallVec<[KeyBinding; 1]>,
}

#[derive(Default, Debug)]
pub(crate) struct DispatchResult {
    pub(crate) pending: SmallVec<[Keystroke; 1]>,
    pub(crate) pending_has_binding: bool,
    pub(crate) bindings: SmallVec<[KeyBinding; 1]>,
    pub(crate) to_replay: SmallVec<[Replay; 1]>,
    pub(crate) context_stack: Vec<KeyContext>,
}

type KeyListener = Rc<dyn Fn(&dyn Any, DispatchPhase, &mut Window, &mut App)>;
type ModifiersChangedListener = Rc<dyn Fn(&ModifiersChangedEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub(crate) struct DispatchActionListener {
    pub(crate) action_type: TypeId,
    pub(crate) listener: Rc<dyn Fn(&dyn Any, DispatchPhase, &mut Window, &mut App)>,
}

fn forget_at<K: Eq + Hash>(nodes: &mut FxHashMap<K, DispatchNodeId>, key: &K, at: DispatchNodeId) {
    if nodes.get(key) == Some(&at) {
        nodes.remove(key);
    }
}

impl DispatchTree {
    pub fn new(keymap: Rc<RefCell<Keymap>>, action_registry: Rc<ActionRegistry>) -> Self {
        Self {
            node_stack: Vec::new(),
            context_stack: Vec::new(),
            view_stack: Vec::new(),
            nodes: Vec::new(),
            more: SlotMap::with_key(),
            focusable_node_ids: FxHashMap::default(),
            view_node_ids: FxHashMap::default(),
            drawn_twice: FxHashSet::default(),
            keymap,
            action_registry,
        }
    }

    pub fn clear(&mut self) {
        self.node_stack.clear();
        self.context_stack.clear();
        self.view_stack.clear();
        self.nodes.clear();
        self.more.clear();
        self.focusable_node_ids.clear();
        self.view_node_ids.clear();
        self.drawn_twice.clear();
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn push_node(&mut self) -> DispatchNodeId {
        self.push(None, None)
    }

    fn push(&mut self, laid: Option<LaidBox>, more: Option<More>) -> DispatchNodeId {
        let parent = self.node_stack.last().copied();
        let node_id = DispatchNodeId(self.nodes.len());

        self.nodes.push(DispatchNode {
            parent,
            laid,
            focus_id: None,
            more: more.map(|more| self.more.insert(more)),
        });
        self.node_stack.push(node_id);
        node_id
    }

    pub fn set_active_node(&mut self, node_id: DispatchNodeId) {
        let next_node_parent = self.nodes[node_id.0].parent;
        while self.node_stack.last().copied() != next_node_parent && !self.node_stack.is_empty() {
            self.pop_node();
        }

        if self.node_stack.last().copied() == next_node_parent {
            self.node_stack.push(node_id);
            if let Some(view_id) = self.view_id(node_id) {
                self.view_stack.push(view_id)
            }
            if let Some(context) = self.context(node_id).cloned() {
                self.context_stack.push(context);
            }
        } else {
            debug_assert_eq!(self.node_stack.len(), 0);

            let mut current_node_id = Some(node_id);
            while let Some(node_id) = current_node_id {
                if let Some(context) = self.context(node_id).cloned() {
                    self.context_stack.push(context);
                }
                if let Some(view_id) = self.view_id(node_id) {
                    self.view_stack.push(view_id);
                }
                self.node_stack.push(node_id);
                current_node_id = self.nodes[node_id.0].parent;
            }

            self.context_stack.reverse();
            self.view_stack.reverse();
            self.node_stack.reverse();
        }
    }

    pub fn set_key_context(&mut self, context: KeyContext) {
        self.active_more().context = Some(Rc::new(context.clone()));
        self.context_stack.push(context);
    }

    pub fn set_focus_id(&mut self, focus_id: FocusId) {
        let node_id = *self.node_stack.last().unwrap();
        self.nodes[node_id.0].focus_id = Some(focus_id);
        self.focusable_node_ids.insert(focus_id, node_id);
    }

    /// Has the keys go up from the active node to the one `focus_id` is of, wherever that is drawn.
    pub fn set_floats_from(&mut self, focus_id: FocusId) {
        self.active_more().floats_from = Some(focus_id);
    }

    pub fn set_view_id(&mut self, view_id: EntityId) {
        if self.view_stack.last().copied() != Some(view_id) {
            let node_id = *self.node_stack.last().unwrap();
            self.active_view().id = Some(view_id);
            if self.view_node_ids.insert(view_id, node_id).is_some() {
                self.drawn_twice.insert(view_id);
            }
            self.view_stack.push(view_id);
        }
    }

    /// Says of the view at the active node that it keeps its drawing in the element state at `id`.
    pub fn set_kept(&mut self, id: GlobalElementId) {
        self.active_view().kept_as = Some(id);
    }

    /// The view nearest `view`, itself first, that keeps its drawing. None where there is none, or
    /// where what `view` draws stands in more than one place.
    pub fn kept_around(&self, view: EntityId) -> Option<EntityId> {
        let node = self.path_up(view)?.find(|node| self.is_kept(*node))?;
        let view = self.view_id(node)?;
        (!self.drawn_twice.contains(&view)).then_some(view)
    }

    /// Whether `view` is drawn.
    pub fn draws(&self, view: EntityId) -> bool {
        self.view_node_ids.contains_key(&view) || self.draws_twice(view)
    }

    /// Whether `view` was drawn at two places, whose node is known at the last of them alone. It
    /// counts as such when either of them goes, until the window is drawn whole.
    pub fn draws_twice(&self, view: EntityId) -> bool {
        self.drawn_twice.contains(&view)
    }

    /// Whether a view that keeps its drawing is around `node`, or at it.
    pub fn is_in_a_kept_view(&self, node: DispatchNodeId) -> bool {
        let mut path = successors(Some(node), |node| self.nodes[node.0].parent);
        path.any(|node| self.is_kept(node))
    }

    /// The nearest view around `view` that keeps its drawing.
    pub fn kept_outside(&self, view: EntityId) -> Option<EntityId> {
        let around = self.nodes[self.view_node_ids.get(&view)?.0].parent?;
        let mut path = successors(Some(around), |node| self.nodes[node.0].parent);
        let node = path.find(|node| self.is_kept(*node))?;
        self.view_id(node)
    }

    /// Whether `inner` is drawn in `outer`.
    pub fn is_within(&self, inner: EntityId, outer: EntityId) -> bool {
        inner != outer
            && (self.path_up(inner).into_iter().flatten())
                .any(|node| self.view_id(node) == Some(outer))
    }

    /// What a view that keeps its drawing keeps it as.
    pub fn kept_as(&self, view: EntityId) -> Option<GlobalElementId> {
        self.view(view)?.kept_as.clone()
    }

    /// Whether the element that `focus` is of is among `nodes`.
    pub fn holds_focus(&self, focus: FocusId, nodes: Range<usize>) -> bool {
        (self.focusable_node_ids.get(&focus)).is_some_and(|node| nodes.contains(&node.0))
    }

    /// Whether the element that `focus` is of is drawn in `view`.
    pub fn has_focus_in(&self, focus: FocusId, view: EntityId) -> bool {
        let node = self.focusable_node_ids.get(&focus).copied();
        let mut path = successors(node, |node| self.nodes[node.0].parent);
        path.any(|node| self.view_id(node) == Some(view))
    }

    fn path_up(&self, view: EntityId) -> Option<impl Iterator<Item = DispatchNodeId>> {
        if self.drawn_twice.contains(&view) {
            return None;
        }
        let node = *self.view_node_ids.get(&view)?;
        Some(successors(Some(node), |node| self.nodes[node.0].parent))
    }

    /// Puts the nodes of `part` in the place of those at `range`. The first one of `part` stands for
    /// the node they lie under, which is the one before `range`: that view was drawn where it stands,
    /// so nothing has taken it from there. `root` is what the layout has that view by, where it is as
    /// large as what it holds: it was laid out for this drawing, and may have come to another root.
    pub fn graft(
        &mut self,
        range: Range<usize>,
        root: Option<LayoutId>,
        part: &mut Self,
    ) -> GraftedNodes {
        for node in range.clone().map(DispatchNodeId) {
            let gone = self.nodes[node.0];
            if let Some(focus_id) = &gone.focus_id {
                forget_at(&mut self.focusable_node_ids, focus_id, node);
            }
            if let Some(view_id) = self.view_id(node) {
                forget_at(&mut self.view_node_ids, &view_id, node);
            }
            self.let_go(gone);
        }
        let grafted = GraftedNodes {
            under: range.start - 1,
            was: range.clone(),
            count: part.nodes.len() - 1,
        };
        let (scrolled, is_fitted) = (part.view_at(DispatchNodeId(0)))
            .map_or_else(Default::default, |view| (view.scrolled, view.is_fitted));
        let view = (self.more_of(grafted.under).view).get_or_insert_default();
        view.scrolled = scrolled;
        view.is_fitted = is_fitted;
        if let Some((laid, root)) = self.nodes[grafted.under].laid.as_mut().zip(root) {
            laid.id = root;
        }
        if grafted.count != range.len() {
            let after =
                (self.nodes[range.end..].iter_mut()).filter_map(|node| node.parent.as_mut());
            let found =
                (self.focusable_node_ids.values_mut()).chain(self.view_node_ids.values_mut());
            for node in after.chain(found) {
                *node = grafted.moved(*node);
            }
        }
        let nodes = part.nodes.drain(1..).map(|node| {
            let more = node.more.and_then(|more| part.more.remove(more));
            DispatchNode {
                parent: node.parent.map(|parent| grafted.within(parent)),
                more: more.map(|more| self.more.insert(more)),
                ..node
            }
        });
        self.nodes.splice(range, nodes);
        (self.focusable_node_ids)
            .extend((part.focusable_node_ids.drain()).map(|(id, node)| (id, grafted.within(node))));
        for (view, node) in part.view_node_ids.drain() {
            let node = grafted.within(node);
            if (self.view_node_ids.insert(view, node)).is_some_and(|other| other != node) {
                self.drawn_twice.insert(view);
            }
        }
        self.drawn_twice.extend(part.drawn_twice.drain());
        grafted
    }

    pub fn pop_node(&mut self) {
        let node = self.node_stack.pop().unwrap();
        if self.context(node).is_some() {
            self.context_stack.pop();
        }
        if self.view_id(node).is_some() {
            self.view_stack.pop();
        }
    }

    /// Says of the view at the active node how far it was taken from where it was drawn.
    pub fn set_scrolled(&mut self, scrolled: Point<Pixels>) {
        self.active_view().scrolled = scrolled;
    }

    /// Says of the view at the active node whether it was given another size since it was drawn.
    pub fn set_fitted(&mut self, is_fitted: bool) {
        self.active_view().is_fitted = is_fitted;
    }

    /// Has `place` be that of the element that is drawn now.
    pub fn set_place(&mut self, place: &KeptPlace) {
        place.tell(self.laid_now());
        self.active_more().place = Some(place.clone());
    }

    pub fn set_laid(&mut self, laid: LaidBox) {
        self.active_node().laid = Some(laid);
    }

    /// The box of the element that is drawn now.
    pub fn laid_now(&self) -> Option<&LaidBox> {
        self.laid(self.active_node_id()?.0)
    }

    /// The same, for a hitbox that is over it.
    pub fn active_laid(&mut self) -> Option<&mut LaidBox> {
        let node = self.active_node_id()?;
        self.nodes[node.0].laid.as_mut()
    }

    /// Says that the element at `node` showed this much of its box as it was drawn.
    pub fn shown(&mut self, node: DispatchNodeId, shows: Shows) {
        if let Some(laid) = &mut self.nodes[node.0].laid {
            laid.shows_more(shows);
        }
    }

    pub fn laid(&self, node: usize) -> Option<&LaidBox> {
        self.nodes.get(node)?.laid.as_ref()
    }

    pub fn parent(&self, node: usize) -> Option<usize> {
        Some(self.nodes.get(node)?.parent?.0)
    }

    /// The boxes of the nodes from `first` on.
    pub fn boxes_since(&self, first: usize) -> impl Iterator<Item = Option<LaidBox>> {
        self.nodes[first..].iter().map(|node| node.laid)
    }

    /// The box of `element` in `view`.
    pub fn box_of(&self, view: EntityId, element: LayoutId) -> Option<LaidBox> {
        let node = self.view_node_ids.get(&view)?.0;
        let mut boxes = self.boxes_since(node).flatten();
        boxes.find(|laid| laid.id == element)
    }

    /// Where the box of `element` in `view` is, if the view was given another size since they were drawn.
    pub fn refitted(&self, view: EntityId, element: LayoutId) -> Option<Bounds<Pixels>> {
        if !self.view(view)?.is_fitted {
            return None;
        }
        self.box_of(view, element).map(|laid| laid.bounds)
    }

    /// Says what clips the view at the active node.
    pub fn set_clip(&mut self, clip: Clip) {
        self.active_view().clip = Some(clip);
    }

    pub fn clip(&self, view_id: EntityId) -> Option<Clip> {
        self.view(view_id)?.clip
    }

    pub fn scrolled(&self, view_id: EntityId) -> Option<Point<Pixels>> {
        Some(self.view(view_id)?.scrolled)
    }

    fn view(&self, view_id: EntityId) -> Option<&ViewNode> {
        self.view_at(*self.view_node_ids.get(&view_id)?)
    }

    fn more(&self, node: DispatchNodeId) -> Option<&More> {
        self.more.get(self.nodes[node.0].more?)
    }

    fn view_at(&self, node: DispatchNodeId) -> Option<&ViewNode> {
        self.more(node)?.view.as_ref()
    }

    fn view_id(&self, node: DispatchNodeId) -> Option<EntityId> {
        self.view_at(node)?.id
    }

    fn is_kept(&self, node: DispatchNodeId) -> bool {
        (self.view_at(node)).is_some_and(|view| view.kept_as.is_some())
    }

    pub fn context(&self, node: DispatchNodeId) -> Option<&KeyContext> {
        self.more(node)?.context.as_deref()
    }

    pub fn key_listeners(&self, node: DispatchNodeId) -> &[KeyListener] {
        (self.more(node)).map_or(&[], |more| more.listeners.key.as_slice())
    }

    pub fn action_listeners(&self, node: DispatchNodeId) -> &[DispatchActionListener] {
        (self.more(node)).map_or(&[], |more| more.listeners.action.as_slice())
    }

    pub fn modifiers_changed_listeners(&self, node: DispatchNodeId) -> &[ModifiersChangedListener] {
        (self.more(node)).map_or(&[], |more| more.listeners.modifiers_changed.as_slice())
    }

    /// The views whose nodes are among `nodes`.
    pub fn views_in(&self, nodes: Range<usize>) -> impl Iterator<Item = EntityId> {
        nodes.filter_map(|node| self.view_id(DispatchNodeId(node)))
    }

    /// Lets go of what `node`, which leaves the tree, has.
    fn let_go(&mut self, node: DispatchNode) {
        if let Some(more) = node.more {
            self.more.remove(more);
        }
    }

    /// Takes a run of the nodes of a view, and leaves the last of them the active one.
    pub fn reuse_nodes(
        &mut self,
        nodes: &mut TakingNodes,
        old_range: Range<usize>,
        source: &mut Self,
        focus: Option<FocusId>,
        taking: &Taking,
        within: ContentMask<Pixels>,
    ) -> ReusedSubtree {
        let new_range = self.nodes.len()..self.nodes.len() + old_range.len();
        let TakingNodes {
            within: source_stack,
            apart,
            taken,
        } = nodes;

        let mut contains_focus = false;
        for at in old_range.clone() {
            let node = source.nodes[at];
            while let Some((source_ancestor, _)) = source_stack.last() {
                if node.parent == Some(*source_ancestor) {
                    break;
                } else {
                    source_stack.pop();
                    self.pop_node();
                }
            }

            let within = source_stack.last().map_or(within, |(_, within)| *within);
            let more = node.more.and_then(|more| source.more.get_mut(more));
            let more = more.map(|more| more.taken(taking, within));
            let clip = (more.as_ref()).and_then(|more| more.view.as_ref()?.clip);
            source_stack.push((DispatchNodeId(at), clip.map_or(within, |clip| clip.within)));
            let parent = node.parent.map(|parent| parent.0);
            let is_apart = apart.holds(at, parent, node.laid.as_ref());
            let laid = (node.laid).map(|laid| laid.taken(taking, *taken, is_apart));
            *taken += 1;
            if let Some(place) = more.as_ref().and_then(|more| more.place.as_ref()) {
                place.tell(laid.as_ref());
            }

            let context = more.as_ref().and_then(|more| more.context.clone());
            self.push(laid, more);
            (self.context_stack).extend(context.as_deref().cloned());
            if let Some(focus_id) = node.focus_id {
                contains_focus |= focus == Some(focus_id);
                self.set_focus_id(focus_id);
            }
            if let Some(view_id) = source.view_id(DispatchNodeId(at)) {
                self.set_view_id(view_id);
            }
        }

        ReusedSubtree {
            old_range,
            new_range,
            contains_focus,
        }
    }

    /// Leaves the nodes that a view's last run ended in.
    pub fn end_nodes(&mut self, nodes: TakingNodes) {
        for _ in nodes.within {
            self.pop_node();
        }
    }

    /// Has the active node, which was taken with the view around it, be that of a view drawn now.
    pub fn begin_view_anew(&mut self) {
        let view = self.active_view();
        *view = ViewNode {
            id: view.id,
            ..Default::default()
        };
    }

    pub fn truncate(&mut self, index: usize) {
        for node in (index..self.nodes.len()).map(DispatchNodeId) {
            let gone = self.nodes[node.0];
            if let Some(focus_id) = gone.focus_id {
                self.focusable_node_ids.remove(&focus_id);
            }

            if let Some(view_id) = self.view_id(node) {
                self.view_node_ids.remove(&view_id);
            }
            self.let_go(gone);
        }
        self.nodes.truncate(index);
    }

    pub fn on_key_event(&mut self, listener: KeyListener) {
        self.active_listeners().key.push(listener);
    }

    pub fn on_modifiers_changed(&mut self, listener: ModifiersChangedListener) {
        self.active_listeners().modifiers_changed.push(listener);
    }

    pub fn on_action(
        &mut self,
        action_type: TypeId,
        listener: Rc<dyn Fn(&dyn Any, DispatchPhase, &mut Window, &mut App)>,
    ) {
        self.active_listeners().action.push(DispatchActionListener {
            action_type,
            listener,
        });
    }

    pub fn focus_contains(&self, parent: FocusId, child: FocusId) -> bool {
        if parent == child {
            return true;
        }

        if let Some(parent_node_id) = self.focusable_node_ids.get(&parent) {
            let mut current_node_id = self.focusable_node_ids.get(&child).copied();
            while let Some(node_id) = current_node_id {
                if node_id == *parent_node_id {
                    return true;
                }
                current_node_id = self.keys_go_up_from(node_id);
            }
        }
        false
    }

    pub fn available_actions(&self, target: DispatchNodeId) -> Vec<Box<dyn Action>> {
        let mut actions = Vec::<Box<dyn Action>>::new();
        for node_id in self.dispatch_path(target) {
            for DispatchActionListener { action_type, .. } in self.action_listeners(node_id) {
                if let Err(ix) = actions.binary_search_by_key(action_type, |a| a.as_any().type_id())
                {
                    // Intentionally silence these errors without logging.
                    // If an action cannot be built by default, it's not available.
                    let action = self.action_registry.build_action_type(action_type).ok();
                    if let Some(action) = action {
                        actions.insert(ix, action);
                    }
                }
            }
        }
        actions
    }

    pub fn is_action_available(&self, action: &dyn Action, target: DispatchNodeId) -> bool {
        for node_id in self.dispatch_path(target) {
            if self
                .action_listeners(node_id)
                .iter()
                .any(|listener| listener.action_type == action.as_any().type_id())
            {
                return true;
            }
        }
        false
    }

    /// Returns key bindings that invoke an action on the currently focused element. Bindings are
    /// returned in the order they were added. For display, the last binding should take precedence.
    ///
    /// Bindings are only included if they are the highest precedence match for their keystrokes, so
    /// shadowed bindings are not included.
    pub fn bindings_for_action(
        &self,
        action: &dyn Action,
        context_stack: &[KeyContext],
    ) -> Vec<KeyBinding> {
        // Ideally this would return a `DoubleEndedIterator` to avoid `highest_precedence_*`
        // methods, but this can't be done very cleanly since keymap must be borrowed.
        let keymap = self.keymap.borrow();
        keymap
            .bindings_for_action(action)
            .filter(|binding| {
                Self::binding_matches_predicate_and_not_shadowed(&keymap, binding, context_stack)
            })
            .cloned()
            .collect()
    }

    /// Returns the highest precedence binding for the given action and context stack. This is the
    /// same as the last result of `bindings_for_action`, but more efficient than getting all bindings.
    pub fn highest_precedence_binding_for_action(
        &self,
        action: &dyn Action,
        context_stack: &[KeyContext],
    ) -> Option<KeyBinding> {
        let keymap = self.keymap.borrow();
        keymap
            .bindings_for_action(action)
            .rev()
            .find(|binding| {
                Self::binding_matches_predicate_and_not_shadowed(&keymap, binding, context_stack)
            })
            .cloned()
    }

    fn binding_matches_predicate_and_not_shadowed(
        keymap: &Keymap,
        binding: &KeyBinding,
        context_stack: &[KeyContext],
    ) -> bool {
        let (bindings, _) = keymap.bindings_for_input(&binding.keystrokes, context_stack);
        if let Some(found) = bindings.iter().next() {
            found.action.partial_eq(binding.action.as_ref())
        } else {
            false
        }
    }

    pub(crate) fn bindings_for_input(
        &self,
        input: &[Keystroke],
        dispatch_path: &SmallVec<[DispatchNodeId; 32]>,
    ) -> (SmallVec<[KeyBinding; 1]>, bool, Vec<KeyContext>) {
        let context_stack: Vec<KeyContext> = dispatch_path
            .iter()
            .filter_map(|node_id| self.context(*node_id).cloned())
            .collect();

        let (bindings, partial) = self
            .keymap
            .borrow()
            .bindings_for_input(input, &context_stack);
        (bindings, partial, context_stack)
    }

    /// Find the bindings that can follow the current input sequence.
    pub fn possible_next_bindings_for_input(
        &self,
        input: &[Keystroke],
        context_stack: &[KeyContext],
    ) -> Vec<KeyBinding> {
        self.keymap
            .borrow()
            .possible_next_bindings_for_input(input, context_stack)
    }

    /// dispatch_key processes the keystroke
    /// input should be set to the value of `pending` from the previous call to dispatch_key.
    /// This returns three instructions to the input handler:
    /// - bindings: any bindings to execute before processing this keystroke
    /// - pending: the new set of pending keystrokes to store
    /// - to_replay: any keystroke that had been pushed to pending, but are no-longer matched,
    ///   these should be replayed first.
    pub fn dispatch_key(
        &mut self,
        mut input: SmallVec<[Keystroke; 1]>,
        keystroke: Keystroke,
        dispatch_path: &SmallVec<[DispatchNodeId; 32]>,
    ) -> DispatchResult {
        input.push(keystroke.clone());
        let (bindings, pending, context_stack) = self.bindings_for_input(&input, dispatch_path);

        if pending {
            return DispatchResult {
                pending: input,
                pending_has_binding: !bindings.is_empty(),
                context_stack,
                ..Default::default()
            };
        } else if !bindings.is_empty() {
            return DispatchResult {
                bindings,
                context_stack,
                ..Default::default()
            };
        } else if input.len() == 1 {
            return DispatchResult {
                context_stack,
                ..Default::default()
            };
        }
        input.pop();

        let (suffix, mut to_replay) = self.replay_prefix(input, dispatch_path);

        let mut result = self.dispatch_key(suffix, keystroke, dispatch_path);
        to_replay.extend(result.to_replay);
        result.to_replay = to_replay;
        result
    }

    /// If the user types a matching prefix of a binding and then waits for a timeout
    /// flush_dispatch() converts any previously pending input to replay events.
    pub fn flush_dispatch(
        &mut self,
        input: SmallVec<[Keystroke; 1]>,
        dispatch_path: &SmallVec<[DispatchNodeId; 32]>,
    ) -> SmallVec<[Replay; 1]> {
        let (suffix, mut to_replay) = self.replay_prefix(input, dispatch_path);

        if !suffix.is_empty() {
            to_replay.extend(self.flush_dispatch(suffix, dispatch_path))
        }

        to_replay
    }

    /// Converts the longest prefix of input to a replay event and returns the rest.
    fn replay_prefix(
        &self,
        mut input: SmallVec<[Keystroke; 1]>,
        dispatch_path: &SmallVec<[DispatchNodeId; 32]>,
    ) -> (SmallVec<[Keystroke; 1]>, SmallVec<[Replay; 1]>) {
        let mut to_replay: SmallVec<[Replay; 1]> = Default::default();
        for last in (0..input.len()).rev() {
            let (bindings, _, _) = self.bindings_for_input(&input[0..=last], dispatch_path);
            if !bindings.is_empty() {
                to_replay.push(Replay {
                    keystroke: input.drain(0..=last).next_back().unwrap(),
                    bindings,
                });
                break;
            }
        }
        if to_replay.is_empty() {
            to_replay.push(Replay {
                keystroke: input.remove(0),
                ..Default::default()
            });
        }
        (input, to_replay)
    }

    /// The node the keys go on to from `node`: the one it floats from, else the one it is drawn in.
    fn keys_go_up_from(&self, node: DispatchNodeId) -> Option<DispatchNodeId> {
        let node = self.nodes.get(node.0)?;
        let more = node.more.and_then(|more| self.more.get(more));
        let floats_from = more.and_then(|more| more.floats_from);
        let floats_from = floats_from.and_then(|from| self.focusable_node_ids.get(&from));
        floats_from.copied().or(node.parent)
    }

    pub fn dispatch_path(&self, target: DispatchNodeId) -> SmallVec<[DispatchNodeId; 32]> {
        let mut dispatch_path: SmallVec<[DispatchNodeId; 32]> = SmallVec::new();
        let mut current_node_id = Some(target);
        while let Some(node_id) = current_node_id {
            dispatch_path.push(node_id);
            current_node_id = self.keys_go_up_from(node_id);
        }
        dispatch_path.reverse(); // Reverse the path so it goes from the root to the focused node.
        dispatch_path
    }

    pub fn focus_path(&self, focus_id: FocusId) -> SmallVec<[FocusId; 8]> {
        let mut focus_path: SmallVec<[FocusId; 8]> = SmallVec::new();
        let mut current_node_id = self.focusable_node_ids.get(&focus_id).copied();
        while let Some(node_id) = current_node_id {
            if let Some(focus_id) = self.nodes[node_id.0].focus_id {
                focus_path.push(focus_id);
            }
            current_node_id = self.keys_go_up_from(node_id);
        }
        focus_path.reverse(); // Reverse the path so it goes from the root to the focused node.
        focus_path
    }

    pub fn view_path_reversed(&self, view_id: EntityId) -> impl Iterator<Item = EntityId> {
        let current_node_id = self.view_node_ids.get(&view_id).copied();

        successors(current_node_id, |node_id| self.nodes[node_id.0].parent)
            .filter_map(|node_id| self.view_id(node_id))
    }

    fn active_node(&mut self) -> &mut DispatchNode {
        let active_node_id = self.active_node_id().unwrap();
        &mut self.nodes[active_node_id.0]
    }

    fn active_view(&mut self) -> &mut ViewNode {
        self.active_more().view.get_or_insert_default()
    }

    fn active_more(&mut self) -> &mut More {
        self.more_of(self.active_node_id().unwrap().0)
    }

    fn more_of(&mut self, node: usize) -> &mut More {
        let more = (self.nodes[node].more).get_or_insert_with(|| self.more.insert(More::default()));
        &mut self.more[*more]
    }

    fn active_listeners(&mut self) -> &mut Listeners {
        &mut self.active_more().listeners
    }

    pub fn focusable_node_id(&self, target: FocusId) -> Option<DispatchNodeId> {
        self.focusable_node_ids.get(&target).copied()
    }

    pub fn root_node_id(&self) -> DispatchNodeId {
        debug_assert!(!self.nodes.is_empty());
        DispatchNodeId(0)
    }

    pub fn active_node_id(&self) -> Option<DispatchNodeId> {
        self.node_stack.last().copied()
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AppContext, DispatchResult, Element, ElementId, GlobalElementId, InspectorElementId,
        Keystroke, LayoutId, Style,
    };
    use core::panic;
    use smallvec::SmallVec;
    use std::{
        cell::{Cell, RefCell},
        ops::Range,
        rc::Rc,
    };

    use crate::{
        Action, ActionRegistry, App, Bounds, Context, DispatchEventResult, DispatchPhase,
        DispatchTree, Entity, FocusHandle, InputHandler, InputPreference, IntoElement, KeyBinding,
        KeyContext, KeyDownEvent, Keymap, Modifiers, Pixels, PlatformInput, PlatformWindow, Point,
        Render, Subscription, TestAppContext, UTF16Selection, Unbind, VisualContext,
        VisualTestContext, Window,
    };

    actions!(dispatch_test, [TestAction, SecondaryTestAction]);

    fn test_dispatch_tree(bindings: Vec<KeyBinding>) -> DispatchTree {
        let registry = ActionRegistry::default();

        DispatchTree::new(
            Rc::new(RefCell::new(Keymap::new(bindings))),
            Rc::new(registry),
        )
    }

    struct PendingInputTestView {
        focus_handle: FocusHandle,
        action_count: Rc<Cell<usize>>,
        secondary_action_count: Rc<Cell<usize>>,
    }

    #[derive(Clone)]
    struct PendingTextInputTestView {
        focus_handle: FocusHandle,
        text: Rc<RefCell<String>>,
        action_count: Rc<Cell<usize>>,
        accepts_text_input: Rc<Cell<bool>>,
    }

    impl PendingTextInputTestView {
        fn new(cx: &mut Context<Self>) -> Self {
            Self {
                focus_handle: cx.focus_handle(),
                text: Rc::default(),
                action_count: Rc::default(),
                accepts_text_input: Rc::new(Cell::new(true)),
            }
        }
    }

    impl Element for PendingTextInputTestView {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            Some("pending-text-input-test".into())
        }

        fn source_location(&self) -> Option<&'static panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, Self::RequestLayoutState) {
            (window.request_layout(Style::default(), [], cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut Self::RequestLayoutState,
            window: &mut Window,
            cx: &mut App,
        ) -> Self::PrepaintState {
            window.set_focus_handle(&self.focus_handle, cx);
        }

        fn paint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut Self::RequestLayoutState,
            _: &mut Self::PrepaintState,
            window: &mut Window,
            cx: &mut App,
        ) {
            let mut key_context = KeyContext::default();
            key_context.add("Terminal");
            window.set_key_context(key_context);
            window.handle_input(&self.focus_handle, self.clone(), cx);
            let action_count = self.action_count.clone();
            window.on_action(
                std::any::TypeId::of::<TestAction>(),
                move |_, phase, _, _| {
                    if phase == DispatchPhase::Bubble {
                        action_count.set(action_count.get() + 1);
                    }
                },
            );
        }
    }

    impl InputHandler for PendingTextInputTestView {
        fn accepts_text_input(&mut self, _: &mut Window, _: &mut App) -> bool {
            self.accepts_text_input.get()
        }

        fn selected_text_range(
            &mut self,
            _: bool,
            _: &mut Window,
            _: &mut App,
        ) -> Option<UTF16Selection> {
            None
        }

        fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
            None
        }

        fn text_for_range(
            &mut self,
            _: Range<usize>,
            _: &mut Option<Range<usize>>,
            _: &mut Window,
            _: &mut App,
        ) -> Option<String> {
            None
        }

        fn replace_text_in_range(
            &mut self,
            replacement_range: Option<Range<usize>>,
            text: &str,
            _: &mut Window,
            _: &mut App,
        ) {
            if replacement_range.is_some() {
                unimplemented!()
            }
            self.text.borrow_mut().push_str(text)
        }

        fn replace_and_mark_text_in_range(
            &mut self,
            replacement_range: Option<Range<usize>>,
            new_text: &str,
            _: Option<Range<usize>>,
            _: &mut Window,
            _: &mut App,
        ) {
            if replacement_range.is_some() {
                unimplemented!()
            }
            self.text.borrow_mut().push_str(new_text)
        }

        fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

        fn prefers_ime_for_printable_keys(&mut self, _: &mut Window, _: &mut App) -> bool {
            true
        }

        fn bounds_for_range(
            &mut self,
            _: Range<usize>,
            _: &mut Window,
            _: &mut App,
        ) -> Option<Bounds<Pixels>> {
            None
        }

        fn character_index_for_point(
            &mut self,
            _: Point<Pixels>,
            _: &mut Window,
            _: &mut App,
        ) -> Option<usize> {
            None
        }
    }

    impl Render for PendingTextInputTestView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.clone()
        }
    }

    struct PendingInputTimeoutPauseOwner;

    impl Render for PendingInputTestView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use crate::{InteractiveElement as _, Styled as _};
            let action_count = self.action_count.clone();
            let secondary_action_count = self.secondary_action_count.clone();
            crate::div()
                .key_context("Terminal")
                .track_focus(&self.focus_handle)
                .size_full()
                .on_action(move |_: &TestAction, _, _| {
                    action_count.set(action_count.get() + 1);
                })
                .on_action(move |_: &SecondaryTestAction, _, _| {
                    secondary_action_count.set(secondary_action_count.get() + 1);
                })
        }
    }

    fn setup_pending_input_test(
        cx: &mut TestAppContext,
        bindings: impl IntoIterator<Item = KeyBinding>,
    ) -> (&mut VisualTestContext, Rc<Cell<usize>>, Rc<Cell<usize>>) {
        cx.update(|cx| cx.bind_keys(bindings));

        let action_count = Rc::new(Cell::new(0));
        let secondary_action_count = Rc::new(Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, cx| PendingInputTestView {
            focus_handle: cx.focus_handle(),
            action_count: action_count.clone(),
            secondary_action_count: secondary_action_count.clone(),
        });
        let focus_handle = cx.update(|_, cx| view.read(cx).focus_handle.clone());
        cx.update(|window, cx| {
            window.focus(&focus_handle, cx);
            window.activate_window();
        });

        (cx, action_count, secondary_action_count)
    }

    #[derive(Debug, PartialEq)]
    struct ObservedKeystroke {
        keystroke: Keystroke,
        action_name: Option<&'static str>,
        context_stack: Vec<KeyContext>,
    }

    fn capture_observed_keystrokes(
        cx: &mut VisualTestContext,
    ) -> (Rc<RefCell<Vec<ObservedKeystroke>>>, Subscription) {
        let observed_keystrokes = Rc::new(RefCell::new(Vec::new()));
        let subscription = cx.update(|_, cx| {
            cx.observe_keystrokes({
                let observed_keystrokes = observed_keystrokes.clone();
                move |event, _, _| {
                    observed_keystrokes.borrow_mut().push(ObservedKeystroke {
                        keystroke: event.keystroke.clone(),
                        action_name: event.action.as_ref().map(|action| action.name()),
                        context_stack: event.context_stack.clone(),
                    });
                }
            })
        });
        (observed_keystrokes, subscription)
    }

    fn simulate_modifier_tap(cx: &mut VisualTestContext, modifiers: Modifiers) {
        cx.simulate_modifiers_change(modifiers);
        cx.simulate_modifiers_change(Modifiers::none());
    }

    fn terminal_context() -> KeyContext {
        KeyContext::parse("Terminal").expect("valid key context")
    }

    fn setup_pending_input_timeout_test(
        cx: &mut TestAppContext,
    ) -> (&mut VisualTestContext, Rc<Cell<usize>>, Rc<Cell<usize>>) {
        setup_pending_input_test(
            cx,
            [
                KeyBinding::new("ctrl-b", TestAction, Some("Terminal")),
                KeyBinding::new("ctrl-b h", SecondaryTestAction, Some("Terminal")),
                KeyBinding::new("ctrl-b h j", TestAction, Some("Terminal")),
            ],
        )
    }

    fn query_prefers_ime_for_printable_keys(cx: &mut VisualTestContext) -> Option<bool> {
        let mut platform_window = cx.test_window(cx.window_handle());
        let mut input_handler = platform_window.take_input_handler()?;
        let prefers_ime = input_handler.query_prefers_ime_for_printable_keys();
        platform_window.set_input_handler(input_handler);
        Some(prefers_ime)
    }

    fn setup_altgr_test(
        cx: &mut TestAppContext,
    ) -> (Entity<PendingTextInputTestView>, &mut VisualTestContext) {
        let (test, cx) = cx.add_window_view(|_, cx| PendingTextInputTestView::new(cx));
        test.update_in(cx, |test, window, cx| {
            window.focus(&test.focus_handle, cx);
            window.activate_window();
            cx.bind_keys([KeyBinding::new("ctrl-alt-a", TestAction, Some("Terminal"))]);
        });
        (test, cx)
    }

    fn dispatch_altgr_key_down(
        cx: &mut VisualTestContext,
        prefer_character_input: bool,
    ) -> DispatchEventResult {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: Keystroke {
                        key_char: Some("ą".into()),
                        ..Keystroke::parse("ctrl-alt-a").expect("valid keystroke")
                    },
                    is_held: false,
                    prefer_character_input,
                }),
                cx,
            )
        })
    }

    fn simulate_pending_binding(cx: &mut VisualTestContext) {
        cx.simulate_modifiers_change(crate::Modifiers::control());
        cx.simulate_keystrokes("ctrl-b");
        cx.simulate_modifiers_change(crate::Modifiers::default());
    }

    #[test]
    fn test_keybinding_for_action_bounds() {
        let tree = test_dispatch_tree(vec![KeyBinding::new(
            "cmd-n",
            TestAction,
            Some("ProjectPanel"),
        )]);

        let contexts = vec![
            KeyContext::parse("Workspace").unwrap(),
            KeyContext::parse("ProjectPanel").unwrap(),
        ];

        let keybinding = tree.bindings_for_action(&TestAction, &contexts);

        assert!(keybinding[0].action.partial_eq(&TestAction))
    }

    #[test]
    fn test_bindings_for_action_hides_targeted_unbind_in_active_context() {
        let tree = test_dispatch_tree(vec![
            KeyBinding::new("tab", TestAction, Some("Editor")),
            KeyBinding::new(
                "tab",
                Unbind("dispatch_test::TestAction".into()),
                Some("Editor && edit_prediction"),
            ),
            KeyBinding::new(
                "tab",
                SecondaryTestAction,
                Some("Editor && showing_completions"),
            ),
        ]);

        let contexts = vec![
            KeyContext::parse("Workspace").unwrap(),
            KeyContext::parse("Editor showing_completions edit_prediction").unwrap(),
        ];

        let bindings = tree.bindings_for_action(&TestAction, &contexts);
        assert!(bindings.is_empty());

        let highest = tree.highest_precedence_binding_for_action(&TestAction, &contexts);
        assert!(highest.is_none());

        let fallback_bindings = tree.bindings_for_action(&SecondaryTestAction, &contexts);
        assert_eq!(fallback_bindings.len(), 1);
        assert!(fallback_bindings[0].action.partial_eq(&SecondaryTestAction));
    }

    #[test]
    fn test_bindings_for_action_keeps_targeted_binding_outside_unbind_context() {
        let tree = test_dispatch_tree(vec![
            KeyBinding::new("tab", TestAction, Some("Editor")),
            KeyBinding::new(
                "tab",
                Unbind("dispatch_test::TestAction".into()),
                Some("Editor && edit_prediction"),
            ),
            KeyBinding::new(
                "tab",
                SecondaryTestAction,
                Some("Editor && showing_completions"),
            ),
        ]);

        let contexts = vec![
            KeyContext::parse("Workspace").unwrap(),
            KeyContext::parse("Editor").unwrap(),
        ];

        let bindings = tree.bindings_for_action(&TestAction, &contexts);
        assert_eq!(bindings.len(), 1);
        assert!(bindings[0].action.partial_eq(&TestAction));

        let highest = tree.highest_precedence_binding_for_action(&TestAction, &contexts);
        assert!(highest.is_some_and(|binding| binding.action.partial_eq(&TestAction)));
    }

    /// Models the picker preview footer scenario: a picker action is bound in
    /// `Picker > Editor`, but a base keymap binds the same chord to an editor
    /// action in `Editor`. `Picker > Editor` and `Editor` resolve at the same
    /// context depth, so at equal depth precedence is decided purely by load
    /// order (later wins). Because base keymaps load after the default keymap,
    /// the picker binding is shadowed unless it is (re)bound by an overlay that
    /// loads after the base keymap - which is exactly what
    /// `keymaps/specific-overrides*.json` does.
    #[test]
    fn test_overlay_after_base_restores_shadowed_picker_binding() {
        // SecondaryTestAction stands in for the editor/base action (e.g.
        // editor::AddSelectionBelow), TestAction for the picker action.
        let contexts = vec![
            KeyContext::parse("Picker").unwrap(),
            KeyContext::parse("Editor").unwrap(),
        ];

        // Default keymap (picker binding) followed by a base keymap that binds
        // the same chord to an editor action: the base binding wins and the
        // picker action is shadowed, so its footer tooltip renders no shortcut.
        let shadowed = test_dispatch_tree(vec![
            KeyBinding::new("ctrl-alt-down", TestAction, Some("Picker > Editor")),
            KeyBinding::new("ctrl-alt-down", SecondaryTestAction, Some("Editor")),
        ]);
        let highest = shadowed.highest_precedence_binding_for_action(&TestAction, &contexts);
        assert!(
            highest.is_none(),
            "picker binding should be shadowed by the base editor binding"
        );

        // Re-binding the picker action in an overlay loaded after the base keymap
        // restores it as the resolved binding.
        let fixed = test_dispatch_tree(vec![
            KeyBinding::new("ctrl-alt-down", TestAction, Some("Picker > Editor")),
            KeyBinding::new("ctrl-alt-down", SecondaryTestAction, Some("Editor")),
            // overlay loaded last:
            KeyBinding::new("ctrl-alt-down", TestAction, Some("Picker > Editor")),
        ]);
        let highest = fixed.highest_precedence_binding_for_action(&TestAction, &contexts);
        assert!(
            highest.is_some_and(|binding| binding.action.partial_eq(&TestAction)),
            "overlay loaded after base should restore the picker binding"
        );

        // Conversely, putting the override in the default keymap (i.e. before the
        // base keymap) does NOT help: the later base binding still wins at equal
        // depth. This is why the overlay must be loaded after the base keymap.
        let override_before_base = test_dispatch_tree(vec![
            KeyBinding::new("ctrl-alt-down", TestAction, Some("Picker > Editor")),
            KeyBinding::new("ctrl-alt-down", TestAction, Some("Picker > Editor")),
            KeyBinding::new("ctrl-alt-down", SecondaryTestAction, Some("Editor")),
        ]);
        let highest =
            override_before_base.highest_precedence_binding_for_action(&TestAction, &contexts);
        assert!(
            highest.is_none(),
            "an override loaded before the base binding cannot win the equal-depth tie"
        );
    }

    #[test]
    fn test_pending_has_binding_state() {
        let bindings = vec![
            KeyBinding::new("ctrl-b h", TestAction, None),
            KeyBinding::new("space", TestAction, Some("ContextA")),
            KeyBinding::new("space f g", TestAction, Some("ContextB")),
        ];
        let mut tree = test_dispatch_tree(bindings);

        type DispatchPath = SmallVec<[super::DispatchNodeId; 32]>;
        fn dispatch(
            tree: &mut DispatchTree,
            pending: SmallVec<[Keystroke; 1]>,
            key: &'static str,
            path: &DispatchPath,
        ) -> DispatchResult {
            tree.dispatch_key(pending, Keystroke::parse(key).unwrap(), path)
        }

        let dispatch_path: DispatchPath = SmallVec::new();
        let result = dispatch(&mut tree, SmallVec::new(), "ctrl-b", &dispatch_path);
        assert_eq!(result.pending.len(), 1);
        assert!(!result.pending_has_binding);

        let result = dispatch(&mut tree, result.pending, "h", &dispatch_path);
        assert_eq!(result.pending.len(), 0);
        assert_eq!(result.bindings.len(), 1);
        assert!(!result.pending_has_binding);

        let node_id = tree.push_node();
        tree.set_key_context(KeyContext::parse("ContextB").unwrap());
        tree.pop_node();

        let dispatch_path = tree.dispatch_path(node_id);
        let result = dispatch(&mut tree, SmallVec::new(), "space", &dispatch_path);

        assert_eq!(result.pending.len(), 1);
        assert!(!result.pending_has_binding);
    }

    #[crate::test]
    fn test_pending_input_observers_notified_on_focus_change_and_blur(cx: &mut TestAppContext) {
        #[derive(Clone)]
        struct CustomElement {
            focus_handle: FocusHandle,
            text: Rc<RefCell<String>>,
        }

        impl CustomElement {
            fn new(cx: &mut Context<Self>) -> Self {
                Self {
                    focus_handle: cx.focus_handle(),
                    text: Rc::default(),
                }
            }
        }

        impl Element for CustomElement {
            type RequestLayoutState = ();

            type PrepaintState = ();

            fn id(&self) -> Option<ElementId> {
                Some("custom".into())
            }

            fn source_location(&self) -> Option<&'static panic::Location<'static>> {
                None
            }

            fn request_layout(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                window: &mut Window,
                cx: &mut App,
            ) -> (LayoutId, Self::RequestLayoutState) {
                (window.request_layout(Style::default(), [], cx), ())
            }

            fn prepaint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                _: &mut Self::RequestLayoutState,
                window: &mut Window,
                cx: &mut App,
            ) -> Self::PrepaintState {
                window.set_focus_handle(&self.focus_handle, cx);
            }

            fn paint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                _: &mut Self::RequestLayoutState,
                _: &mut Self::PrepaintState,
                window: &mut Window,
                cx: &mut App,
            ) {
                let mut key_context = KeyContext::default();
                key_context.add("Terminal");
                window.set_key_context(key_context);
                window.handle_input(&self.focus_handle, self.clone(), cx);
                window.on_action(std::any::TypeId::of::<TestAction>(), |_, _, _, _| {});
            }
        }

        impl InputHandler for CustomElement {
            fn selected_text_range(
                &mut self,
                _: bool,
                _: &mut Window,
                _: &mut App,
            ) -> Option<UTF16Selection> {
                None
            }

            fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
                None
            }

            fn text_for_range(
                &mut self,
                _: Range<usize>,
                _: &mut Option<Range<usize>>,
                _: &mut Window,
                _: &mut App,
            ) -> Option<String> {
                None
            }

            fn replace_text_in_range(
                &mut self,
                replacement_range: Option<Range<usize>>,
                text: &str,
                _: &mut Window,
                _: &mut App,
            ) {
                if replacement_range.is_some() {
                    unimplemented!()
                }
                self.text.borrow_mut().push_str(text)
            }

            fn replace_and_mark_text_in_range(
                &mut self,
                replacement_range: Option<Range<usize>>,
                new_text: &str,
                _: Option<Range<usize>>,
                _: &mut Window,
                _: &mut App,
            ) {
                if replacement_range.is_some() {
                    unimplemented!()
                }
                self.text.borrow_mut().push_str(new_text)
            }

            fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

            fn bounds_for_range(
                &mut self,
                _: Range<usize>,
                _: &mut Window,
                _: &mut App,
            ) -> Option<Bounds<Pixels>> {
                None
            }

            fn character_index_for_point(
                &mut self,
                _: Point<Pixels>,
                _: &mut Window,
                _: &mut App,
            ) -> Option<usize> {
                None
            }
        }

        impl Render for CustomElement {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.clone()
            }
        }

        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new("ctrl-b", TestAction, Some("Terminal"))]);
            cx.bind_keys([KeyBinding::new("ctrl-b h", TestAction, Some("Terminal"))]);
            cx.bind_keys([KeyBinding::new("ctrl-d", TestAction, None)]);
            cx.bind_keys([KeyBinding::new("ctrl-d h", TestAction, None)]);
        });

        let (test, cx) = cx.add_window_view(|_, cx| CustomElement::new(cx));
        let focus_handle = test.update(cx, |test, _| test.focus_handle.clone());

        let pending_input_changed_count = Rc::new(RefCell::new(0usize));
        let pending_input_changed_count_for_observer = pending_input_changed_count.clone();

        struct PendingInputObserver {
            _subscription: Subscription,
        }

        let _observer = cx.update(|window, cx| {
            cx.new(|cx| PendingInputObserver {
                _subscription: cx.observe_pending_input(window, move |_, _, _| {
                    *pending_input_changed_count_for_observer.borrow_mut() += 1;
                }),
            })
        });

        cx.update(|window, cx| {
            window.focus(&focus_handle, cx);
            window.activate_window();
        });

        cx.simulate_keystrokes("ctrl-b");

        let count_after_pending = Rc::new(RefCell::new(0usize));
        let count_after_pending_for_assertion = count_after_pending.clone();

        cx.update(|window, cx| {
            assert!(window.has_pending_keystrokes());
            *count_after_pending.borrow_mut() = *pending_input_changed_count.borrow();
            assert!(*count_after_pending.borrow() > 0);

            window.focus(&cx.focus_handle(), cx);

            assert!(!window.has_pending_keystrokes());
        });

        // Focus-triggered pending-input notifications are deferred to the end of the current
        // effect cycle, so the observer callback should run after the focus update completes.
        cx.update(|_, _| {
            let count_after_focus_change = *pending_input_changed_count.borrow();
            assert!(count_after_focus_change > *count_after_pending_for_assertion.borrow());
        });
        assert_eq!(
            cx.test_window(cx.window_handle())
                .text_input_state_changes(),
            [
                crate::TextInputStateChange::FocusGained,
                crate::TextInputStateChange::FocusLost,
            ]
        );

        cx.update(|window, cx| window.focus(&focus_handle, cx));
        cx.simulate_keystrokes("ctrl-b");
        let count_before_blur = *pending_input_changed_count.borrow();

        cx.update(|window, cx| {
            assert!(window.has_pending_keystrokes());
            window.blur(cx);
            assert!(!window.has_pending_keystrokes());
            assert!(window.pending_input_is_none());
        });

        cx.update(|_, _| {
            assert!(*pending_input_changed_count.borrow() > count_before_blur);
        });

        let temporary_focus = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        });
        cx.simulate_keystrokes("ctrl-d");
        cx.update(|window, _| assert!(window.has_pending_keystrokes()));
        let count_before_drop = *pending_input_changed_count.borrow();
        cx.update(|_, _| drop(temporary_focus));
        cx.update(|window, _| assert!(window.pending_input_is_none()));
        assert_eq!(*pending_input_changed_count.borrow(), count_before_drop + 1);

        cx.update(|window, cx| window.disable_focus(cx));
        cx.simulate_keystrokes("ctrl-d");

        cx.update(|window, cx| {
            assert!(window.has_pending_keystrokes());
            window.blur(cx);
            assert!(window.pending_input_is_none());
        });
    }

    #[crate::test]
    fn test_standalone_modifier_dispatch(cx: &mut TestAppContext) {
        let (cx, action_count, _) =
            setup_pending_input_test(cx, [KeyBinding::new("shift", TestAction, Some("Terminal"))]);
        let intercepted_keystrokes = Rc::new(RefCell::new(Vec::new()));
        let should_consume = Rc::new(Cell::new(true));
        let terminal_context = terminal_context();
        let (observed_keystrokes, _observer) = capture_observed_keystrokes(cx);
        let _interceptor = cx.update(|_, cx| {
            cx.intercept_keystrokes({
                let intercepted_keystrokes = intercepted_keystrokes.clone();
                let should_consume = should_consume.clone();
                let terminal_context = terminal_context.clone();
                move |event, _, cx| {
                    assert!(event.action.is_none());
                    assert_eq!(event.context_stack, vec![terminal_context.clone()]);
                    intercepted_keystrokes
                        .borrow_mut()
                        .push(event.keystroke.clone());
                    if should_consume.get() {
                        cx.stop_propagation();
                    }
                }
            })
        });
        let shift = Keystroke::parse("shift").expect("valid keystroke");

        // Pressing Shift is not a keystroke. Consuming its recognized release suppresses
        // the binding.
        cx.simulate_modifiers_change(Modifiers::shift());
        assert!(intercepted_keystrokes.borrow().is_empty());
        cx.simulate_modifiers_change(Modifiers::none());
        assert_eq!(
            intercepted_keystrokes.borrow().as_slice(),
            std::slice::from_ref(&shift)
        );
        assert_eq!(action_count.get(), 0);
        assert!(observed_keystrokes.borrow().is_empty());

        // Without consumption, the same recognized release reaches keymap dispatch.
        should_consume.set(false);
        intercepted_keystrokes.borrow_mut().clear();
        cx.simulate_modifiers_change(Modifiers::shift());
        assert!(intercepted_keystrokes.borrow().is_empty());
        cx.simulate_modifiers_change(Modifiers::none());
        assert_eq!(
            intercepted_keystrokes.borrow().as_slice(),
            std::slice::from_ref(&shift)
        );
        assert_eq!(action_count.get(), 1);
        assert_eq!(
            observed_keystrokes.borrow().as_slice(),
            &[ObservedKeystroke {
                keystroke: shift,
                action_name: Some(TestAction.name()),
                context_stack: vec![terminal_context],
            }]
        );
    }

    #[crate::test]
    fn test_unbound_standalone_modifier_observation(cx: &mut TestAppContext) {
        let (cx, _, _) = setup_pending_input_test(cx, []);
        let terminal_context = terminal_context();
        let (observed_keystrokes, _observer) = capture_observed_keystrokes(cx);

        for (modifiers, key) in [
            (Modifiers::shift(), "shift"),
            (Modifiers::control(), "ctrl"),
            (Modifiers::alt(), "alt"),
            (Modifiers::command(), "cmd"),
            (Modifiers::function(), "fn"),
        ] {
            observed_keystrokes.borrow_mut().clear();
            cx.simulate_modifiers_change(modifiers);
            assert!(
                observed_keystrokes.borrow().is_empty(),
                "modifier press must not notify observers"
            );
            cx.simulate_modifiers_change(Modifiers::none());
            assert_eq!(
                observed_keystrokes.borrow().as_slice(),
                &[ObservedKeystroke {
                    keystroke: Keystroke::parse(key).expect("valid modifier"),
                    action_name: None,
                    context_stack: vec![terminal_context.clone()],
                }]
            );
        }
    }

    #[crate::test]
    fn test_raw_modifier_handler_can_suppress_observation(cx: &mut TestAppContext) {
        struct ModifierListenerTestView {
            focus_handle: FocusHandle,
            consume: Rc<Cell<bool>>,
            releases: Rc<Cell<usize>>,
        }

        impl Render for ModifierListenerTestView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                use crate::{InteractiveElement as _, Styled as _};
                let consume = self.consume.clone();
                let releases = self.releases.clone();
                crate::div()
                    .key_context("Terminal")
                    .track_focus(&self.focus_handle)
                    .size_full()
                    .on_action(|_: &TestAction, _, cx| cx.propagate())
                    .on_modifiers_changed(move |event, _, cx| {
                        if !event.modifiers.modified() {
                            releases.set(releases.get() + 1);
                            if consume.get() {
                                cx.stop_propagation();
                            }
                        }
                    })
            }
        }

        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new("shift", TestAction, Some("Terminal"))]);
        });
        let consume = Rc::new(Cell::new(true));
        let releases = Rc::new(Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, cx| ModifierListenerTestView {
            focus_handle: cx.focus_handle(),
            consume: consume.clone(),
            releases: releases.clone(),
        });
        cx.update(|window, cx| {
            let focus_handle = view.read(cx).focus_handle.clone();
            window.focus(&focus_handle, cx);
            window.activate_window();
        });
        let (observed_keystrokes, _observer) = capture_observed_keystrokes(cx);

        simulate_modifier_tap(cx, Modifiers::shift());
        assert_eq!(releases.get(), 1);
        assert!(observed_keystrokes.borrow().is_empty());

        consume.set(false);
        simulate_modifier_tap(cx, Modifiers::shift());
        assert_eq!(releases.get(), 2);
        assert_eq!(
            observed_keystrokes.borrow().as_slice(),
            &[ObservedKeystroke {
                keystroke: Keystroke::parse("shift").expect("valid modifier"),
                action_name: None,
                context_stack: vec![terminal_context()],
            }]
        );
    }

    #[crate::test]
    fn test_pending_modifier_observed_when_binding_resolves(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_test(
            cx,
            [
                KeyBinding::new("shift", TestAction, Some("Terminal")),
                KeyBinding::new("shift f1", SecondaryTestAction, Some("Terminal")),
            ],
        );
        let (observed_keystrokes, _observer) = capture_observed_keystrokes(cx);

        simulate_modifier_tap(cx, Modifiers::shift());
        assert!(observed_keystrokes.borrow().is_empty());
        assert_eq!(action_count.get(), 0);

        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();
        assert_eq!(action_count.get(), 1);
        assert_eq!(
            observed_keystrokes.borrow().as_slice(),
            &[ObservedKeystroke {
                keystroke: Keystroke::parse("shift").expect("valid modifier"),
                action_name: Some(TestAction.name()),
                context_stack: Vec::new(),
            }]
        );

        observed_keystrokes.borrow_mut().clear();
        simulate_modifier_tap(cx, Modifiers::shift());
        assert!(observed_keystrokes.borrow().is_empty());
        cx.simulate_keystrokes("f1");
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 1);
        assert_eq!(
            observed_keystrokes.borrow().as_slice(),
            &[ObservedKeystroke {
                keystroke: Keystroke::parse("f1").expect("valid key"),
                action_name: Some(SecondaryTestAction.name()),
                context_stack: vec![terminal_context()],
            }]
        );
    }

    #[crate::test]
    fn test_combined_shortcut_has_no_standalone_modifier(cx: &mut TestAppContext) {
        let (cx, action_count, _) = setup_pending_input_test(
            cx,
            [
                KeyBinding::new("shift", TestAction, Some("Terminal")),
                KeyBinding::new("shift-f1", TestAction, Some("Terminal")),
            ],
        );
        let intercepted_keystrokes = Rc::new(RefCell::new(Vec::new()));
        let (observed_keystrokes, _observer) = capture_observed_keystrokes(cx);
        let _interceptor = cx.update(|_, cx| {
            cx.intercept_keystrokes({
                let intercepted_keystrokes = intercepted_keystrokes.clone();
                move |event, _, _| {
                    intercepted_keystrokes
                        .borrow_mut()
                        .push(event.keystroke.clone());
                }
            })
        });

        // Shift-F1 is the only keystroke. Releasing Shift must not emit a second one.
        cx.simulate_modifiers_change(Modifiers::shift());
        assert!(intercepted_keystrokes.borrow().is_empty());
        cx.simulate_keystrokes("shift-f1");
        cx.simulate_modifiers_change(Modifiers::none());

        let shift_f1 = Keystroke::parse("shift-f1").expect("valid keystroke");
        assert_eq!(
            intercepted_keystrokes.borrow().as_slice(),
            std::slice::from_ref(&shift_f1)
        );
        assert_eq!(
            observed_keystrokes.borrow().as_slice(),
            &[ObservedKeystroke {
                keystroke: shift_f1,
                action_name: Some(TestAction.name()),
                context_stack: vec![terminal_context()],
            }]
        );
        assert_eq!(action_count.get(), 1);
    }

    #[crate::test]
    fn test_keystroke_input_preference(cx: &mut TestAppContext) {
        let (test, cx) = setup_altgr_test(cx);
        let intercepted_preferences = Rc::new(RefCell::new(Vec::new()));
        let observed_preferences = Rc::new(RefCell::new(Vec::new()));
        let _interceptor = cx.update(|_, cx| {
            cx.intercept_keystrokes({
                let intercepted_preferences = intercepted_preferences.clone();
                move |event, _, _| {
                    intercepted_preferences
                        .borrow_mut()
                        .push(event.input_preference);
                }
            })
        });
        let _observer = cx.update(|_, cx| {
            cx.observe_keystrokes({
                let observed_preferences = observed_preferences.clone();
                move |event, _, _| {
                    observed_preferences
                        .borrow_mut()
                        .push(event.input_preference);
                }
            })
        });

        for (prefer_character_input, accepts_text_input, input_preference) in [
            (true, true, InputPreference::CharacterInput),
            (false, true, InputPreference::KeyBindings),
            (true, false, InputPreference::KeyBindings),
            (false, false, InputPreference::KeyBindings),
        ] {
            test.update(cx, |test, _| {
                test.accepts_text_input.set(accepts_text_input);
                test.action_count.set(0);
            });
            intercepted_preferences.borrow_mut().clear();
            observed_preferences.borrow_mut().clear();
            let result = dispatch_altgr_key_down(cx, prefer_character_input);
            assert_eq!(
                result.propagate,
                input_preference == InputPreference::CharacterInput
            );
            assert_eq!(
                intercepted_preferences.borrow().as_slice(),
                &[input_preference]
            );
            assert_eq!(
                observed_preferences.borrow().as_slice(),
                &[input_preference]
            );
            test.read_with(cx, |test, _| {
                assert_eq!(
                    test.action_count.get(),
                    usize::from(input_preference == InputPreference::KeyBindings)
                );
            });
        }
    }

    #[crate::test]
    fn test_input_preference_rechecked_after_interception(cx: &mut TestAppContext) {
        let (test, cx) = setup_altgr_test(cx);
        let accepts_text_input = test.read_with(cx, |test, _| test.accepts_text_input.clone());
        let _interceptor = cx.update(|_, cx| {
            cx.intercept_keystrokes({
                let accepts_text_input = accepts_text_input.clone();
                move |event, _, _| {
                    assert_eq!(
                        event.input_preference == InputPreference::CharacterInput,
                        accepts_text_input.get()
                    );
                    accepts_text_input.set(!accepts_text_input.get());
                }
            })
        });
        let observed_preferences = Rc::new(RefCell::new(Vec::new()));
        let _observer = cx.update(|_, cx| {
            cx.observe_keystrokes({
                let observed_preferences = observed_preferences.clone();
                move |event, _, _| {
                    observed_preferences
                        .borrow_mut()
                        .push(event.input_preference);
                }
            })
        });

        for (initially_accepts_text_input, observed_preference) in [
            (true, InputPreference::KeyBindings),
            (false, InputPreference::CharacterInput),
        ] {
            accepts_text_input.set(initially_accepts_text_input);
            test.update(cx, |test, _| test.action_count.set(0));
            observed_preferences.borrow_mut().clear();
            let result = dispatch_altgr_key_down(cx, true);
            assert_eq!(result.propagate, !initially_accepts_text_input);
            assert_eq!(
                observed_preferences.borrow().as_slice(),
                &[observed_preference]
            );
            test.read_with(cx, |test, _| {
                assert_eq!(
                    test.action_count.get(),
                    usize::from(initially_accepts_text_input)
                );
            });
        }
    }

    #[crate::test]
    fn test_keystroke_interceptors_can_consume_preferred_character_input(cx: &mut TestAppContext) {
        let (test, cx) = setup_altgr_test(cx);
        let intercepted = Rc::new(Cell::new(false));
        let _interceptor = cx.update(|_, cx| {
            cx.intercept_keystrokes({
                let intercepted = intercepted.clone();
                move |event, _, cx| {
                    assert_eq!(event.input_preference, InputPreference::CharacterInput);
                    intercepted.set(true);
                    cx.stop_propagation();
                }
            })
        });

        let result = dispatch_altgr_key_down(cx, true);
        assert!(intercepted.get());
        assert!(!result.propagate);
        test.read_with(cx, |test, _| assert_eq!(test.action_count.get(), 0));
    }

    #[crate::test]
    fn test_consumed_modifier_preserves_pending_input(cx: &mut TestAppContext) {
        let (test, cx) = cx.add_window_view(|_, cx| PendingTextInputTestView::new(cx));
        test.update_in(cx, |test, window, cx| {
            window.focus(&test.focus_handle, cx);
            window.activate_window();
        });
        let _subscription = cx.update(|_, cx| {
            cx.intercept_keystrokes(|event, _, cx| {
                if event.keystroke.key == "shift" {
                    cx.stop_propagation();
                }
            })
        });

        // Exercise both paths that processing Shift would take: completing `j shift`, and
        // replaying `j` when `j k` no longer matches.
        for binding in ["j shift", "j k"] {
            cx.update(|_, cx| {
                cx.clear_key_bindings();
                cx.bind_keys([KeyBinding::new(binding, TestAction, Some("Terminal"))]);
            });
            test.update(cx, |test, _| test.text.borrow_mut().clear());
            cx.simulate_keystrokes("j");
            cx.executor()
                .advance_clock(crate::PENDING_INPUT_TIMEOUT / 2);
            cx.run_until_parked();
            let pending_keystrokes = cx.update(|window, _| {
                window
                    .pending_input()
                    .expect("pending input")
                    .keystrokes()
                    .to_vec()
            });

            // Consuming Shift must not complete or replay the pending `j`.
            cx.simulate_modifiers_change(Modifiers::shift());
            cx.simulate_modifiers_change(Modifiers::none());
            cx.update(|window, _| {
                let pending_input = window.pending_input().expect("pending input");
                assert_eq!(pending_input.keystrokes(), pending_keystrokes);
                assert!(pending_input.timeout().is_some());
            });
            test.update(cx, |test, _| {
                assert_eq!(test.action_count.get(), 0);
                assert_eq!(test.text.borrow().as_str(), "");
            });

            // The unchanged timeout should replay `j` after its remaining half.
            cx.executor()
                .advance_clock(crate::PENDING_INPUT_TIMEOUT / 2);
            cx.run_until_parked();
            cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
            test.update(cx, |test, _| {
                assert_eq!(test.action_count.get(), 0);
                assert_eq!(test.text.borrow().as_str(), "j");
            });
        }
    }

    #[crate::test]
    fn test_printable_pending_input_replays_on_timeout(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new("j k", TestAction, Some("Terminal"))]);
        });
        let (test, cx) = cx.add_window_view(|_, cx| PendingTextInputTestView::new(cx));
        let focus_handle = test.update(cx, |test, _| test.focus_handle.clone());
        cx.update(|window, cx| {
            window.focus(&focus_handle, cx);
            window.activate_window();
        });

        cx.simulate_keystrokes("j");

        cx.update(|window, _| {
            let pending_input = window.pending_input().expect("pending input");
            assert_eq!(pending_input.keystrokes().len(), 1);
            assert!(pending_input.timeout().is_some());
        });
        test.update(cx, |test, _| {
            assert_eq!(test.action_count.get(), 0);
            assert_eq!(test.text.borrow().as_str(), "");
        });

        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        test.update(cx, |test, _| {
            assert_eq!(test.action_count.get(), 0);
            assert_eq!(test.text.borrow().as_str(), "j");
        });
    }

    #[crate::test]
    fn test_pending_input_timeout_dispatches_shorter_binding(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);
        cx.update(|window, _| {
            assert_eq!(
                window
                    .pending_input()
                    .map(|pending_input| pending_input.keystrokes().len()),
                Some(1)
            );
            assert_eq!(
                window
                    .pending_input()
                    .and_then(|pending_input| pending_input.timeout())
                    .map(|timeout| timeout.duration()),
                Some(crate::PENDING_INPUT_TIMEOUT)
            );
        });
        assert_eq!(action_count.get(), 0);

        // Emulate a countdown indicator re-rendering the window while waiting for the timeout.
        for _ in 0..10 {
            cx.executor()
                .advance_clock(crate::PENDING_INPUT_TIMEOUT / 10);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 0);
    }

    #[crate::test]
    fn test_running_pending_input_timeout_resets_when_binding_advances(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 4 / 5);
        cx.run_until_parked();
        cx.simulate_keystrokes("h");
        cx.run_until_parked();

        cx.update(|window, cx| {
            let pending_input = window.pending_input().expect("pending input");
            let timeout = pending_input.timeout().expect("pending input timeout");
            assert_eq!(pending_input.keystrokes().len(), 2);
            assert!(!timeout.is_paused());
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT);
        });

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT / 5);
        cx.run_until_parked();
        cx.update(|window, _| assert!(window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 0);

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 4 / 5);
        cx.run_until_parked();
        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 1);
    }

    #[crate::test]
    fn test_pending_input_timeout_starts_when_binding_becomes_ambiguous(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_test(
            cx,
            [
                KeyBinding::new("ctrl-b h", SecondaryTestAction, Some("Terminal")),
                KeyBinding::new("ctrl-b h j", TestAction, Some("Terminal")),
            ],
        );
        simulate_pending_binding(cx);

        cx.update(|window, _| {
            let pending_input = window.pending_input().expect("pending input");
            assert_eq!(pending_input.keystrokes().len(), 1);
            assert!(pending_input.timeout().is_none());
        });

        cx.simulate_keystrokes("h");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let pending_input = window.pending_input().expect("pending input");
            let timeout = pending_input.timeout().expect("pending input timeout");
            assert_eq!(pending_input.keystrokes().len(), 2);
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT);
        });

        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();
        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 1);
    }

    #[crate::test]
    fn test_invalid_continuation_while_timeout_paused_replays_pending_input(
        cx: &mut TestAppContext,
    ) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_test(
            cx,
            [
                KeyBinding::new("ctrl-b", TestAction, Some("Terminal")),
                KeyBinding::new("ctrl-b h", SecondaryTestAction, Some("Terminal")),
                KeyBinding::new("x", SecondaryTestAction, Some("Terminal")),
            ],
        );
        simulate_pending_binding(cx);
        let pause_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, true, cx));
        });
        cx.run_until_parked();

        cx.simulate_keystrokes("x");
        cx.run_until_parked();

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 1);

        drop(pause_owner);
        cx.update(|_, _| {});
        cx.run_until_parked();
        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();

        cx.update(|window, _| assert!(window.pending_input_is_none()));
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 1);
    }

    #[crate::test]
    fn test_pending_input_timeout_pauses_and_resumes(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 7 / 10);
        cx.run_until_parked();

        let pause_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        let other_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, true, cx));
            assert!(!window.set_pending_input_timeout_paused(&pause_owner, true, cx));
            assert!(!window.set_pending_input_timeout_paused(&other_owner, false, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let timeout = window
                .pending_input()
                .and_then(|pending_input| pending_input.timeout())
                .expect("pending input timeout");
            assert!(timeout.is_paused());
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT * 3 / 10);
        });

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 2);
        cx.run_until_parked();
        cx.update(|window, _| assert!(window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);

        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, false, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let timeout = window
                .pending_input()
                .and_then(|pending_input| pending_input.timeout())
                .expect("pending input timeout");
            assert!(!timeout.is_paused());
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT * 3 / 10);
        });

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 3 / 10);
        cx.run_until_parked();

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 0);
    }

    #[crate::test]
    fn test_pending_input_timeout_resumes_when_owner_is_released(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 7 / 10);
        cx.run_until_parked();

        let pause_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, true, cx));
        });
        cx.run_until_parked();

        drop(pause_owner);
        cx.update(|_, _| {});
        cx.run_until_parked();
        cx.update(|window, cx| {
            let timeout = window
                .pending_input()
                .and_then(|pending_input| pending_input.timeout())
                .expect("pending input timeout");
            assert!(!timeout.is_paused());
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT * 3 / 10);
        });

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 3 / 10);
        cx.run_until_parked();

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 1);
        assert_eq!(secondary_action_count.get(), 0);
    }

    #[crate::test]
    fn test_pending_input_timeout_resets_when_binding_advances(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);
        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT / 2);
        cx.run_until_parked();
        let pause_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, true, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let timeout = window
                .pending_input()
                .and_then(|pending_input| pending_input.timeout())
                .expect("pending input timeout");
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT / 2);
        });

        cx.simulate_keystrokes("h");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let pending_input = window.pending_input().expect("pending input");
            let timeout = pending_input.timeout().expect("pending input timeout");
            assert_eq!(pending_input.keystrokes().len(), 2);
            assert!(timeout.is_paused());
            assert_eq!(timeout.remaining(cx), crate::PENDING_INPUT_TIMEOUT);
        });

        cx.executor()
            .advance_clock(crate::PENDING_INPUT_TIMEOUT * 2);
        cx.run_until_parked();
        cx.update(|window, _| assert!(window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 0);

        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, false, cx));
        });
        cx.run_until_parked();
        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();

        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 1);
    }

    #[crate::test]
    fn test_clearing_pending_input_invalidates_timeout_pause(cx: &mut TestAppContext) {
        let (cx, action_count, secondary_action_count) = setup_pending_input_timeout_test(cx);
        simulate_pending_binding(cx);
        let pause_owner = cx.update(|_, cx| cx.new(|_| PendingInputTimeoutPauseOwner));
        cx.update(|window, cx| {
            assert!(window.set_pending_input_timeout_paused(&pause_owner, true, cx));
            window.focus(&cx.focus_handle(), cx);
            assert!(!window.has_pending_keystrokes());
        });

        drop(pause_owner);
        cx.update(|_, _| {});
        cx.run_until_parked();
        cx.executor().advance_clock(crate::PENDING_INPUT_TIMEOUT);
        cx.run_until_parked();

        cx.update(|window, _| assert!(window.pending_input_is_none()));
        assert_eq!(action_count.get(), 0);
        assert_eq!(secondary_action_count.get(), 0);
    }

    #[crate::test]
    fn test_input_handler_pending(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new("ctrl-b", TestAction, Some("Terminal"))]);
            cx.bind_keys([KeyBinding::new("ctrl-b h", TestAction, Some("Terminal"))]);
            cx.bind_keys([KeyBinding::new("ctrl-x k", TestAction, Some("Terminal"))]);
        });
        let (test, cx) = cx.add_window_view(|_, cx| PendingTextInputTestView::new(cx));
        let focus_handle = test.update(cx, |test, _| test.focus_handle.clone());
        cx.update(|window, cx| {
            window.focus(&focus_handle, cx);
            window.activate_window();
        });

        assert_eq!(query_prefers_ime_for_printable_keys(cx), Some(true));
        cx.simulate_keystrokes("ctrl-x");
        cx.update(|window, _| assert!(window.has_pending_keystrokes()));
        assert_eq!(query_prefers_ime_for_printable_keys(cx), Some(false));

        let prefers_ime_after_blur = {
            let mut platform_window = cx.test_window(cx.window_handle());
            let mut input_handler = platform_window.take_input_handler();
            cx.update(|window, cx| {
                window.blur(cx);
                assert!(!window.has_pending_keystrokes());
                assert!(window.pending_input_is_none());
            });
            let prefers_ime = input_handler
                .as_mut()
                .map(|input_handler| input_handler.query_prefers_ime_for_printable_keys());
            if let Some(input_handler) = input_handler {
                platform_window.set_input_handler(input_handler);
            }
            prefers_ime
        };
        assert_eq!(prefers_ime_after_blur, Some(true));
        cx.update(|window, cx| window.focus(&focus_handle, cx));

        cx.simulate_keystrokes("ctrl-x");
        assert_eq!(query_prefers_ime_for_printable_keys(cx), Some(false));
        cx.simulate_keystrokes("k");
        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        assert_eq!(query_prefers_ime_for_printable_keys(cx), Some(true));
        test.update(cx, |test, _| {
            assert_eq!(test.action_count.get(), 1);
            assert_eq!(test.text.borrow().as_str(), "");
        });

        cx.simulate_keystrokes("ctrl-b [");
        test.update(cx, |test, _| assert_eq!(test.text.borrow().as_str(), "["))
    }
}

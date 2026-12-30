//! The layouts of the views that keep them. A frame lets go of every node no element asked it for,
//! so the nodes of a kept layout are its own: they are not asked for again, and go when it does.

use super::{
    AvailableSpace, CachedNode, EXPECT_MESSAGE, LayoutId, LayoutScopes, LayoutStyle,
    TaffyLayoutEngine, node_key,
};
use crate::{App, Bounds, Pixels, Point, Size, Style, Window};
use gpui_util::collections::{FxHashMap, FxHashSet};
use slotmap::{DefaultKey, SecondaryMap};
use std::{
    cell::{Cell, RefCell},
    mem,
    rc::Rc,
};
use taffy::{TaffyTree, TraversePartialTree as _, geometry, tree::NodeId};

/// What a measured node was asked to lie in, and the size it answered.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Asked {
    pub(super) known: Size<Option<Pixels>>,
    pub(super) available: Size<AvailableSpace>,
    pub(super) answered: Size<Pixels>,
}

/// A node asked for more sizes than this since it last changed is asked anew once it changes.
const MOST_ASKED: usize = 16;

/// Where a node lies in the one around it, and its size.
type Place = (geometry::Point<f32>, geometry::Size<f32>);

fn place_of(taffy: &TaffyTree, node: NodeId) -> Place {
    let layout = taffy.layout(node).expect(EXPECT_MESSAGE);
    (layout.location, layout.size)
}

/// Whose layout a node belongs to: a kept one's number, or the frame's own.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Hash)]
struct LayoutOwner(u64);

impl LayoutOwner {
    const FRAME: Self = Self(0);
}

/// The layout nodes of one view, alive as long as its state, or the kept layout around it, holds
/// them. A view that has not changed gives its root to the tree again instead of rendering. One laid
/// out again in its place goes on in the same kept layout, with the nodes and the root it has now, so
/// what is around it holds no layout that the view has no more.
pub(crate) struct KeptLayout {
    owner: Cell<LayoutOwner>,
    root: Cell<LayoutId>,
    nodes: RefCell<Vec<NodeId>>,
    within: RefCell<Vec<Rc<KeptLayout>>>,
    left: Rc<RefCell<Vec<NodeId>>>,
    came_apart: Cell<bool>,
}

impl KeptLayout {
    pub(crate) fn root(&self) -> LayoutId {
        self.root.get()
    }

    /// Says that the nodes went to elements that came out otherwise. What they hold from then on is
    /// not what the layout around the view was made by.
    pub(crate) fn comes_apart(&self) {
        self.came_apart.set(true);
    }

    /// Whether the view can only be laid out anew, along with what is around it.
    pub(crate) fn has_come_apart(&self) -> bool {
        let within = self.within.borrow();
        let all_it_draws = within.iter().find(|kept| kept.root == self.root);
        self.came_apart.get() || all_it_draws.is_some_and(|kept| kept.has_come_apart())
    }
}

impl Drop for KeptLayout {
    fn drop(&mut self) {
        let nodes = mem::take(self.nodes.get_mut());
        self.left.borrow_mut().extend(nodes.into_iter().rev());
    }
}

/// The nodes of what a view that keeps its drawing laid out at its prepaint, each in a box of its
/// own: its contents where the view is told its size, or the rows of a list. They stay as long as the
/// drawing does, so a view in them that is drawn alone finds what it lies in.
pub(crate) struct LaidWithin {
    scopes: LayoutScopes,
    /// The frame the engine was in then.
    frame: u64,
    left: Rc<RefCell<Vec<NodeId>>>,
}

impl Drop for LaidWithin {
    fn drop(&mut self) {
        let scopes = mem::take(&mut self.scopes).into_values();
        self.left
            .borrow_mut()
            .extend(scopes.flat_map(|scope| scope.nodes));
    }
}

/// A measured node of a kept layout.
struct KeptLeaf {
    laid_by: LayoutOwner,
    /// What the node was last asked to lay itself out in.
    settled: Option<Asked>,
    /// What else it was asked since it last changed. The layout around it was made by those answers
    /// too. None where they were too many to keep.
    probed: Option<Vec<Asked>>,
    /// Whether the engine forgot what the node answered, so what it is asked next is all of it.
    is_forgotten: bool,
}

impl KeptLeaf {
    fn laid_by(laid_by: LayoutOwner) -> Self {
        Self {
            laid_by,
            settled: None,
            probed: Some(Vec::new()),
            is_forgotten: false,
        }
    }

    fn answered(&mut self, asked: Asked, final_layout: bool) {
        if self.is_forgotten {
            *self = Self::laid_by(self.laid_by);
        }
        let probed = match final_layout {
            true => self.settled.replace(asked),
            false => Some(asked),
        };
        let probed = probed.filter(|probed| self.settled.as_ref() != Some(probed));
        let (Some(probed), Some(kept)) = (probed, &mut self.probed) else {
            return;
        };
        if kept.contains(&probed) {
            return;
        }
        match kept.len() < MOST_ASKED {
            true => kept.push(probed),
            false => self.probed = None,
        }
    }
}

/// A kept layout that new elements of its view are taking over, node by node.
struct Adoption {
    kept: Rc<KeptLayout>,
    next: usize,
    same: bool,
    /// The measured nodes whose size does not stand by their key.
    measured: Vec<NodeId>,
    /// Whether one of them was laid out before the adoption ended, and answered otherwise.
    answered_otherwise: bool,
}

/// Where a frame laid a node. That of the root of a kept layout is kept past what the root lay in.
#[derive(Clone, Copy)]
pub(crate) struct LaidAt {
    pub(super) bounds: Bounds<Pixels>,
    /// The corner of its border box in device pixels, not rounded.
    pub(super) outer_origin: Point<f32>,
}

impl LaidAt {
    /// How far into a device pixel it lies.
    pub(crate) fn into_pixel(self) -> Point<f32> {
        self.outer_origin.map(f32::fract)
    }
}

/// Where the engine stood when it began to lay out one view.
pub(crate) struct LayingOut {
    nodes: usize,
    within: usize,
    owner: LayoutOwner,
    adoption: Option<Adoption>,
}

/// Where the root of a kept layout lies.
enum Held {
    By {
        around: NodeId,
        at: usize,
    },
    /// It is laid out by itself, in this space if it was yet.
    Alone(Option<Size<AvailableSpace>>),
}

/// The place of a view that is laid out again. Its new elements may take the root it had along, into
/// a box around it or out of one, so only what was read before them says where the view lies.
struct Seat {
    root: NodeId,
    was: Place,
    held: Held,
}

/// Where the engine stood when it began to lay one view out again in its place, and what the view
/// fills if it is all that the window draws.
pub(crate) struct LayingAgain {
    began: LayingOut,
    seat: Seat,
    filled: Option<Size<Pixels>>,
}

#[derive(Default)]
pub(super) struct KeptLayouts {
    /// The nodes made for the view being laid out, after those of what it lies in.
    nodes: Vec<NodeId>,
    /// The kept layouts placed in the view being laid out, after those of what it lies in.
    within: Vec<Rc<KeptLayout>>,
    /// The nodes kept by views that nothing holds any more. A tree that starts over has another
    /// one, so what was kept in the old tree is not looked for here.
    left: Rc<RefCell<Vec<NodeId>>>,
    leaves: SecondaryMap<DefaultKey, KeptLeaf>,
    owner: LayoutOwner,
    last_owner: LayoutOwner,
    adoption: Option<Adoption>,
    /// The last layout kept before the frame, or the part of it now drawn alone, began.
    kept_before: LayoutOwner,
    /// The layouts kept before the frame of whose measured elements one holds an answer it gave in it,
    /// to a part that was given up too: what is drawn in its stead holds them.
    asked: FxHashSet<LayoutOwner>,
    /// Those elements.
    asked_nodes: FxHashSet<DefaultKey>,
    /// Whether a view laid out again in its place may have come to another size there.
    unsettled: bool,
    /// Where each root lay whose place another node took since the tree was last settled, by the
    /// node that took it.
    was: FxHashMap<NodeId, Place>,
    /// The measured nodes asked for a size as the tree is settled, and whether the answer each holds is
    /// the one it is laid out by.
    settling: Option<FxHashMap<DefaultKey, bool>>,
}

impl KeptLayouts {
    /// Whether the node asked for next is a kept layout's own.
    pub(super) fn are_laid_out(&self) -> bool {
        self.owner != LayoutOwner::FRAME
    }

    pub(super) fn start_over(&mut self) {
        *self = Self {
            last_owner: self.last_owner,
            kept_before: self.last_owner,
            ..Self::default()
        };
    }

    pub(super) fn hold_leaf(&mut self, node: DefaultKey) {
        if self.are_laid_out() {
            let laid_by = self.owner;
            self.leaves.insert(node, KeptLeaf::laid_by(laid_by));
        }
    }

    pub(super) fn settled(&mut self) {
        self.unsettled = false;
        self.was.clear();
    }

    /// Has the layouts kept by now stand in the frame.
    pub(super) fn stand(&mut self) {
        self.kept_before = self.last_owner;
    }

    pub(super) fn forget_asked(&mut self) {
        self.asked.clear();
        self.asked_nodes.clear();
    }

    /// `is_held` is whether the element of the node holds this answer now, and not the one before it.
    pub(super) fn answered(
        &mut self,
        node: DefaultKey,
        asked: Asked,
        final_layout: bool,
        is_held: bool,
    ) {
        if (is_held || final_layout)
            && let Some(settling) = &mut self.settling
        {
            settling.insert(node, final_layout);
        }
        let Some(leaf) = self.leaves.get_mut(node) else {
            return;
        };
        if is_held && leaf.laid_by <= self.kept_before {
            self.asked.insert(leaf.laid_by);
            self.asked_nodes.insert(node);
        }
        leaf.answered(asked, final_layout);
    }

    /// Asks an adopted node for its size again before its layout is taken as it was.
    pub(super) fn ask_adopted(&mut self, node: NodeId) {
        if let Some(adoption) = self.adoption.as_mut() {
            adoption.measured.push(node);
        }
    }
}

impl TaffyLayoutEngine {
    pub(super) fn end_kept_frame(&mut self) {
        self.kept.forget_asked();
        self.kept.stand();
        self.end_kept_part();
    }

    pub(super) fn end_kept_part(&mut self) {
        self.kept.within.clear();
        self.remove_left();
    }

    /// Has the boxes laid out from now on be those of a view that is prepainted, which had `last`.
    /// Answers those of what it lies in. A view prepainted and taken back in this frame had other
    /// elements then, so it begins with none.
    pub(crate) fn begin_within(&mut self, last: Option<Box<LaidWithin>>) -> LayoutScopes {
        let last = last.filter(|last| {
            last.frame != self.cache.frame && Rc::ptr_eq(&last.left, &self.kept.left)
        });
        let scopes = last.map(|mut last| mem::take(&mut last.scopes));
        mem::replace(&mut self.cache.scopes, scopes.unwrap_or_default())
    }

    /// Lets go of what the view did not ask for again, and goes on in what it lies in.
    pub(crate) fn end_within(&mut self, around: LayoutScopes) -> Option<Box<LaidWithin>> {
        let mut scopes = mem::replace(&mut self.cache.scopes, around);
        let left = self.kept.left.clone();
        scopes.retain(|_, scope| {
            let requested = mem::take(&mut scope.requested);
            left.borrow_mut().extend(scope.nodes.drain(requested..));
            requested > 0
        });
        let frame = self.cache.frame;
        (!scopes.is_empty()).then(|| {
            Box::new(LaidWithin {
                scopes,
                frame,
                left,
            })
        })
    }

    fn remove_left(&mut self) {
        let left = mem::take(&mut *self.kept.left.borrow_mut());
        for node in &left {
            if self.taffy.child_count(*node) > 0 {
                self.taffy.set_children(*node, &[]).expect(EXPECT_MESSAGE);
            }
        }
        for node in left {
            // The parent is laid out anew without it, which removing the node alone does not say.
            if let Some(parent) = self.taffy.parent(node) {
                self.taffy.remove_child(parent, node).expect(EXPECT_MESSAGE);
            }
            self.taffy.remove(node).expect(EXPECT_MESSAGE);
            let key = node_key(node);
            self.contexts.remove(key);
            self.cache.nodes.remove(key);
            self.kept.leaves.remove(key);
        }
    }

    pub(super) fn make_kept_node(&mut self, style: LayoutStyle, children: &[NodeId]) -> NodeId {
        let node = self.taffy.new_leaf(style.to_taffy()).expect(EXPECT_MESSAGE);
        let cached = CachedNode {
            style,
            frame: self.cache.frame,
            stretched: None,
        };
        self.cache.nodes.insert(node_key(node), cached);
        for child in children {
            self.roots.remove(node_key(*child));
        }
        if !children.is_empty() {
            self.taffy
                .set_children(node, children)
                .expect(EXPECT_MESSAGE);
        }
        self.kept.nodes.push(node);
        node
    }

    /// Begins the layout of a view whose nodes are to be kept.
    pub(crate) fn begin_view(&mut self) -> LayingOut {
        self.remove_left();
        self.kept.last_owner.0 += 1;
        let owner = self.kept.last_owner;
        self.begin(owner, None)
    }

    pub(crate) fn end_view(&mut self, began: LayingOut, root: LayoutId) -> Rc<KeptLayout> {
        let kept = Rc::new(KeptLayout {
            owner: Cell::new(self.kept.owner),
            root: Cell::new(root),
            nodes: RefCell::new(self.kept.nodes.split_off(began.nodes)),
            within: RefCell::new(self.kept.within.split_off(began.within)),
            left: self.kept.left.clone(),
            came_apart: Cell::default(),
        });
        self.kept.owner = began.owner;
        self.kept.adoption = began.adoption;
        self.kept.within.push(kept.clone());
        kept
    }

    /// Lays a kept layout where its view is asked for one, and answers its root.
    pub(crate) fn place(&mut self, kept: &Rc<KeptLayout>) -> LayoutId {
        self.kept.within.push(kept.clone());
        let root = kept.root();
        self.unstretch(root.into());
        self.places.remove(node_key(root.into()));
        root
    }

    fn unstretch(&mut self, node: NodeId) -> Option<Size<Pixels>> {
        let cached = &mut self.cache.nodes[node_key(node)];
        let filled = cached.stretched.take()?;
        let style = cached.style.to_taffy();
        self.taffy.set_style(node, style).expect(EXPECT_MESSAGE);
        Some(filled)
    }

    /// Whether a measured element of `kept`, or of a layout kept in it, holds an answer it gave in this
    /// frame, and so no longer what it was drawn from.
    pub(crate) fn asked_again(&self, kept: &KeptLayout) -> bool {
        !self.kept.asked.is_empty()
            && (self.asked_itself(kept)
                || (kept.within.borrow().iter()).any(|within| self.asked_again(within)))
    }

    /// The same, of the elements that the view of `kept` has beside those of the views in it.
    pub(crate) fn asked_itself(&self, kept: &KeptLayout) -> bool {
        self.kept.asked.contains(&kept.owner.get())
    }

    /// Whether the measured element of `node` is not drawn as it was before this frame any more, by the
    /// answer it gave in it.
    pub(crate) fn answered_anew(&self, node: LayoutId) -> bool {
        self.kept.asked_nodes.contains(&node_key(node.into()))
    }

    /// Where the root of `kept` lies, once it was asked for.
    pub(crate) fn laid_at(&self, kept: &KeptLayout) -> Option<LaidAt> {
        self.place_of(kept.root())
    }

    /// Has the root of `kept` lie where a frame laid it.
    pub(crate) fn lay_at(&mut self, kept: &KeptLayout, at: LaidAt) {
        self.put(kept.root(), at);
    }

    /// Has `root`, which was laid out by itself, lie where a frame laid what it is drawn in place of.
    pub(crate) fn lay_apart_at(&mut self, root: LayoutId, at: LaidAt, scale_factor: f32) {
        self.lay_from(root, at.outer_origin, scale_factor);
    }

    /// Begins to hand the nodes of `kept`, whose places are settled, to new elements of its view.
    pub(crate) fn begin_adoption(&mut self, kept: Rc<KeptLayout>) -> LayingOut {
        self.adopt_for(LayoutOwner::FRAME, kept)
    }

    /// Whether what asks for a layout now stands among elements that take over one whose places are
    /// settled. A view there lies as it was laid out, and no other layout fits.
    pub(crate) fn hands_a_layout_over(&self) -> bool {
        self.kept.owner == LayoutOwner::FRAME && self.kept.adoption.is_some()
    }

    fn adopt_for(&mut self, owner: LayoutOwner, kept: Rc<KeptLayout>) -> LayingOut {
        for node in kept.nodes.borrow().iter() {
            self.places.remove(node_key(*node));
        }
        let adoption = Adoption {
            kept,
            next: 0,
            same: true,
            measured: Vec::new(),
            answered_otherwise: false,
        };
        self.begin(owner, Some(adoption))
    }

    /// Begins to lay a view that changed out again where `kept` lies. The nodes its elements ask
    /// for as they did before stay, up to the first that is another.
    pub(crate) fn begin_again(&mut self, kept: Rc<KeptLayout>) -> LayingAgain {
        self.remove_left();
        let root = kept.root().into();
        let seat = self.seat_of(root);
        let filled = self.unstretch(root);
        self.kept.last_owner.0 += 1;
        let began = self.adopt_for(self.kept.last_owner, kept);
        LayingAgain {
            began,
            seat,
            filled,
        }
    }

    fn seat_of(&self, root: NodeId) -> Seat {
        let around = self.taffy.parent(root);
        let space = self.roots.get(node_key(root)).copied();
        let held = around.map_or(Held::Alone(space), |around| {
            let at = self.taffy.child_ids(around).position(|child| child == root);
            let at = at.expect("a node is among its parent's children");
            Held::By { around, at }
        });
        Seat {
            root,
            was: self.settled_at(root),
            held,
        }
    }

    fn settled_at(&self, node: NodeId) -> Place {
        let was = self.kept.was.get(&node).copied();
        was.unwrap_or_else(|| place_of(&self.taffy, node))
    }

    /// Puts the view's layout as it is now in the place of the one it had, whose other nodes go. What
    /// is around it is laid out by it once it is asked to settle.
    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub(crate) fn end_again(
        &mut self,
        LayingAgain {
            began,
            seat,
            filled,
        }: LayingAgain,
        root: LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let adoption = mem::replace(&mut self.kept.adoption, began.adoption)
            .expect("a layout ends where it began");
        let owner = mem::replace(&mut self.kept.owner, began.owner);
        let made = self.kept.nodes.split_off(began.nodes);
        let within = self.kept.within.split_off(began.within);
        let kept = adoption.kept;
        let mut nodes = kept.nodes.borrow_mut();
        let left = nodes.split_off(adoption.next);
        kept.left.borrow_mut().extend(left.into_iter().rev());
        for node in nodes.iter() {
            if let Some(leaf) = self.kept.leaves.get_mut(node_key(*node)) {
                leaf.laid_by = owner;
            }
        }
        nodes.extend(made);
        drop(nodes);
        kept.owner.set(owner);
        kept.root.set(root);
        kept.within.replace(within);
        self.kept.unsettled |= adoption.answered_otherwise;
        for node in adoption.measured {
            if self.was_asked_much(node) || !self.answers_as_before(node_key(node), window, cx) {
                self.kept.unsettled = true;
                self.ask_anew(node);
            }
        }
        let root_now = NodeId::from(root);
        if seat.root != root_now {
            self.take_seat(seat, root_now);
        }
        if let Some(filled) = filled {
            self.stretch_auto_size_to_fill(root, filled, window.scale_factor());
        }
        self.kept.within.push(kept);
    }

    fn take_seat(&mut self, seat: Seat, new: NodeId) {
        let Seat {
            root: old,
            was,
            held,
        } = seat;
        self.kept.was.remove(&old);
        self.kept.was.insert(new, was);
        self.kept.unsettled = true;
        if let Some(holder) = self.taffy.parent(new) {
            self.taffy.remove_child(holder, new).expect(EXPECT_MESSAGE);
        }
        match held {
            Held::By { around, at } => {
                // The view that is all this one drew may have taken the seat, and `old` be gone.
                if self.taffy.child_ids(around).any(|child| child == old) {
                    self.taffy.remove_child(around, old).expect(EXPECT_MESSAGE);
                }
                self.taffy
                    .insert_child_at_index(around, at, new)
                    .expect(EXPECT_MESSAGE);
            }
            Held::Alone(space) => {
                self.roots.remove(node_key(old));
                if let Some(space) = space {
                    self.roots.insert(node_key(new), space);
                }
            }
        }
    }

    /// Lays out what `kept` lies in again, if its view may have come to another size there. None
    /// where nothing around it moved. Else what is drawn around it has to be drawn too, by a view
    /// whose layout holds all that moved: none that has one of the nodes answered for its root.
    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub(crate) fn settle_around(
        &mut self,
        kept: &KeptLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Vec<LayoutId>> {
        if !self.kept.unsettled {
            return None;
        }
        let root = NodeId::from(kept.root());
        let around =
            std::iter::successors(self.taffy.parent(root), |node| self.taffy.parent(*node))
                .collect::<Vec<_>>();
        let top = around.last().copied().unwrap_or(root);
        let Some(space) = self.roots.get(node_key(top)).copied() else {
            return Some(Vec::new());
        };
        let (_, top_was) = self.settled_at(top);
        let was = (around.iter())
            .map(|node| {
                let children = self.taffy.child_ids(*node);
                (children.map(|child| (child, self.settled_at(child)))).collect()
            })
            .collect::<Vec<Vec<_>>>();

        self.kept.settling = Some(FxHashMap::default());
        self.compute_layout(top.into(), space, window, cx);
        let asked = self.kept.settling.take().unwrap_or_default();
        self.kept.settled();

        let (_, top_is) = place_of(&self.taffy, top);
        if top_was != top_is {
            return Some(around.into_iter().map(LayoutId).collect());
        }
        let moved = was.iter().rposition(|children| {
            let mut children = children.iter();
            children.any(|(child, was)| place_of(&self.taffy, *child) != *was)
        });
        // What such a node was asked last is not what it is drawn by, and only its element, laid
        // out again, asks it for that.
        let unsettled = (asked.into_iter().filter(|(_, is_settled)| !is_settled))
            .filter_map(|(node, _)| {
                let mut at = NodeId::from(slotmap::Key::data(&node).as_ffi());
                while at != root {
                    let parent = self.taffy.parent(at)?;
                    if let Some(at) = around.iter().position(|node| *node == parent)
                        && parent != root
                    {
                        return Some(at);
                    }
                    at = parent;
                }
                None
            })
            .max();
        let holds = moved.max(unsettled)?;
        Some(around[..holds].iter().copied().map(LayoutId).collect())
    }

    /// Whether the elements asked for the layout as it was kept, node for node, and each measured
    /// one answers as the one before it did. If not, the sizes the engine holds of the measured nodes
    /// they took are another element's answers, so it asks each of them again.
    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub(crate) fn end_adoption(
        &mut self,
        began: LayingOut,
        root: LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let adoption = mem::replace(&mut self.kept.adoption, began.adoption)
            .expect("an adoption ends where it began");
        self.kept.owner = began.owner;
        let stands = adoption.same
            && !adoption.answered_otherwise
            && adoption.kept.root() == root
            && (adoption.measured.iter())
                .all(|node| self.answers_as_before(node_key(*node), window, cx));
        for node in adoption.measured {
            if !stands || self.was_asked_much(node) {
                self.ask_anew(node);
            }
        }
        stands
    }

    /// Asks the measured nodes that lie in `root` for their sizes before it is laid out by itself. An
    /// element that a text draws among its words is, as the view around it is asked for its layout:
    /// amid the adoption, when the engine still holds what the elements before these answered.
    #[cfg_attr(feature = "stacker", stacksafe::stacksafe)]
    pub(super) fn ask_adopted_in(&mut self, root: NodeId, window: &mut Window, cx: &mut App) {
        let Some(adoption) = &mut self.kept.adoption else {
            return;
        };
        let taffy = &self.taffy;
        let (within, others) = mem::take(&mut adoption.measured)
            .into_iter()
            .partition::<Vec<_>, _>(|node| {
                std::iter::successors(Some(*node), |node| taffy.parent(*node))
                    .any(|node| node == root)
            });
        adoption.measured = others;
        for node in within {
            if !self.answers_as_before(node_key(node), window, cx) {
                self.ask_anew(node);
                if let Some(adoption) = &mut self.kept.adoption {
                    adoption.answered_otherwise = true;
                }
            }
        }
    }

    /// Whether what the node was asked will soon be too much to keep, as when it is as wide as a pane
    /// whose edge is dragged and is asked for another width at every step. Its element is drawn now, so
    /// it can take the answers of being asked anew.
    fn was_asked_much(&self, node: NodeId) -> bool {
        let leaf = self.kept.leaves.get(node_key(node));
        let probed = leaf.and_then(|leaf| leaf.probed.as_ref());
        probed.is_some_and(|probed| probed.len() > MOST_ASKED / 2)
    }

    fn ask_anew(&mut self, node: NodeId) {
        if let Some(leaf) = self.kept.leaves.get_mut(node_key(node)) {
            leaf.is_forgotten = true;
        }
        self.taffy.mark_dirty(node).expect(EXPECT_MESSAGE);
    }

    /// Whether the node, which another element has now, answers all it was asked as it did before.
    /// What is around it was made by each of those answers and not by the last alone: a text that is
    /// cut short fits any width it is given, and asks for its own only where none is. The last is
    /// asked for last, as the element is drawn by it.
    fn answers_as_before(&mut self, node: DefaultKey, window: &mut Window, cx: &mut App) -> bool {
        let leaf = self.kept.leaves.get(node);
        let Some((leaf, context)) = leaf.zip(self.contexts.get_mut(node)) else {
            return true;
        };
        let Some(probed) = &leaf.probed else {
            return false;
        };
        let probed = probed.iter().map(|probed| (probed, false));
        let mut asked = probed.chain(leaf.settled.iter().map(|settled| (settled, true)));
        asked.all(|(asked, final_layout)| {
            let answered = context.measure(asked.known, asked.available, final_layout, window, cx);
            answered.size == asked.answered
        })
    }

    fn begin(&mut self, owner: LayoutOwner, adoption: Option<Adoption>) -> LayingOut {
        LayingOut {
            nodes: self.kept.nodes.len(),
            within: self.kept.within.len(),
            owner: mem::replace(&mut self.kept.owner, owner),
            adoption: mem::replace(&mut self.kept.adoption, adoption),
        }
    }

    /// The next node of the layout being adopted, when it is the one asked for.
    pub(super) fn adopt(
        &mut self,
        style: &Style,
        rem_size: Pixels,
        scale_factor: f32,
        children: &[LayoutId],
        measured: bool,
    ) -> Option<NodeId> {
        let adoption = self.kept.adoption.as_mut();
        let adoption = adoption.filter(|adoption| adoption.same)?;
        let children = LayoutId::to_taffy_slice(children);
        let node = adoption.kept.nodes.borrow().get(adoption.next).copied();
        let node = node.filter(|node| {
            let key = node_key(*node);
            let kept = &self.cache.nodes[key].style;
            kept.matches(style, rem_size, scale_factor)
                && self.contexts.contains_key(key) == measured
                && self.taffy.child_ids(*node).eq(children.iter().copied())
        });
        let Some(node) = node else {
            adoption.same = false;
            return None;
        };
        adoption.next += 1;
        for child in children {
            self.roots.remove(node_key(*child));
        }
        Some(node)
    }
}

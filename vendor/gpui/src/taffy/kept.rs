//! The layouts of the views that keep them. A frame lets go of every node no element asked it for,
//! so the nodes of a kept layout are its own: they are not asked for again, and go when it does.

use super::{
    AvailableSpace, CachedNode, EXPECT_MESSAGE, LayoutId, LayoutStyle, TaffyLayoutEngine, node_key,
};
use crate::{App, Pixels, Size, Style, Window};
use gpui_util::collections::FxHashSet;
use slotmap::{DefaultKey, SecondaryMap};
use std::{cell::RefCell, mem, rc::Rc};
use taffy::{TraversePartialTree as _, tree::NodeId};

type Asked = (Size<Option<Pixels>>, Size<AvailableSpace>, Size<Pixels>);

/// Whose layout a node belongs to: a kept one's number, or the frame's own.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Hash)]
struct LayoutOwner(u64);

impl LayoutOwner {
    const FRAME: Self = Self(0);
}

/// The layout nodes of one view, alive as long as its state, or the kept layout around it, holds
/// them. A view that has not changed gives its root to the tree again instead of rendering.
pub(crate) struct KeptLayout {
    owner: LayoutOwner,
    root: LayoutId,
    nodes: Vec<NodeId>,
    within: Vec<Rc<KeptLayout>>,
    left: Rc<RefCell<Vec<NodeId>>>,
}

impl Drop for KeptLayout {
    fn drop(&mut self) {
        let nodes = mem::take(&mut self.nodes);
        self.left.borrow_mut().extend(nodes.into_iter().rev());
    }
}

/// A measured node of a kept layout.
struct KeptLeaf {
    laid_by: LayoutOwner,
    /// What the node was last asked to lay itself out in, and the size it answered.
    settled: Option<Asked>,
}

/// A kept layout that new elements of its view are taking over, node by node.
struct Adoption {
    kept: Rc<KeptLayout>,
    next: usize,
    same: bool,
    /// The measured nodes whose size does not stand by their key.
    measured: Vec<NodeId>,
}

/// Where the engine stood when it began to lay out one view.
pub(crate) struct LayingOut {
    nodes: usize,
    within: usize,
    owner: LayoutOwner,
    adoption: Option<Adoption>,
}

#[derive(Default)]
pub(super) struct KeptLayouts {
    /// The nodes made for the view being laid out, after those of what it lies in.
    nodes: Vec<NodeId>,
    /// The kept layouts placed in the view being laid out, after those of what it lies in.
    within: Vec<Rc<KeptLayout>>,
    /// The nodes of kept layouts nothing holds any more, each before the nodes under it. A tree
    /// that starts over has another one, so what was kept in the old tree is not looked for here.
    left: Rc<RefCell<Vec<NodeId>>>,
    leaves: SecondaryMap<DefaultKey, KeptLeaf>,
    owner: LayoutOwner,
    last_owner: LayoutOwner,
    adoption: Option<Adoption>,
    /// The last layout kept before the frame began.
    kept_before: LayoutOwner,
    /// The layouts kept before the frame whose measured nodes were asked for a size in it.
    asked: FxHashSet<LayoutOwner>,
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
            self.leaves.insert(
                node,
                KeptLeaf {
                    laid_by,
                    settled: None,
                },
            );
        }
    }

    pub(super) fn answered(&mut self, node: DefaultKey, asked: Asked, final_layout: bool) {
        let Some(leaf) = self.leaves.get_mut(node) else {
            return;
        };
        if leaf.laid_by <= self.kept_before {
            self.asked.insert(leaf.laid_by);
        }
        if final_layout {
            leaf.settled = Some(asked);
        }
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
        self.kept.asked.clear();
        self.kept.kept_before = self.kept.last_owner;
        self.kept.within.clear();
        self.remove_left();
    }

    fn remove_left(&mut self) {
        let left = mem::take(&mut *self.kept.left.borrow_mut());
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
            stretched: false,
        };
        self.cache.nodes.insert(node_key(node), cached);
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
            owner: self.kept.owner,
            root,
            nodes: self.kept.nodes.split_off(began.nodes),
            within: self.kept.within.split_off(began.within),
            left: self.kept.left.clone(),
        });
        self.kept.owner = began.owner;
        self.kept.adoption = began.adoption;
        self.kept.within.push(kept.clone());
        kept
    }

    /// Lays a kept layout where its view is asked for one, and answers its root.
    pub(crate) fn place(&mut self, kept: &Rc<KeptLayout>) -> LayoutId {
        self.kept.within.push(kept.clone());
        let root = kept.root;
        let node = &mut self.cache.nodes[node_key(root.into())];
        if mem::take(&mut node.stretched) {
            let style = node.style.to_taffy();
            self.taffy
                .set_style(root.into(), style)
                .expect(EXPECT_MESSAGE);
        }
        self.absolute_layout_bounds.remove(&root);
        self.absolute_outer_origins.remove(&root);
        root
    }

    /// Whether a measured node of `kept`, or of a layout kept in it, was asked for a size in this
    /// frame: what its elements hold of the last answer is then no longer what they were drawn from.
    pub(crate) fn asked_again(&self, kept: &KeptLayout) -> bool {
        !self.kept.asked.is_empty()
            && (self.kept.asked.contains(&kept.owner)
                || kept.within.iter().any(|within| self.asked_again(within)))
    }

    /// Begins to hand the nodes of `kept`, whose places are settled, to new elements of its view.
    pub(crate) fn begin_adoption(&mut self, kept: Rc<KeptLayout>) -> LayingOut {
        for node in &kept.nodes {
            self.absolute_layout_bounds.remove(&LayoutId(*node));
            self.absolute_outer_origins.remove(&LayoutId(*node));
        }
        self.begin(
            LayoutOwner::FRAME,
            Some(Adoption {
                kept,
                next: 0,
                same: true,
                measured: Vec::new(),
            }),
        )
    }

    /// Whether the elements asked for the layout as it was kept, node for node, and each measured
    /// one answers the size it was placed at. If not, the sizes the engine holds of the measured nodes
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
            && adoption.kept.root == root
            && (adoption.measured.iter())
                .all(|node| self.answers_as_settled(node_key(*node), window, cx));
        if !stands {
            for node in adoption.measured {
                self.taffy.mark_dirty(node).expect(EXPECT_MESSAGE);
            }
        }
        stands
    }

    fn answers_as_settled(&mut self, node: DefaultKey, window: &mut Window, cx: &mut App) -> bool {
        let settled = self.kept.leaves.get(node).and_then(|leaf| leaf.settled);
        let Some((known, available, answered)) = settled else {
            return true;
        };
        let Some(context) = self.contexts.get_mut(node) else {
            return true;
        };
        context.measure(known, available, true, window, cx) == answered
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
        let node = (adoption.kept.nodes.get(adoption.next).copied()).filter(|node| {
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
        if (children.iter()).any(|child| self.taffy.parent(*child) != Some(node)) {
            self.taffy
                .set_children(node, children)
                .expect(EXPECT_MESSAGE);
        }
        Some(node)
    }
}

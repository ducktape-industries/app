// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use accesskit::{Action, ActionData, ActionHandler, ActionRequest, NodeId, Point, Rect, TreeId};
use accesskit_consumer::{Node as NodeRef, NodeId as FullNodeId, Tree};
use objc2::rc::{Retained, WeakId};
use objc2::{ClassType, ProtocolType};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol};
use objc2_ui_kit::{UITextInput, UIView};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Debug;
use std::rc::Rc;

use crate::{
    elements::{ElementId, Elements, Met},
    node::PlatformNode,
    text_input::TextInputNode,
    util::from_cg_rect,
};

pub(crate) trait ActionHandlerNoMut {
    fn do_action(&self, request: ActionRequest);
}

pub(crate) struct ActionHandlerWrapper<H: ActionHandler>(RefCell<H>);

impl<H: 'static + ActionHandler> ActionHandlerWrapper<H> {
    pub(crate) fn new(inner: H) -> Self {
        Self(RefCell::new(inner))
    }
}

impl<H: ActionHandler> ActionHandlerNoMut for ActionHandlerWrapper<H> {
    fn do_action(&self, request: ActionRequest) {
        self.0.borrow_mut().do_action(request)
    }
}

#[derive(Debug)]
pub(crate) struct ActiveTextInput {
    /// The text input that last had the keyboard focus while the view edited.
    pub(crate) node: Option<(NodeId, TreeId)>,
    pub(crate) view: WeakId<UIView>,
}

/// Shared between the adapter and its contexts, since the application may
/// set it before the tree is initialized.
pub(crate) type ActiveTextInputCell = Rc<RefCell<Option<ActiveTextInput>>>;

/// A visible subview of the adapter's view that is no text input of it.
struct NativeView {
    view: Retained<UIView>,
    bounds: Rect,
}

pub(crate) struct Context {
    pub(crate) view: WeakId<UIView>,
    pub(crate) tree: RefCell<Tree>,
    pub(crate) action_handler: Rc<dyn ActionHandlerNoMut>,
    elements: RefCell<Option<Rc<Elements>>>,
    native_views: RefCell<Vec<NativeView>>,
    platform_nodes: RefCell<HashMap<ElementId, Retained<PlatformNode>>>,
    pub(crate) platform_focus: RefCell<Option<ElementId>>,
    /// The modal nodes that are open, each with where VoiceOver was when it opened.
    opened: RefCell<Vec<(FullNodeId, Option<ElementId>)>>,
    pub(crate) scrolls: Cell<bool>,
    pub(crate) active_text_input: ActiveTextInputCell,
    pub(crate) mtm: MainThreadMarker,
}

impl Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("view", &self.view)
            .field("tree", &self.tree)
            .field("action_handler", &"ActionHandler")
            .field("platform_nodes", &self.platform_nodes)
            .field("platform_focus", &self.platform_focus)
            .field("active_text_input", &self.active_text_input)
            .field("mtm", &self.mtm)
            .finish()
    }
}

impl Context {
    pub(crate) fn new(
        view: WeakId<UIView>,
        tree: Tree,
        action_handler: Rc<dyn ActionHandlerNoMut>,
        active_text_input: ActiveTextInputCell,
        mtm: MainThreadMarker,
    ) -> Rc<Self> {
        let context = Rc::new(Self {
            view,
            tree: RefCell::new(tree),
            action_handler,
            elements: RefCell::new(None),
            native_views: RefCell::new(Vec::new()),
            platform_nodes: RefCell::new(HashMap::new()),
            platform_focus: RefCell::new(None),
            opened: RefCell::new(Vec::new()),
            scrolls: Cell::new(false),
            active_text_input,
            mtm,
        });
        context.follow_keyboard_focus();
        context
    }

    /// What VoiceOver meets, worked out once for each tree.
    pub(crate) fn elements(&self) -> Rc<Elements> {
        if let Some(elements) = &*self.elements.borrow() {
            return Rc::clone(elements);
        }
        let native: Vec<Rect> = (self.native_views.borrow().iter())
            .map(|native| native.bounds)
            .collect();
        let elements = Rc::new(Elements::new(self.tree.borrow().state(), &native));
        *self.elements.borrow_mut() = Some(Rc::clone(&elements));
        elements
    }

    pub(crate) fn tree_changed(&self) {
        self.elements.take();
    }

    /// The app's own views over this one come and go, and move, with no tree to tell it.
    pub(crate) fn look_for_native_views(&self) {
        let Some(view) = self.view.load() else {
            return;
        };
        let text_input = <dyn UITextInput>::protocol();
        let found: Vec<NativeView> = (view.subviews().to_vec().into_iter())
            .filter(|subview: &&UIView| {
                let shows = !subview.isHidden() && unsafe { subview.alpha() } > 0.;
                let edits = text_input.is_some_and(|input| subview.conformsToProtocol(input));
                shows && !edits
            })
            .map(|subview| NativeView {
                view: subview.retain(),
                bounds: from_cg_rect(&view, subview.frame()),
            })
            .filter(|native| !native.bounds.is_empty())
            .collect();
        let same = |(a, b): (&NativeView, &NativeView)| a.view == b.view && a.bounds == b.bounds;
        let last = self.native_views.replace(found);
        let now = self.native_views.borrow();
        if last.len() != now.len() || !last.iter().zip(now.iter()).all(same) {
            self.elements.take();
        }
    }

    pub(crate) fn native_view(&self, index: usize) -> Option<Retained<UIView>> {
        let native = self.native_views.borrow();
        native.get(index).map(|native| native.view.clone())
    }

    pub(crate) fn native_view_at(&self, point: Point) -> Option<Retained<UIView>> {
        let elements = self.elements();
        let native = self.native_views.borrow();
        let mut over = (native.iter().enumerate().rev())
            .filter(|(index, _)| elements.top().contains(&Met::Native(*index)));
        let found = over.find(|(_, native)| native.bounds.contains(point));
        found.map(|(_, native)| native.view.clone())
    }

    /// Where VoiceOver goes back to when the modal node it was led into closed, called when another one
    /// is in front, or none.
    pub(crate) fn modal_changed(&self, now: &Elements) -> Option<ElementId> {
        let mut opened = self.opened.borrow_mut();
        let in_front = now.modal();
        let known = |modal| opened.iter().position(|(open, _)| *open == modal);
        let still_open = match in_front {
            None => 0,
            Some(modal) => known(modal).map_or(opened.len(), |at| at + 1),
        };
        if let Some((_, from)) = opened.drain(still_open..).next() {
            return from.filter(|id| now.is_element(*id));
        }
        if let Some(modal) = in_front.filter(|modal| opened.iter().all(|(open, _)| open != modal)) {
            opened.push((modal, *self.platform_focus.borrow()));
        }
        None
    }

    /// Follows the text input the app's view edits.
    pub(crate) fn follow_keyboard_focus(&self) {
        if let Some(active) = &mut *self.active_text_input.borrow_mut() {
            let tree = self.tree.borrow();
            let edited = tree.state().focus().filter(|node| node.is_text_input());
            if let Some(edited) = edited {
                active.node = Some(edited.locate());
            }
        }
    }

    /// Replaces the element of a node that started or stopped needing a
    /// [`TextInputNode`].
    pub(crate) fn get_or_create_platform_node(
        self: &Rc<Self>,
        id: ElementId,
    ) -> Option<Retained<PlatformNode>> {
        let is_text_input = {
            let tree = self.tree.borrow();
            let node = tree.state().node_by_id(id.node)?;
            self.elements().is_element(id) && TextInputNode::is_needed_for(&node)
        };
        if let Some(result) = self.platform_nodes.borrow().get(&id) {
            let object: &NSObject = PlatformNode::as_ns_object(result);
            if object.is_kind_of::<TextInputNode>() == is_text_input {
                return Some(result.clone());
            }
        }

        let result = if is_text_input {
            Retained::into_super(TextInputNode::new(self, id)?)
        } else {
            PlatformNode::new(self, id)?
        };
        let replaced = self.platform_nodes.borrow_mut().insert(id, result.clone());
        // Its dealloc can call `accessibilityContainer`, which reads the cache.
        // See https://github.com/flutter/flutter/issues/87247.
        drop(replaced);
        Some(result)
    }

    /// Lets go of the objects of what is no longer met. VoiceOver may still hold one, which answers
    /// nothing from then on.
    pub(crate) fn forget_what_is_gone(&self) {
        let elements = self.elements();
        let mut gone = Vec::new();
        self.platform_nodes.borrow_mut().retain(|id, node| {
            let stands = elements.stands(*id);
            if !stands {
                gone.push(node.clone());
            }
            stands
        });
        drop(gone);
    }

    pub(crate) fn act(&self, node: &NodeRef, action: Action, data: Option<ActionData>) {
        let (target_node, target_tree) = node.locate();
        self.do_action(ActionRequest {
            action,
            target_tree,
            target_node,
            data,
        });
    }

    pub(crate) fn do_action(&self, request: ActionRequest) {
        self.action_handler.do_action(request);
    }
}

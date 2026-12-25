// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

// Derived from the Flutter engine.
// Copyright 2013 The Flutter Authors. All rights reserved.
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE.chromium file.

use accesskit::{Action, ActionData, Live, Role, Toggled};
use accesskit_consumer::{Node as NodeRef, Tree, common_filter as filter};
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send, msg_send_id,
    mutability::MainThreadOnly,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_foundation::{CGRect, NSArray, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
    UIAccessibilityContainerType, UIAccessibilityCustomAction, UIAccessibilityElement,
    UIAccessibilityScrollDirection, UIAccessibilityTraitAdjustable,
    UIAccessibilityTraitAllowsDirectInteraction, UIAccessibilityTraitButton,
    UIAccessibilityTraitHeader, UIAccessibilityTraitImage, UIAccessibilityTraitLink,
    UIAccessibilityTraitNone, UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText, UIAccessibilityTraitTabBar,
    UIAccessibilityTraitUpdatesFrequently, UIAccessibilityTraits, UIResponder,
};
use std::{
    ffi::c_void,
    iter::successors,
    rc::{Rc, Weak},
};

use crate::{
    context::Context,
    elements::ElementId,
    text_input,
    util::{UIAccessibilityExpandedStatus, to_cg_rect, to_screen_rect, toggle_button_trait},
};

#[derive(Debug, PartialEq)]
enum Value {
    Bool(bool),
    Number(f64),
    String(String),
}

impl From<Value> for String {
    fn from(value: Value) -> Self {
        match value {
            Value::Bool(true) => "1".into(),
            Value::Bool(false) => "0".into(),
            Value::Number(n) => n.to_string(),
            Value::String(s) => s,
        }
    }
}

pub(crate) struct NodeWrapper<'a>(pub(crate) &'a NodeRef<'a>);

impl NodeWrapper<'_> {
    fn hint(&self) -> Option<String> {
        match self.words_beside() {
            Some(_) => None,
            None => self.0.description(),
        }
    }

    // VoiceOver says a hint after a pause, and not at all where a person
    // turned hints off, so a description is said as the value wherever that
    // is not a state, a number or what is typed.
    fn words_beside(&self) -> Option<Option<String>> {
        match self.value() {
            _ if self.0.is_text_input() => None,
            None => Some(None),
            Some(Value::String(words)) => Some(Some(words)),
            Some(_) => None,
        }
    }

    fn described_value(&self) -> Option<Value> {
        match (self.words_beside(), self.0.description()) {
            (Some(Some(words)), Some(description)) => {
                Some(Value::String(format!("{words}, {description}")))
            }
            (Some(None), Some(description)) => Some(Value::String(description)),
            _ => self.value(),
        }
    }

    fn is_one_of_several(&self) -> bool {
        matches!(self.0.role(), Role::RadioButton | Role::MenuItemRadio)
    }

    fn value(&self) -> Option<Value> {
        let toggled = self.0.toggled().filter(|_| !self.is_one_of_several());
        if let Some(toggled) = toggled {
            return Some(Value::Bool(toggled != Toggled::False));
        }
        let is_the_name = |words: &String| self.0.label().as_ref() == Some(words);
        if self.0.label_comes_from_value() {
            return None;
        }
        if self.0.is_text_input() {
            let text = text_input::text(self.0).filter(|text| !text.is_empty());
            let placeholder = self.0.placeholder().map(ToOwned::to_owned);
            let placeholder = placeholder.filter(|words| !is_the_name(words));
            return text.or(placeholder).map(Value::String);
        }
        if let Some(value) = self.0.value().filter(|words| !is_the_name(words)) {
            return Some(Value::String(value));
        }
        if let Some(value) = self.0.numeric_value() {
            return Some(Value::Number(value));
        }
        None
    }

    fn traits(&self) -> UIAccessibilityTraits {
        let mut traits = match self.0.role() {
            Role::Button
            | Role::DefaultButton
            | Role::DisclosureTriangle
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tab => unsafe { UIAccessibilityTraitButton },
            Role::Link => unsafe { UIAccessibilityTraitLink },
            Role::Image => unsafe { UIAccessibilityTraitImage },
            Role::Label => unsafe { UIAccessibilityTraitStaticText },
            Role::Heading => unsafe { UIAccessibilityTraitHeader },
            Role::Slider | Role::SpinButton => unsafe { UIAccessibilityTraitAdjustable },
            Role::SearchInput => unsafe { UIAccessibilityTraitSearchField },
            _ if self.0.is_clickable(&filter) && !self.0.is_text_input() => unsafe {
                UIAccessibilityTraitButton
            },
            _ => unsafe { UIAccessibilityTraitNone },
        };

        if self.0.is_disabled() {
            traits |= unsafe { UIAccessibilityTraitNotEnabled };
        }

        let toggled = self.0.toggled();
        let is_one_of_several = self.is_one_of_several();
        if toggled.is_some() && !is_one_of_several {
            traits |= toggle_button_trait();
        }

        let is_chosen = is_one_of_several && toggled == Some(Toggled::True);
        if is_chosen || self.0.is_selected() == Some(true) {
            traits |= unsafe { UIAccessibilityTraitSelected };
        }

        if self.0.role() == Role::ProgressIndicator || self.0.live() != Live::Off {
            traits |= unsafe { UIAccessibilityTraitUpdatesFrequently };
        }

        if self.0.is_touch_transparent() {
            traits |= unsafe { UIAccessibilityTraitAllowsDirectInteraction };
        }

        traits
    }

    fn container_traits(&self) -> UIAccessibilityTraits {
        match self.0.role() {
            Role::TabList => unsafe { UIAccessibilityTraitTabBar },
            _ => unsafe { UIAccessibilityTraitNone },
        }
    }

    fn container_type(&self) -> UIAccessibilityContainerType {
        match self.0.role() {
            Role::List | Role::ListBox | Role::DescriptionList | Role::Tree => {
                UIAccessibilityContainerType::List
            }
            Role::Article
            | Role::Banner
            | Role::Complementary
            | Role::ContentInfo
            | Role::Footer
            | Role::Form
            | Role::Main
            | Role::Navigation
            | Role::Region
            | Role::Search => UIAccessibilityContainerType::Landmark,
            // `DataTable` promises the rows and columns of
            // `UIAccessibilityContainerDataTable`, which these don't answer.
            Role::Table
            | Role::Grid
            | Role::TreeGrid
            | Role::ListGrid
            | Role::Group
            | Role::Dialog
            | Role::AlertDialog
            | Role::RadioGroup
            | Role::Toolbar => UIAccessibilityContainerType::SemanticGroup,
            _ => UIAccessibilityContainerType::None,
        }
    }

    fn identifier(&self) -> Option<&str> {
        self.0.author_id()
    }
}

pub(crate) struct PlatformNodeIvars {
    context: Weak<Context>,
    id: ElementId,
}

declare_class!(
    #[derive(Debug)]
    pub(crate) struct PlatformNode;

    unsafe impl ClassType for PlatformNode {
        #[inherits(NSObject)]
        type Super = UIAccessibilityElement;
        type Mutability = MainThreadOnly;
        const NAME: &'static str = "AccessKitNode";
    }

    impl DeclaredClass for PlatformNode {
        type Ivars = PlatformNodeIvars;
    }

    unsafe impl NSObjectProtocol for PlatformNode {}

    #[allow(non_snake_case)]
    unsafe impl PlatformNode {
        // Objective-C can't carry the ivars by value, so they come boxed.
        #[method_id(initWithAccessKitIvars:container:)]
        fn init_with_ivars(
            this: Allocated<Self>,
            ivars: *mut c_void,
            container: &AnyObject,
        ) -> Option<Retained<Self>> {
            // SAFETY: `init_args` boxed the ivars and gave up ownership of them.
            let ivars = unsafe { Box::from_raw(ivars.cast::<PlatformNodeIvars>()) };
            let this = this.set_ivars(*ivars);
            unsafe { msg_send_id![super(this), initWithAccessibilityContainer: container] }
        }

        #[method_id(accessibilityContainer)]
        fn container(&self) -> Option<Retained<AnyObject>> {
            self.resolve_container()
        }

        // Explicit no-op. The container is computed dynamically in the
        // `accessibilityContainer` getter. If we let UIAccessibilityElement's
        // implementation stash the init-time placeholder, internal UIKit
        // paths can return it and bypass our getter override.
        // See https://github.com/flutter/flutter/issues/54366.
        #[method(setAccessibilityContainer:)]
        fn set_container(&self, _container: Option<&AnyObject>) {}

        #[method(isAccessibilityElement)]
        fn is_element(&self) -> bool {
            self.element(|_| true).unwrap_or(false)
        }

        #[method_id(accessibilityLabel)]
        fn label(&self) -> Option<Retained<NSString>> {
            self.resolve_with_context(|_, _, context| {
                context
                    .elements()
                    .words(self.ivars().id)
                    .map(NSString::from_str)
            })
            .flatten()
        }

        #[method_id(accessibilityHint)]
        fn hint(&self) -> Option<Retained<NSString>> {
            self.element(|node| {
                let wrapper = NodeWrapper(node);
                wrapper.hint().map(|s| NSString::from_str(&s))
            })
            .flatten()
        }

        #[method_id(accessibilityValue)]
        fn value(&self) -> Option<Retained<NSString>> {
            self.element(|node| {
                let wrapper = NodeWrapper(node);
                wrapper
                    .described_value()
                    .map(|v| NSString::from_str(&String::from(v)))
            })
            .flatten()
        }

        #[method(accessibilityTraits)]
        fn traits(&self) -> UIAccessibilityTraits {
            self.element(|node| NodeWrapper(node).traits())
                .or_else(|| self.resolve(|node| NodeWrapper(node).container_traits()))
                .unwrap_or(unsafe { UIAccessibilityTraitNone })
        }

        #[method(accessibilityFrame)]
        fn frame(&self) -> CGRect {
            self.resolve_with_context(|_, _, context| {
                let view = context.view.load()?;
                Some(match context.elements().bounds(self.ivars().id) {
                    Some(rect) => to_cg_rect(&view, rect),
                    None => to_screen_rect(&view, view.bounds()),
                })
            })
            .flatten()
            .unwrap_or(CGRect::ZERO)
        }

        #[method_id(accessibilityLanguage)]
        fn language(&self) -> Option<Retained<NSString>> {
            self.resolve(|node| node.language().map(NSString::from_str))
                .flatten()
        }

        #[method(accessibilityExpandedStatus)]
        fn expanded_status(&self) -> UIAccessibilityExpandedStatus {
            self.element(|node| match node.data().is_expanded() {
                Some(true) => UIAccessibilityExpandedStatus::Expanded,
                Some(false) => UIAccessibilityExpandedStatus::Collapsed,
                None => UIAccessibilityExpandedStatus::Unsupported,
            })
            .unwrap_or(UIAccessibilityExpandedStatus::Unsupported)
        }

        // Unhandled, VoiceOver touches the element instead, which is how a
        // text input that is being edited moves its caret.
        #[method(accessibilityActivate)]
        fn activate(&self) -> bool {
            self.element_with_context(|node, context| {
                let data = node.data();
                let action = if node.is_text_input() {
                    let takes_focus = data.supports_action(Action::Focus) && !node.is_focused();
                    takes_focus.then_some(Action::Focus)
                } else if node.is_clickable(&filter) {
                    Some(Action::Click)
                } else {
                    let turned = match data.is_expanded() {
                        Some(true) => Action::Collapse,
                        _ => Action::Expand,
                    };
                    data.supports_action(turned).then_some(turned)
                };
                if let Some(action) = action {
                    context.act(node, action, None);
                }
                action.is_some()
            })
            .unwrap_or(false)
        }

        #[method(accessibilityIncrement)]
        fn increment(&self) {
            self.element_with_context(|node, context| {
                if node.supports_increment(&filter) {
                    context.act(node, Action::Increment, None);
                }
            });
        }

        #[method(accessibilityDecrement)]
        fn decrement(&self) {
            self.element_with_context(|node, context| {
                if node.supports_decrement(&filter) {
                    context.act(node, Action::Decrement, None);
                }
            });
        }

        #[method_id(accessibilityCustomActions)]
        fn custom_actions(&self) -> Option<Retained<NSArray<UIAccessibilityCustomAction>>> {
            self.element(|node| {
                let target: &AnyObject = self;
                let named = |action: &accesskit::CustomAction| unsafe {
                    UIAccessibilityCustomAction::initWithName_target_selector(
                        UIAccessibilityCustomAction::alloc(),
                        &NSString::from_str(&action.description),
                        Some(target),
                        sel!(performAccessKitCustomAction:),
                    )
                };
                NSArray::from_vec(node.data().custom_actions().iter().map(named).collect())
            })
        }

        #[method(performAccessKitCustomAction:)]
        fn perform_custom_action(&self, asked: &UIAccessibilityCustomAction) -> bool {
            let asked = unsafe { asked.name() }.to_string();
            self.element_with_context(|node, context| {
                let mut actions = node.data().custom_actions().iter();
                let id = actions.find(|action| *action.description == *asked)?.id;
                context.act(node, Action::CustomAction, Some(ActionData::CustomAction(id)));
                Some(())
            })
            .flatten()
            .is_some()
        }

        // VoiceOver asks the element it is on, and only the view knows what
        // is behind this screen.
        #[method(accessibilityPerformEscape)]
        fn perform_escape(&self) -> bool {
            let view = self.resolve_with_context(|_, _, context| context.view.load());
            view.flatten()
                .is_some_and(|view| unsafe { msg_send![&*view, accessibilityPerformEscape] })
        }

        #[method(accessibilityScroll:)]
        fn scroll(&self, direction: UIAccessibilityScrollDirection) -> Bool {
            // UIKit names the way the scroll bar moves up and down, and the way
            // the finger does left and right.
            let action = match direction {
                UIAccessibilityScrollDirection::Up => Action::ScrollUp,
                UIAccessibilityScrollDirection::Down => Action::ScrollDown,
                UIAccessibilityScrollDirection::Right
                | UIAccessibilityScrollDirection::Previous => Action::ScrollLeft,
                UIAccessibilityScrollDirection::Left | UIAccessibilityScrollDirection::Next => {
                    Action::ScrollRight
                }
                _ => return Bool::NO,
            };
            self.resolve_with_context(|node, _, context| {
                let mut around = successors(node.parent(), |node| node.parent());
                let scrolls = around.any(|around| around.clips_children());
                if scrolls {
                    context.scrolls.set(true);
                    context.act(node, action, None);
                }
                Bool::new(scrolls)
            })
            .unwrap_or(Bool::NO)
        }

        #[method_id(accessibilityElements)]
        fn elements(&self) -> Option<Retained<NSArray<NSObject>>> {
            self.resolve_with_context(|_, _, context| {
                let held = (context.elements().held_by(self.ivars().id).iter())
                    .filter_map(|id| context.get_or_create_platform_node(*id))
                    .map(PlatformNode::into_ns_object)
                    .collect();
                NSArray::from_vec(held)
            })
        }

        #[method(accessibilityContainerType)]
        fn container_type(&self) -> UIAccessibilityContainerType {
            self.resolve_with_context(|node, _, context| {
                let holds = !context.elements().held_by(self.ivars().id).is_empty();
                holds.then(|| NodeWrapper(node).container_type())
            })
            .flatten()
            .unwrap_or(UIAccessibilityContainerType::None)
        }

        // What a scroller hides is met too, by moving on past its edge.
        #[method(accessibilityElementDidBecomeFocused)]
        fn element_did_become_focused(&self) {
            self.element_with_context(|node, context| {
                *context.platform_focus.borrow_mut() = Some(self.ivars().id);
                context.act(node, Action::ScrollIntoView, None);
            });
        }

        #[method(accessibilityElementDidLoseFocus)]
        fn element_did_lose_focus(&self) {
            if let Some(context) = self.ivars().context.upgrade() {
                let mut platform_focus = context.platform_focus.borrow_mut();
                if *platform_focus == Some(self.ivars().id) {
                    *platform_focus = None;
                }
            }
        }

        #[method_id(accessibilityIdentifier)]
        fn identifier(&self) -> Option<Retained<NSString>> {
            self.resolve(|node| {
                let wrapper = NodeWrapper(node);
                wrapper.identifier().map(NSString::from_str)
            })
            .flatten()
        }
    }
);

impl PlatformNode {
    pub(crate) fn into_ns_object(this: Retained<Self>) -> Retained<NSObject> {
        let element = Retained::into_super(this);
        let responder = Retained::into_super(element);
        Retained::into_super(responder)
    }

    pub(crate) fn as_ns_object(&self) -> &NSObject {
        let element: &UIAccessibilityElement = self;
        let responder: &UIResponder = element;
        responder
    }

    pub(crate) fn into_any_object(this: Retained<Self>) -> Retained<AnyObject> {
        Retained::into_super(Self::into_ns_object(this))
    }

    pub(crate) fn new(context: &Rc<Context>, id: ElementId) -> Option<Retained<Self>> {
        let (ivars, container) = Self::init_args(context, id)?;
        let this = context.mtm.alloc::<Self>();
        Some(unsafe { msg_send_id![this, initWithAccessKitIvars: ivars, container: &*container] })
    }

    /// The ivars are leaked unless passed to `initWithAccessKitIvars:container:`.
    pub(crate) fn init_args(
        context: &Rc<Context>,
        id: ElementId,
    ) -> Option<(*mut c_void, Retained<AnyObject>)> {
        // UIAccessibilityElement's designated initializer is
        // `initWithAccessibilityContainer:`; plain `init` raises
        // NSInvalidArgumentException at runtime. Following Flutter's iOS
        // adapter, we pass the backing view as the init-time container
        // regardless of the node's real position in the tree, and report the
        // actual parent dynamically via the `accessibilityContainer` override.
        let view = context.view.load()?;
        let container = Retained::into_super(Retained::into_super(Retained::into_super(view)));
        let ivars = Box::new(PlatformNodeIvars {
            context: Rc::downgrade(context),
            id,
        });
        Some((Box::into_raw(ivars).cast(), container))
    }

    pub(crate) fn resolve<F, T>(&self, f: F) -> Option<T>
    where
        F: FnOnce(&NodeRef) -> T,
    {
        let context = self.ivars().context.upgrade()?;
        let tree = context.tree.borrow();
        let tree_state = tree.state();
        let node = tree_state.node_by_id(self.ivars().id.node)?;
        Some(f(&node))
    }

    pub(crate) fn resolve_with_context<F, T>(&self, f: F) -> Option<T>
    where
        F: FnOnce(&NodeRef, &Tree, &Rc<Context>) -> T,
    {
        let context = self.ivars().context.upgrade()?;
        let tree = context.tree.borrow();
        let tree_state = tree.state();
        let node = tree_state.node_by_id(self.ivars().id.node)?;
        Some(f(&node, &tree, &context))
    }

    /// Only while VoiceOver may stop here, not where the node is a container.
    fn element<T>(&self, f: impl FnOnce(&NodeRef) -> T) -> Option<T> {
        self.element_with_context(|node, _| f(node))
    }

    fn element_with_context<T>(&self, f: impl FnOnce(&NodeRef, &Rc<Context>) -> T) -> Option<T> {
        self.resolve_with_context(|node, _, context| {
            let is_element = context.elements().is_element(self.ivars().id);
            is_element.then(|| f(node, context))
        })
        .flatten()
    }

    fn resolve_container(&self) -> Option<Retained<AnyObject>> {
        let context = self.ivars().context.upgrade()?;
        let elements = context.elements();
        match elements.container_of(self.ivars().id) {
            _ if !elements.stands(self.ivars().id) => None,
            Some(container) => context
                .get_or_create_platform_node(container)
                .map(PlatformNode::into_any_object),
            None => {
                let view = context.view.load()?;
                Some(Retained::into_super(Retained::into_super(
                    Retained::into_super(view),
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Action, Node, NodeId, Toggled, Tree as TreeInfo, TreeId, TreeUpdate};

    const ROOT_ID: NodeId = NodeId(0);

    fn build_tree(nodes: Vec<(NodeId, Node)>) -> accesskit_consumer::Tree {
        let update = TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT_ID)),
            tree_id: TreeId::ROOT,
            focus: ROOT_ID,
        };
        accesskit_consumer::Tree::new(update, false)
    }

    fn with_single<F, R>(node: &Node, f: F) -> R
    where
        F: FnOnce(&NodeRef) -> R,
    {
        let tree = build_tree(vec![(ROOT_ID, node.clone())]);
        let state = tree.state();
        let tree_node = state.node_by_tree_local_id(ROOT_ID, TreeId::ROOT).unwrap();
        f(&tree_node)
    }

    fn wrapper_value(node: &Node) -> Option<Value> {
        with_single(node, |n| NodeWrapper(n).value())
    }

    fn node_traits(node: &Node) -> UIAccessibilityTraits {
        with_single(node, |n| NodeWrapper(n).traits())
    }

    fn node_container_type(node: &Node) -> UIAccessibilityContainerType {
        with_single(node, |n| NodeWrapper(n).container_type())
    }

    fn wrapper_identifier(node: &Node) -> Option<String> {
        with_single(node, |n| NodeWrapper(n).identifier().map(String::from))
    }

    // ---- hint ----

    fn said(node: &Node) -> [Option<String>; 2] {
        with_single(node, |n| {
            let node = NodeWrapper(n);
            [node.described_value().map(String::from), node.hint()]
        })
    }

    #[test]
    fn a_description_is_said_beside_the_name() {
        let mut row = Node::new(Role::Button);
        assert_eq!(said(&row), [None, None]);
        row.set_description("Two new messages");
        assert_eq!(said(&row), [Some("Two new messages".into()), None]);
        row.set_value("general");
        assert_eq!(said(&row), [Some("general, Two new messages".into()), None]);
    }

    #[test]
    fn a_description_stays_a_hint_beside_a_state_and_what_is_typed() {
        let why = Some("Rings on this phone".to_owned());
        let mut switch = Node::new(Role::Switch);
        switch.set_toggled(Toggled::True);
        let mut volume = Node::new(Role::Slider);
        volume.set_numeric_value(42.5);
        let mut field = Node::new(Role::TextInput);
        field.set_value("typed");
        for (mut node, value) in [(switch, "1"), (volume, "42.5"), (field, "typed")] {
            node.set_description("Rings on this phone");
            assert_eq!(said(&node), [Some(value.into()), why.clone()]);
        }
    }

    // ---- value ----

    #[test]
    fn value_toggled_true() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::True);
        assert_eq!(wrapper_value(&node), Some(Value::Bool(true)));
    }

    #[test]
    fn value_toggled_false() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::False);
        assert_eq!(wrapper_value(&node), Some(Value::Bool(false)));
    }

    #[test]
    fn value_toggled_mixed() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::Mixed);
        assert_eq!(wrapper_value(&node), Some(Value::Bool(true)));
    }

    #[test]
    fn value_text_string() {
        let mut node = Node::new(Role::TextInput);
        node.set_value("hello");
        assert_eq!(wrapper_value(&node), Some(Value::String("hello".into())));
    }

    #[test]
    fn an_empty_input_says_its_placeholder() {
        let mut node = Node::new(Role::TextInput);
        node.set_value("");
        node.set_placeholder("Message general");
        assert_eq!(
            wrapper_value(&node),
            Some(Value::String("Message general".into()))
        );
    }

    #[test]
    fn what_the_name_says_is_not_said_again() {
        let mut field = Node::new(Role::TextInput);
        field.set_label("Search");
        field.set_placeholder("Search");
        assert_eq!(wrapper_value(&field), None);
        field.set_value("Search");
        assert_eq!(wrapper_value(&field), Some(Value::String("Search".into())));
        let mut status = Node::new(Role::Status);
        status.set_label("Connecting");
        status.set_value("Connecting");
        assert_eq!(wrapper_value(&status), None);
    }

    #[test]
    fn value_is_none_when_value_is_for_label() {
        let mut node = Node::new(Role::Label);
        node.set_value("hello");
        assert!(wrapper_value(&node).is_none());
    }

    #[test]
    fn value_numeric() {
        let mut node = Node::new(Role::Slider);
        node.set_numeric_value(42.5);
        assert_eq!(wrapper_value(&node), Some(Value::Number(42.5)));
    }

    #[test]
    fn value_toggled_takes_priority() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::True);
        node.set_value("ignored");
        node.set_numeric_value(99.0);
        assert_eq!(wrapper_value(&node), Some(Value::Bool(true)));
    }

    #[test]
    fn value_string_over_numeric() {
        let mut node = Node::new(Role::ProgressIndicator);
        node.set_value("text");
        node.set_numeric_value(1.0);
        assert_eq!(wrapper_value(&node), Some(Value::String("text".into())));
    }

    #[test]
    fn value_none() {
        let node = Node::new(Role::Button);
        assert_eq!(wrapper_value(&node), None);
    }

    // ---- String::from(Value) ----

    #[test]
    fn rendered_value_bool_true_is_one() {
        assert_eq!(String::from(Value::Bool(true)), "1");
    }

    #[test]
    fn rendered_value_bool_false_is_zero() {
        assert_eq!(String::from(Value::Bool(false)), "0");
    }

    #[test]
    fn rendered_value_number_uses_display() {
        assert_eq!(String::from(Value::Number(42.5)), "42.5");
    }

    #[test]
    fn rendered_value_string_passthrough() {
        assert_eq!(String::from(Value::String("hello".into())), "hello");
    }

    // ---- traits ----

    #[test]
    fn traits_button() {
        let node = Node::new(Role::Button);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitButton } != 0);
    }

    #[test]
    fn traits_default_button() {
        let node = Node::new(Role::DefaultButton);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitButton } != 0);
    }

    #[test]
    fn traits_disclosure_triangle() {
        let node = Node::new(Role::DisclosureTriangle);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitButton } != 0);
    }

    #[test]
    fn traits_checkbox_is_button_and_toggle() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::False);
        let t = node_traits(&node);
        assert!(t & unsafe { UIAccessibilityTraitButton } != 0);
        assert!(t & toggle_button_trait() != 0);
    }

    #[test]
    fn traits_switch_is_button_and_toggle() {
        let mut node = Node::new(Role::Switch);
        node.set_toggled(Toggled::True);
        let t = node_traits(&node);
        assert!(t & unsafe { UIAccessibilityTraitButton } != 0);
        assert!(t & toggle_button_trait() != 0);
    }

    #[test]
    fn traits_button_mapped_roles() {
        for role in [
            Role::RadioButton,
            Role::Switch,
            Role::MenuItemCheckBox,
            Role::MenuItemRadio,
            Role::Tab,
        ] {
            let node = Node::new(role);
            assert!(
                node_traits(&node) & unsafe { UIAccessibilityTraitButton } != 0,
                "role {role:?}",
            );
        }
    }

    #[test]
    fn one_of_several_is_selected_and_not_switched_on() {
        for (toggled, chosen) in [(Toggled::True, true), (Toggled::False, false)] {
            let mut choice = Node::new(Role::RadioButton);
            choice.set_toggled(toggled);
            let traits = node_traits(&choice);
            assert_eq!(
                traits & unsafe { UIAccessibilityTraitSelected } != 0,
                chosen
            );
            assert_eq!(traits & toggle_button_trait(), 0);
            assert_eq!(wrapper_value(&choice), None);
        }
    }

    #[test]
    fn traits_toggled_true_and_mixed_set_toggle_button() {
        for toggled in [Toggled::True, Toggled::Mixed] {
            let mut node = Node::new(Role::CheckBox);
            node.set_toggled(toggled);
            assert!(
                node_traits(&node) & toggle_button_trait() != 0,
                "toggled {toggled:?}",
            );
        }
    }

    #[test]
    fn traits_link() {
        let node = Node::new(Role::Link);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitLink } != 0);
    }

    #[test]
    fn traits_image() {
        let node = Node::new(Role::Image);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitImage } != 0);
    }

    #[test]
    fn traits_label() {
        let node = Node::new(Role::Label);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitStaticText } != 0);
    }

    #[test]
    fn traits_heading() {
        let node = Node::new(Role::Heading);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitHeader } != 0);
    }

    #[test]
    fn traits_slider() {
        let node = Node::new(Role::Slider);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitAdjustable } != 0);
    }

    #[test]
    fn traits_spin_button() {
        let node = Node::new(Role::SpinButton);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitAdjustable } != 0);
    }

    #[test]
    fn traits_search_input() {
        let node = Node::new(Role::SearchInput);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitSearchField } != 0);
    }

    #[test]
    fn traits_disabled() {
        let mut node = Node::new(Role::Button);
        node.set_disabled();
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitNotEnabled } != 0);
    }

    #[test]
    fn traits_selected() {
        let mut node = Node::new(Role::Tab);
        node.set_selected(true);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitSelected } != 0);
    }

    #[test]
    fn traits_selected_false_does_not_set_selected() {
        let mut node = Node::new(Role::Tab);
        node.set_selected(false);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitSelected } == 0);
    }

    #[test]
    fn traits_plain_button_has_no_modifiers() {
        let node = Node::new(Role::Button);
        let t = node_traits(&node);
        assert!(t & unsafe { UIAccessibilityTraitButton } != 0);
        assert!(t & unsafe { UIAccessibilityTraitNotEnabled } == 0);
        assert!(t & unsafe { UIAccessibilityTraitSelected } == 0);
        assert!(t & toggle_button_trait() == 0);
        assert!(t & unsafe { UIAccessibilityTraitUpdatesFrequently } == 0);
        assert!(t & unsafe { UIAccessibilityTraitAllowsDirectInteraction } == 0);
    }

    #[test]
    fn traits_disabled_and_selected_accumulate() {
        let mut node = Node::new(Role::Button);
        node.set_disabled();
        node.set_selected(true);
        let t = node_traits(&node);
        assert!(t & unsafe { UIAccessibilityTraitButton } != 0);
        assert!(t & unsafe { UIAccessibilityTraitNotEnabled } != 0);
        assert!(t & unsafe { UIAccessibilityTraitSelected } != 0);
    }

    #[test]
    fn traits_live_region() {
        let mut node = Node::new(Role::Label);
        node.set_live(Live::Polite);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitUpdatesFrequently } != 0);
    }

    #[test]
    fn traits_live_off_not_updating() {
        let mut node = Node::new(Role::Label);
        node.set_live(Live::Off);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitUpdatesFrequently } == 0);
    }

    #[test]
    fn traits_progress_indicator_updates_frequently() {
        let node = Node::new(Role::ProgressIndicator);
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitUpdatesFrequently } != 0);
    }

    #[test]
    fn traits_combined() {
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(Toggled::False);
        node.set_disabled();
        let t = node_traits(&node);
        assert!(t & unsafe { UIAccessibilityTraitButton } != 0);
        assert!(t & toggle_button_trait() != 0);
        assert!(t & unsafe { UIAccessibilityTraitNotEnabled } != 0);
    }

    #[test]
    fn traits_touch_transparent() {
        let mut node = Node::new(Role::Image);
        node.set_touch_transparent();
        assert!(node_traits(&node) & unsafe { UIAccessibilityTraitAllowsDirectInteraction } != 0);
    }

    #[test]
    fn what_is_pressed_is_a_button_whatever_its_role() {
        let mut row = Node::new(Role::ListItem);
        row.add_action(Action::Click);
        assert!(node_traits(&row) & unsafe { UIAccessibilityTraitButton } != 0);
        let mut field = Node::new(Role::TextInput);
        field.add_action(Action::Click);
        assert!(node_traits(&field) & unsafe { UIAccessibilityTraitButton } == 0);
    }

    #[test]
    fn traits_none_for_group() {
        let node = Node::new(Role::Group);
        assert_eq!(node_traits(&node), unsafe { UIAccessibilityTraitNone });
    }

    // ---- container_type ----

    #[test]
    fn a_table_promises_no_rows_and_columns_to_ask_for() {
        for role in [Role::Table, Role::Grid, Role::TreeGrid, Role::ListGrid] {
            let node = Node::new(role);
            assert_eq!(
                node_container_type(&node),
                UIAccessibilityContainerType::SemanticGroup,
                "role {role:?}",
            );
        }
    }

    #[test]
    fn container_type_list_roles() {
        for role in [Role::List, Role::ListBox, Role::DescriptionList, Role::Tree] {
            let node = Node::new(role);
            assert_eq!(
                node_container_type(&node),
                UIAccessibilityContainerType::List,
                "role {role:?}",
            );
        }
    }

    #[test]
    fn container_type_landmark_roles() {
        for role in [
            Role::Article,
            Role::Banner,
            Role::Complementary,
            Role::ContentInfo,
            Role::Footer,
            Role::Form,
            Role::Main,
            Role::Navigation,
            Role::Region,
            Role::Search,
        ] {
            let node = Node::new(role);
            assert_eq!(
                node_container_type(&node),
                UIAccessibilityContainerType::Landmark,
                "role {role:?}",
            );
        }
    }

    #[test]
    fn container_type_semantic_group_for_group() {
        let node = Node::new(Role::Group);
        assert_eq!(
            node_container_type(&node),
            UIAccessibilityContainerType::SemanticGroup,
        );
    }

    #[test]
    fn container_type_none_for_button() {
        let node = Node::new(Role::Button);
        assert_eq!(
            node_container_type(&node),
            UIAccessibilityContainerType::None,
        );
    }

    // ---- identifier ----

    #[test]
    fn identifier_from_author_id() {
        let mut node = Node::new(Role::Button);
        node.set_author_id("native-btn1");
        assert_eq!(wrapper_identifier(&node), Some("native-btn1".into()));
    }

    #[test]
    fn identifier_absent() {
        let node = Node::new(Role::Button);
        assert!(wrapper_identifier(&node).is_none());
    }
}

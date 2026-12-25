// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use accesskit::{Action, ActionData, CustomAction, Node, NodeId, Role, TreeUpdate};
use objc2::msg_send;
use objc2::runtime::Bool;
use objc2_ui_kit::{
    NSObjectUIAccessibilityAction, NSObjectUIAccessibilityFocus, UIAccessibilityScrollDirection,
};

use crate::accessibility_tree::AccessibilityTree;
use crate::fixtures::*;
use crate::harness::{Test, tests};
use crate::util::*;

const SCROLLER_ID: NodeId = NodeId(9);

pub const TESTS: &[Test] = tests![
    activating_an_element_clicks_it,
    activating_an_element_without_click_is_refused,
    adjustable_elements_increment_and_decrement,
    a_page_turns_the_way_the_reader_asks,
    nothing_scrolls_outside_a_scroller,
    what_the_reader_reaches_is_brought_into_view,
    named_actions_are_performed,
    going_back_is_asked_of_the_view,
];

fn activating_an_element_clicks_it() {
    let (view, actions) = host(settings_tree());
    assert!(unsafe { view.find("Save").accessibilityActivate() });
    assert!(unsafe { view.find("Wi-Fi").accessibilityActivate() });
    assert_eq!(
        actions.take(),
        [
            request(Action::Click, SAVE_ID),
            request(Action::Click, WIFI_ID)
        ]
    );
}

fn activating_an_element_without_click_is_refused() {
    let (view, actions) = host(settings_tree());
    assert!(!unsafe { view.find("Settings").accessibilityActivate() });
    assert!(!unsafe { view.find("Volume").accessibilityActivate() });
    assert_eq!(actions.take(), []);
}

fn adjustable_elements_increment_and_decrement() {
    let (view, actions) = host(settings_tree());
    let volume = view.find("Volume");
    unsafe {
        volume.accessibilityIncrement();
        volume.accessibilityDecrement();
        view.find("Save").accessibilityIncrement();
    }
    assert_eq!(
        actions.take(),
        [
            request(Action::Increment, VOLUME_ID),
            request(Action::Decrement, VOLUME_ID),
        ]
    );
}

fn list_in_a_scroller() -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_children(vec![SCROLLER_ID]);
    let mut scroller = Node::new(Role::GenericContainer);
    scroller.set_clips_children();
    scroller.set_children(vec![SAVE_ID]);
    full_update(vec![
        (ROOT_ID, root),
        (SCROLLER_ID, scroller),
        (SAVE_ID, button("Save")),
    ])
}

fn a_page_turns_the_way_the_reader_asks() {
    let (view, actions) = host(list_in_a_scroller());
    let save = view.find("Save");
    let asked = |direction| {
        assert!(unsafe { save.accessibilityScroll(direction) });
        actions.take()
    };
    for (direction, action) in [
        (UIAccessibilityScrollDirection::Down, Action::ScrollDown),
        (UIAccessibilityScrollDirection::Up, Action::ScrollUp),
        (UIAccessibilityScrollDirection::Left, Action::ScrollRight),
        (UIAccessibilityScrollDirection::Next, Action::ScrollRight),
        (UIAccessibilityScrollDirection::Right, Action::ScrollLeft),
        (UIAccessibilityScrollDirection::Previous, Action::ScrollLeft),
    ] {
        assert_eq!(asked(direction), [request(action, SAVE_ID)]);
    }
}

fn nothing_scrolls_outside_a_scroller() {
    let (view, actions) = host(settings_tree());
    let save = view.find("Save");
    assert!(!unsafe { save.accessibilityScroll(UIAccessibilityScrollDirection::Down) });
    assert_eq!(actions.take(), []);
}

fn what_the_reader_reaches_is_brought_into_view() {
    let (view, actions) = host(settings_tree());
    unsafe { view.find("Save").accessibilityElementDidBecomeFocused() };
    assert_eq!(actions.take(), [request(Action::ScrollIntoView, SAVE_ID)]);
}

fn named_actions_are_performed() {
    let mut root = Node::new(Role::Window);
    root.set_children(vec![SAVE_ID]);
    let mut row = button("Save");
    row.add_action(Action::CustomAction);
    row.set_custom_actions(vec![CustomAction {
        id: 7,
        description: "Delete".into(),
    }]);
    let (view, actions) = host(full_update(vec![(ROOT_ID, root), (SAVE_ID, row)]));
    let row = view.find("Save");
    let named = unsafe { row.accessibilityCustomActions() }.unwrap();
    let delete = unsafe { named.firstObject() }.unwrap();
    assert_eq!(unsafe { delete.name() }.to_string(), "Delete");
    let performed: Bool = unsafe { msg_send![&row, performAccessKitCustomAction: &*delete] };
    assert!(performed.as_bool());
    let mut asked = request(Action::CustomAction, SAVE_ID);
    asked.data = Some(ActionData::CustomAction(7));
    assert_eq!(actions.take(), [asked]);
}

fn going_back_is_asked_of_the_view() {
    let (view, _) = host(settings_tree());
    assert!(unsafe { view.find("Save").accessibilityPerformEscape() });
    assert_eq!(view.escapes(), 1);
}

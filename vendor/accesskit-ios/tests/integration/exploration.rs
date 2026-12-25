// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use accesskit::{Action, Node, NodeId, Rect, Role};
use objc2::ProtocolType;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{CGPoint, CGRect, CGSize, NSObject, NSObjectProtocol, NSString, ns_string};
use objc2_ui_kit::{
    NSObjectUIAccessibility, NSObjectUIAccessibilityContainer, UIAccessibilityContainerType,
    UIAccessibilityIdentification, UIAccessibilityTraitAdjustable, UIAccessibilityTraitButton,
    UIAccessibilityTraitHeader, UIAccessibilityTraitNotEnabled, UIAccessibilityTraits,
};

use crate::accessibility_tree::AccessibilityTree;
use crate::fixtures::*;
use crate::harness::{Test, tests};
use crate::util::*;

pub const TESTS: &[Test] = tests![
    the_view_is_not_an_element,
    the_view_holds_what_is_met_in_order,
    node_properties_are_exposed,
    container_roles_set_the_container_type,
    frames_are_in_screen_points,
    hit_testing_finds_only_elements,
    elements_report_their_parent_as_container,
    a_node_keeps_its_element,
    controls_are_labelled_by_their_hidden_children,
    hidden_nodes_and_generic_containers_are_skipped,
    a_native_view_stands_at_its_place_and_answers_for_itself,
];

fn outline(element: &NSObject, depth: usize, out: &mut Vec<(usize, Option<String>, bool)>) {
    let (label, is_element) = unsafe {
        (
            element.accessibilityLabel(),
            element.isAccessibilityElement(),
        )
    };
    out.push((depth, label.map(|label| label.to_string()), is_element));
    for child in element.children() {
        outline(&child, depth + 1, out);
    }
}

fn visit(element: &NSObject, f: &mut impl FnMut(&NSObject, &[Retained<NSObject>])) {
    let children = element.children();
    f(element, &children);
    for child in &children {
        visit(child, f);
    }
}

fn has_trait(element: &NSObject, value: UIAccessibilityTraits) -> bool {
    let traits = unsafe { element.accessibilityTraits() };
    traits & value == value
}

fn identifier(element: &NSObject) -> Option<Retained<NSString>> {
    assert!(element.conformsToProtocol(<dyn UIAccessibilityIdentification>::protocol().unwrap()));
    let identification: &ProtocolObject<dyn UIAccessibilityIdentification> =
        unsafe { &*(element as *const NSObject).cast() };
    unsafe { identification.accessibilityIdentifier() }
}

fn the_view_is_not_an_element() {
    let (view, _) = host(settings_tree());
    assert!(!unsafe { view.isAccessibilityElement() });
}

fn the_view_holds_what_is_met_in_order() {
    let (view, _) = host(settings_tree());
    let mut actual = Vec::new();
    outline(&view, 0, &mut actual);
    let expected = [
        (0, None, false),
        (1, Some("Settings"), true),
        (1, Some("Options"), false),
        (2, Some("Wi-Fi"), true),
        (2, Some("Volume"), true),
        (1, Some("Save"), true),
    ]
    .map(|(depth, label, is_element)| (depth, label.map(String::from), is_element));
    assert_eq!(actual, expected);
}

fn node_properties_are_exposed() {
    let (view, _) = host(settings_tree());

    let heading = view.find("Settings");
    assert!(has_trait(&heading, unsafe { UIAccessibilityTraitHeader }));
    assert_eq!(
        unsafe { heading.accessibilityLanguage() }.as_deref(),
        Some(ns_string!("fr"))
    );

    let wifi = view.find("Wi-Fi");
    assert!(has_trait(&wifi, unsafe { UIAccessibilityTraitButton }));
    assert!(!has_trait(&wifi, unsafe { UIAccessibilityTraitNotEnabled }));
    assert_eq!(
        unsafe { wifi.accessibilityValue() }.as_deref(),
        Some(ns_string!("1"))
    );

    let volume = view.find("Volume");
    assert!(has_trait(&volume, unsafe {
        UIAccessibilityTraitAdjustable
    }));
    assert_eq!(
        unsafe { volume.accessibilityValue() }.as_deref(),
        Some(ns_string!("50"))
    );

    let save = view.find("Save");
    assert!(has_trait(&save, unsafe { UIAccessibilityTraitButton }));
    assert_eq!(
        unsafe { save.accessibilityValue() }.as_deref(),
        Some(ns_string!("Saves your changes"))
    );
    assert_eq!(
        identifier(&save).as_deref(),
        Some(ns_string!("save-button"))
    );
    assert_eq!(unsafe { save.accessibilityHint() }, None);
}

fn container_roles_set_the_container_type() {
    let containers = [
        (Role::List, UIAccessibilityContainerType::List),
        (Role::Group, UIAccessibilityContainerType::SemanticGroup),
        (Role::Table, UIAccessibilityContainerType::SemanticGroup),
        (Role::Main, UIAccessibilityContainerType::Landmark),
    ];
    let mut root = Node::new(Role::Window);
    let mut nodes = Vec::new();
    for (index, (role, _)) in containers.iter().enumerate() {
        let container_id = NodeId(index as u64 * 2 + 1);
        let button_id = NodeId(index as u64 * 2 + 2);
        let mut container = Node::new(*role);
        container.set_label(format!("{role:?}"));
        container.set_children(vec![button_id]);
        root.push_child(container_id);
        nodes.push((container_id, container));
        nodes.push((button_id, button(&format!("{role:?} item"))));
    }
    nodes.insert(0, (ROOT_ID, root));
    let (view, _) = host(full_update(nodes));
    for (role, expected) in containers {
        let container = view.find(&format!("{role:?}"));
        assert!(!unsafe { container.isAccessibilityElement() }, "{role:?}");
        assert_eq!(
            unsafe { container.accessibilityContainerType(mtm()) },
            expected,
            "{role:?}"
        );
    }
}

fn frames_are_in_screen_points() {
    let (view, _) = host(settings_tree());
    let _window = in_window(&view);
    assert_eq!(view.contentScaleFactor(), SCALE);
    let Rect { x0, y0, x1, y1 } = SAVE_BOUNDS;
    let expected = CGRect::new(
        CGPoint::new(x0 / SCALE, y0 / SCALE),
        CGSize::new((x1 - x0) / SCALE, (y1 - y0) / SCALE),
    );
    assert_eq!(unsafe { view.find("Save").accessibilityFrame() }, expected);
}

fn hit_testing_finds_only_elements() {
    let (view, _) = host(settings_tree());
    let _window = in_window(&view);
    let save = view.find("Save");
    let activation_point = unsafe { save.accessibilityActivationPoint() };
    assert_eq!(view.hit_test(activation_point), Some(save));
    assert_eq!(view.hit_test(CGPoint::new(1.0, 1.0)), None);
}

fn elements_report_their_parent_as_container() {
    let (view, _) = host(settings_tree());
    let view: &NSObject = &view;
    visit(view, &mut |element, children| {
        for child in children {
            assert_eq!(child.container().as_deref(), Some(element), "{child:?}");
        }
    });
}

fn a_node_keeps_its_element() {
    let (view, _) = host(settings_tree());
    assert_eq!(view.find("Volume"), view.find("Volume"));
}

fn controls_are_labelled_by_their_hidden_children() {
    const CHECKBOX_ID: NodeId = NodeId(1);
    const LABEL_ID: NodeId = NodeId(2);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![CHECKBOX_ID]);
    let mut checkbox = Node::new(Role::CheckBox);
    checkbox.add_action(Action::Click);
    checkbox.set_children(vec![LABEL_ID]);
    let mut label = Node::new(Role::Label);
    label.set_value("Accept terms");
    let (view, _) = host(full_update(vec![
        (ROOT_ID, root),
        (CHECKBOX_ID, checkbox),
        (LABEL_ID, label),
    ]));

    let checkbox = view.find("Accept terms");
    assert!(unsafe { checkbox.isAccessibilityElement() });
    assert!(checkbox.children().is_empty());
}

fn hidden_nodes_and_generic_containers_are_skipped() {
    const GENERIC_ID: NodeId = NodeId(1);
    const INSIDE_ID: NodeId = NodeId(2);
    const HIDDEN_ID: NodeId = NodeId(3);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![GENERIC_ID, HIDDEN_ID]);
    let mut generic = Node::new(Role::GenericContainer);
    generic.set_children(vec![INSIDE_ID]);
    let mut hidden = button("Hidden");
    hidden.set_hidden();
    let (view, _) = host(full_update(vec![
        (ROOT_ID, root),
        (GENERIC_ID, generic),
        (INSIDE_ID, button("Inside")),
        (HIDDEN_ID, hidden),
    ]));

    assert_eq!(view.labels(), ["Inside"]);
}

fn a_native_view_stands_at_its_place_and_answers_for_itself() {
    const ABOVE: NodeId = NodeId(1);
    const BELOW: NodeId = NodeId(2);
    let mut root = Node::new(Role::Window);
    root.set_bounds(WINDOW_BOUNDS);
    root.set_children(vec![ABOVE, BELOW]);
    let mut above = button("Back");
    above.set_bounds(Rect::new(0.0, 0.0, 300.0, 150.0));
    let mut below = button("Reload");
    below.set_bounds(Rect::new(0.0, 900.0, 300.0, 1050.0));
    let (view, _) = host(full_update(vec![
        (ROOT_ID, root),
        (ABOVE, above),
        (BELOW, below),
    ]));
    let _window = in_window(&view);
    assert_eq!(view.labels(), ["Back", "Reload"]);

    let mut root = Node::new(Role::Window);
    root.set_bounds(WINDOW_BOUNDS);
    root.set_children(vec![ABOVE]);
    let mut link = button("A link on the page");
    link.set_bounds(Rect::new(0.0, 0.0, 1200.0, 600.0));
    let (page, _) = host(full_update(vec![(ROOT_ID, root), (ABOVE, link)]));
    let frame = CGRect::new(CGPoint::new(0.0, 60.0), CGSize::new(400.0, 200.0));
    unsafe { page.setAccessibilityLabel(Some(ns_string!("The web page"))) };
    page.setFrame(frame);
    unsafe { view.addSubview(&page) };
    assert_eq!(view.labels(), ["Back", "The web page", "Reload"]);
    let object: &NSObject = &page;
    assert_eq!(view.children()[1].as_ref() as *const NSObject, object);
    let there = view.hit_test(CGPoint::new(10.0, 100.0));
    assert_eq!(there, Some(page.find("A link on the page")));

    page.setHidden(true);
    assert_eq!(view.labels(), ["Back", "Reload"]);
}

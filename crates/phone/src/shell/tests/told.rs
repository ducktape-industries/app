//! What a person who hears the screen, or reaches it by keys, is told as it changes: a sheet takes the keys and gives them
//! back, Escape is Back in it, and what failed is said as it comes.
use super::*;
use serde_json::Value;

pub(super) fn told(cx: &mut VisualTestContext) -> Vec<Value> {
    let nodes = cx.update(|window, _| {
        let tree = window.sent_a11y_tree();
        ducktape_host::ax::snapshot("phone", tree.as_ref(), window, true)
    });
    let told = nodes.iter().map(|node| serde_json::to_value(node).unwrap());
    told.collect()
}

pub(super) fn said(node: &Value) -> String {
    let word = |key: &str| node[key].as_str().unwrap_or_default().to_owned();
    format!("{} {}", word("role"), word("name"))
}

pub(super) fn with_the_keys(cx: &mut VisualTestContext) -> String {
    let nodes = told(cx);
    let held = nodes.iter().find(|node| {
        let state = node["state"].as_array();
        state.is_some_and(|state| state.iter().any(|state| state == "focused"))
    });
    held.map(said).unwrap_or_default()
}

/// `key` pressed and let go, as a keyboard does: a button answers as Enter comes up.
pub(super) fn press(key: &str, cx: &mut VisualTestContext) {
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    let keystroke =
        cx.update(|_, cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.update(ducktape_host::render::draw_frame);
}

/// Tab until `sought` has the keys.
pub(super) fn tab_to(sought: &str, cx: &mut VisualTestContext) {
    let mut met = Vec::new();
    while with_the_keys(cx) != sought {
        let here = with_the_keys(cx);
        assert!(met.len() < 80, "no {sought} among {met:?}");
        met.push(here);
        cx.simulate_keystrokes("tab");
        frames(cx);
    }
}

#[gpui_kit::test]
fn a_sheet_takes_the_keys_as_it_comes_and_gives_them_back_as_it_goes(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    click("tab/account", cx);
    cx.simulate_keystrokes("tab");
    frames(cx);
    tab_to("Button Add a workspace…", cx);
    press("enter", cx);
    run_out(cx);
    assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Switch));
    assert_eq!(
        with_the_keys(cx),
        "TextInput Workspace name, link or address",
        "a sheet of one field opens in it"
    );
    let behind = told(cx)
        .iter()
        .any(|node| said(node) == "Button Add a workspace…");
    assert!(!behind, "the page is still read under the sheet");
    for _ in 0..12 {
        cx.simulate_keystrokes("tab");
        frames(cx);
        assert_ne!(with_the_keys(cx), "", "the keys left the sheet");
    }
    cx.simulate_keystrokes("escape");
    run_out(cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    assert_eq!(with_the_keys(cx), "Button Add a workspace…");
}

/// The room shows a sheet while an alert stands over it, the alert goes, then the sheet.
fn a_sheet_comes_under_an_alert(root: &Entity<Root>, cx: &mut VisualTestContext) {
    let one = || in_the_view("one", "One");
    back_swipe::alerted(root, cx);
    run_out(cx);
    back_swipe::room_shows(root, vec![one(), back_swipe::actions()], cx);
    run_out(cx);
    assert!(!with_the_keys(cx).ends_with("Message actions"));
    click("alert/ok", cx);
    run_out(cx);
    assert_eq!(with_the_keys(cx), "Dialog Message actions");
    back_swipe::room_shows(root, vec![one()], cx);
    run_out(cx);
}

#[gpui_kit::test]
fn a_views_sheet_that_came_under_an_alert_takes_the_keys_and_gives_them_back(
    cx: &mut TestAppContext,
) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone(cx);
    back_swipe::in_a_room(&root, cx);
    back_swipe::room_shows(&root, vec![in_the_view("one", "One")], cx);
    run_out(cx);
    a_sheet_comes_under_an_alert(&root, cx);
    tab_to("Button One", cx);
    a_sheet_comes_under_an_alert(&root, cx);
    assert_eq!(with_the_keys(cx), "Button One");
    ducktape_host::contract::testing::touch_first_for_test(false);
}

fn in_the_view(id: &str, name: &str) -> view_wire::Node {
    let mut pressed = view_wire::Interactivity {
        role: Some(gpui_kit::Role::Button),
        on_click: Some(9),
        focusable: true,
        tab_stop: Some(true),
        ..Default::default()
    };
    pressed.aria.label = Some(name.to_owned().into());
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name(id.into())),
        style: ducktape_host::render::test_style(div().w(px(80.)).h(px(look::HIT)).style().clone()),
        interactivity: Some(Box::new(pressed)),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn keys_that_moved_inside_a_view_come_back_to_where_they_were(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    back_swipe::in_a_room(&root, cx);
    let rows = vec![in_the_view("one", "One"), in_the_view("two", "Two")];
    back_swipe::room_shows(&root, rows, cx);
    run_out(cx);
    tab_to("Button One", cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(with_the_keys(cx), "Button Two");
    back_swipe::alerted(&root, cx);
    run_out(cx);
    click("alert/ok", cx);
    run_out(cx);
    assert_eq!(with_the_keys(cx), "Button Two");
}

#[gpui_kit::test]
fn what_failed_is_said_as_it_comes_and_the_keys_stay(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    click("tab/account", cx);
    cx.simulate_keystrokes("tab");
    frames(cx);
    let held = with_the_keys(cx);
    root.read_with(cx, |root, _| root.shared.toast.clone())
        .update(cx, |toast, cx| {
            toast.failed(Phrase::as_is("The node refused it"), cx)
        });
    run_out(cx);
    let alert = told(cx)
        .into_iter()
        .find(|node| node["role"] == "Alert")
        .expect("nothing said it");
    assert_eq!(alert["live"], "assertive");
    let name = alert["name"].as_str().unwrap_or_default();
    assert!(name.contains("The node refused it"), "{name}");
    assert_eq!(with_the_keys(cx), held);
}

#[gpui_kit::test]
fn what_comes_in_place_of_what_had_the_keys_takes_them(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    assert_ne!(with_the_keys(cx), "", "nothing on Home has the keys");
    root.read_with(cx, |root, _| root.shared.screen.clone())
        .update(cx, |screen, cx| screen.set(Screen::Connect, cx));
    run_out(cx);
    cx.simulate_keystrokes("tab");
    frames(cx);
    assert_ne!(with_the_keys(cx), "", "the keyboard is dead on the join");
}

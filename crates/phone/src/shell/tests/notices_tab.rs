//! The Notifications tab: the view that lists the notices this phone holds, seated there, and what it
//! opens. What the list draws is tested with the view (programs `notices-view`), and what it is
//! handed with the host (`runtime::notify::held`).
use super::*;
use ducktape_host::backend::notices_view::NAME as LIST;
use ducktape_host::render::{test_style, view_id};
use ducktape_host::runtime::Intent;
use view_wire as wire;

const ROWS: &str = "a-list";

fn rows() -> wire::Node {
    wire::Node::Container(wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(ROWS.into())),
        style: test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    })
}

/// A view that draws [`rows`] stands in for the list of the network in hand.
pub(super) fn draws_rows(shared: &Shared) {
    let network = &shared.net.network;
    ducktape_host::runtime::seat_drawing_for_test(network, LIST, 280, rows());
}

/// `entry` picked in the list, and opened as that turn of it ends.
pub(super) fn pick(
    entry: impl Into<Arc<Entry>>,
    shared: &Shared,
    stack: &Entity<Stack>,
    cx: &mut VisualTestContext,
) {
    let (program, instance) = list(stack, cx).expect("the list");
    let picked = Intent::OpenHeld(entry.into(), LinkPlace::Here);
    ducktape_host::runtime::intent_for_test(&shared.net.network, program, instance, picked);
    shared.seats.update(cx, |seats, cx| seats.settle(cx));
}

/// A phone on a network that lists [`PROGRAM`], its list as [`draws_rows`] has it.
fn on_a_network(
    cx: &mut TestAppContext,
) -> (Entity<Root>, Entity<Stack>, Shared, &mut VisualTestContext) {
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    draws_rows(&shared);
    ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    run_out(cx);
    (root, stack, shared, cx)
}

fn list(stack: &Entity<Stack>, cx: &mut VisualTestContext) -> Option<(&'static str, u64)> {
    stack.read_with(cx, |stack, _| stack.notices())
}

fn is_titled_by_the_shell(cx: &mut VisualTestContext) -> bool {
    let heard = told::told(cx);
    heard
        .iter()
        .any(|node| told::said(node) == "Heading Notifications")
}

#[gpui_kit::test]
fn the_list_is_seated_ahead_of_the_first_look_and_draws_the_whole_tab(cx: &mut TestAppContext) {
    let (_, stack, _, cx) = on_a_network(cx);
    let seated = list(&stack, cx);
    assert_eq!(seated.map(|(program, _)| program), Some(LIST));
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.try_find(view_id(ROWS)).is_some())
    };
    assert!(!drawn(cx), "drawn on Home");
    click("tab/notifications", cx);
    assert!(drawn(cx));
    assert!(!is_titled_by_the_shell(cx), "two headings");
    assert_eq!(
        list(&stack, cx),
        seated,
        "it began again as it was looked at"
    );
}

#[gpui_kit::test]
fn the_tab_has_its_heading_until_its_list_draws(cx: &mut TestAppContext) {
    let (_, stack, cx) = phone(cx);
    assert_eq!(list(&stack, cx), None, "no program is listed yet");
    click("tab/notifications", cx);
    assert!(list(&stack, cx).is_some());
    assert!(is_titled_by_the_shell(cx));
}

/// As a tapped system notice does, one with no link opens its program.
#[gpui_kit::test]
fn a_notice_picked_in_the_list_opens_over_it(cx: &mut TestAppContext) {
    let (root, stack, shared, cx) = on_a_network(cx);
    click("tab/notifications", cx);
    let seated = list(&stack, cx);
    let entry = Entry {
        program: PROGRAM.into(),
        view: "Test".into(),
        ..Default::default()
    };
    pick(entry, &shared, &stack, cx);
    run_out(cx);
    assert_eq!(top(&stack, cx), Some(PROGRAM));
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert_eq!(list(&stack, cx), seated);
}

#[gpui_kit::test]
fn the_tab_pressed_again_sends_the_list_to_its_top(cx: &mut TestAppContext) {
    use ducktape_host::runtime::{listen_for_routes_for_test, routes_for_test};
    let (_, stack, shared, cx) = on_a_network(cx);
    click("tab/notifications", cx);
    let (program, instance) = list(&stack, cx).expect("the list");
    let network = &shared.net.network;
    listen_for_routes_for_test(network, program, instance);
    click("tab/notifications", cx);
    let routes = routes_for_test(network, program, instance);
    assert_eq!(routes.last().map(String::as_str), Some(""), "{routes:?}");
}

#[gpui_kit::test]
fn each_network_moved_over_to_has_a_list_of_its_own(cx: &mut TestAppContext) {
    let (root, stack, shared, cx) = on_a_network(cx);
    click("tab/notifications", cx);
    let left = list(&stack, cx);
    let there = cx.update(|window, cx| {
        let network = ducktape_host::runtime::Network::new();
        let net = ducktape_host::session::Net::new(&shared.common, network, cx);
        let there = Shared::of(&shared.common, &net);
        root.update(cx, |root, cx| root.move_over(there.clone(), window, cx));
        there
    });
    (there.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    run_out(cx);
    click("tab/notifications", cx);
    let landed = list(&stack, cx);
    assert_ne!(landed, left, "the list of the network left");
    let (_, instance) = landed.expect("a list there");
    let is_there = there
        .seats
        .read_with(cx, |seats, _| seats.seat(instance).is_some());
    assert!(is_there, "it is seated on another network");
}

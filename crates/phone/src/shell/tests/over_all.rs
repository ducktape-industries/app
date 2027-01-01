//! The view the network keeps over every screen: drawn over each, with the presses on it and no other,
//! sent the links to its own places, and out of the way while the person types beneath it.
use super::*;
use ducktape_host::backend::guard;
use ducktape_host::backend::notices_view::NAME as LIST;
use ducktape_host::contract::testing::{TestPerson, insets_for_test};
use ducktape_host::contract::{CheckChosen, CheckWay};
use ducktape_host::render::{test_style, view_id};
use ducktape_host::runtime::{
    declare_for_test, listen_for_routes_for_test, routes_for_test, seat_drawing_for_test,
    seat_started_for_test, slot,
};
use gpui_kit::{Edges, TouchEvent, TouchPhase, WindowInsets, size};
use view_wire as wire;
use view_wire::methods::Capability;

const CIRCLE: &str = "phone-over-all/circle";
const PAGE: &str = "phone-over-all/page";
const SIDEBAR: &str = "phone-over-all/sidebar";

/// A view that draws one button, `name`, where `at` puts it, and nothing beside it.
fn one_button(name: &'static str, at: gpui_kit::Div) -> wire::Node {
    let named = |name: &'static str| Some(wire::ElementIdWire::Name(name.into()));
    let styled = |mut drawn: gpui_kit::Div| test_style(drawn.style().clone());
    let mut button = wire::Interactivity {
        role: Some(gpui_kit::Role::Button),
        focusable: true,
        tab_stop: Some(true),
        on_click: Some(1),
        ..Default::default()
    };
    button.aria.label = Some(name.into());
    wire::Node::Container(wire::ContainerNode {
        id: named("view"),
        style: styled(div().size_full().relative()),
        interactivity: None,
        children: vec![wire::Node::Container(wire::ContainerNode {
            id: named(name),
            style: styled(at.absolute().w(px(48.)).h(px(48.))),
            interactivity: Some(Box::new(button)),
            children: Vec::new(),
        })],
    })
}

/// A view that draws one thing to drag, `name`, in its corner.
fn one_to_drag(name: &'static str) -> wire::Node {
    let named = |name: &'static str| Some(wire::ElementIdWire::Name(name.into()));
    let styled = |mut drawn: gpui_kit::Div| test_style(drawn.style().clone());
    let sized = || div().w(px(48.)).h(px(48.));
    let face = wire::Node::Container(wire::ContainerNode {
        id: named("face"),
        style: styled(sized()),
        interactivity: None,
        children: Vec::new(),
    });
    let dragged = wire::Node::ResizeHandle {
        id: wire::ElementIdWire::Name(name.into()),
        style: styled(sized().absolute().right(px(16.)).bottom(px(16.))),
        interactivity: Default::default(),
        on_press: None,
        on_release: Some(2),
        on_drag: Some(3),
        cursor: None,
        content: Box::new(face),
        hold: None,
    };
    wire::Node::Container(wire::ContainerNode {
        id: named("view"),
        style: styled(div().size_full().relative()),
        interactivity: None,
        children: vec![dragged],
    })
}

fn on_a_network(
    cx: &mut TestAppContext,
) -> (Entity<Root>, Entity<Stack>, Shared, &mut VisualTestContext) {
    let in_the_corner = one_button("circle", div().right(px(16.)).bottom(px(16.)));
    on_a_network_with(in_the_corner, cx)
}

/// A phone on a network that keeps [`CIRCLE`], which draws `drawn`, over every screen.
fn on_a_network_with(
    drawn: wire::Node,
    cx: &mut TestAppContext,
) -> (Entity<Root>, Entity<Stack>, Shared, &mut VisualTestContext) {
    let (root, stack, cx) = phone(cx);
    cx.simulate_resize(size(px(320.), px(640.)));
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let network = &shared.net.network;
    let lines = [("name", "Sidebar"), ("over_all", "@phone-over-all/circle")];
    seat_started_for_test(network, SIDEBAR, &lines);
    seat_drawing_for_test(network, CIRCLE, 320, drawn);
    declare_for_test(network, CIRCLE, &[Capability::Live]);
    for beneath in [PAGE, LIST] {
        let on_the_page = one_button("write", div().left(px(16.)).top(px(16.)));
        seat_drawing_for_test(network, beneath, 280, on_the_page);
    }
    let roles = abi::Roles::from_iter([(slot::ROLE, SIDEBAR)]);
    network.roster().bind(Some(roles));
    let roster = Roster::listing(&[SIDEBAR, CIRCLE, PAGE]);
    (shared.rail).update(cx, |rail, cx| rail.read_off(roster, cx));
    settles(cx);
    (root, stack, shared, cx)
}

fn settles(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        run_out(cx);
    }
}

fn is_drawn(name: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        ducktape_host::render::refresh_and_draw(window, cx);
        window.try_find(view_id(name)).is_some()
    })
}

fn press(name: &str, cx: &mut VisualTestContext) {
    let at = cx.update(|window, _| {
        let button = window.find(view_id(name));
        button.bounds().center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    settles(cx);
}

fn keyboard(up: f32, root: &Entity<Root>, cx: &mut VisualTestContext) {
    insets_for_test(WindowInsets {
        ime: Edges {
            bottom: px(up),
            ..Default::default()
        },
        ..Default::default()
    });
    root.update(cx, |_, cx| cx.notify());
    settles(cx);
}

/// A finger that lands on `name` and leaves it at once.
fn touch(name: &str, cx: &mut VisualTestContext) {
    let position = cx.update(|window, _| window.find(view_id(name)).bounds().center());
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            phase,
            position,
            ..Default::default()
        });
    }
    settles(cx);
}

fn seated(stack: &Entity<Stack>, cx: &mut VisualTestContext) -> u64 {
    let over_all = stack.read_with(cx, |stack, _| stack.over_all());
    let (program, instance) = over_all.expect("a view over every screen");
    assert_eq!(program, CIRCLE);
    instance
}

fn told(instance: u64, shared: &Shared, cx: &mut VisualTestContext) -> OverAll {
    shared.seats.read_with(cx, |seats, cx| {
        let seat = seats.seat(instance).expect("its seat");
        seat.read(cx).placed().over_all
    })
}

#[gpui_kit::test]
fn it_is_drawn_over_every_screen_and_has_the_presses_on_it_alone(cx: &mut TestAppContext) {
    let (root, stack, shared, cx) = on_a_network(cx);
    assert!(is_drawn("circle", cx), "not over Home");
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    assert!(is_drawn("circle", cx), "not over a program");
    let instance = seated(&stack, cx);
    assert_eq!(told(instance, &shared, cx), OverAll::Here { calls: 0 });
    let has_the_keys =
        |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.over_all.has_the_keys());
    press("circle", cx);
    assert!(has_the_keys(cx));
    press("write", cx);
    assert!(!has_the_keys(cx), "the page never had the press");
    assert_eq!(top(&stack, cx), Some(PAGE));
}

#[gpui_kit::test]
fn a_finger_on_what_is_dragged_in_it_lets_it_take_the_keys(cx: &mut TestAppContext) {
    let (root, _, _, cx) = on_a_network_with(one_to_drag("circle"), cx);
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    let home = root.read_with(cx, |root, _| root.over_all.home().clone());
    let may_take_the_keys =
        |cx: &mut VisualTestContext| cx.update(|window, cx| home.may_move_the_keys(window, cx));
    assert!(!may_take_the_keys(cx));
    touch("circle", cx);
    assert!(may_take_the_keys(cx));
    assert!(stays_as_a_field_opens(&root, cx), "gone, its field with it");
    touch("write", cx);
    assert!(!may_take_the_keys(cx), "the touch on it was over");
}

#[gpui_kit::test]
fn a_link_to_a_place_of_its_program_opens_in_it_and_the_screen_stays(cx: &mut TestAppContext) {
    let (root, stack, shared, cx) = on_a_network(cx);
    let network = &shared.net.network;
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    let instance = seated(&stack, cx);
    listen_for_routes_for_test(network, CIRCLE, instance);
    root.update(cx, |root, cx| root.open_at(CIRCLE, "7", cx));
    settles(cx);
    assert_eq!(routes_for_test(network, CIRCLE, instance), ["7"]);
    assert_eq!(top(&stack, cx), Some(PAGE));

    root.update(cx, |root, cx| root.open(CIRCLE, cx));
    settles(cx);
    assert_eq!(
        top(&stack, cx),
        Some(CIRCLE),
        "the program has a page of its own"
    );
    let page = stack.read_with(cx, |stack, _| stack.top_instance());
    let page = page.expect("the program's page");
    assert_eq!(told(page, &shared, cx), OverAll::Elsewhere);
    assert_eq!(seated(&stack, cx), instance);
}

#[gpui_kit::test]
fn it_makes_room_while_the_person_types_on_the_screen_beneath(cx: &mut TestAppContext) {
    let (root, _, _, cx) = on_a_network(cx);
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    press("write", cx);
    keyboard(300., &root, cx);
    assert!(!is_drawn("circle", cx), "over what is typed");
    keyboard(0., &root, cx);
    assert!(is_drawn("circle", cx), "gone with the keyboard");
    press("circle", cx);
    keyboard(300., &root, cx);
    assert!(is_drawn("circle", cx), "gone from under its own keyboard");
    keyboard(0., &root, cx);
}

/// Whether the circle is drawn, with the keyboard up, as a field that is drawn nowhere yet has the keys.
fn stays_as_a_field_opens(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    keyboard(300., root, cx);
    let is_drawn = cx.update(|window, cx| {
        let field = cx.focus_handle();
        field.focus(window, cx);
        ducktape_host::render::refresh_and_draw(window, cx);
        window.try_find(view_id("circle")).is_some()
    });
    keyboard(0., root, cx);
    is_drawn
}

#[gpui_kit::test]
fn it_makes_room_for_a_field_that_a_press_on_the_screen_opens_and_none_of_its_own(
    cx: &mut TestAppContext,
) {
    let (root, _, _, cx) = on_a_network(cx);
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    press("write", cx);
    assert!(!stays_as_a_field_opens(&root, cx), "over the screen's");
    press("circle", cx);
    assert!(stays_as_a_field_opens(&root, cx), "gone, its own with it");
}

#[gpui_kit::test]
fn a_call_in_it_is_said_while_it_makes_room_and_a_press_brings_it_back(cx: &mut TestAppContext) {
    let (root, _, _, cx) = on_a_network_with(ducktape_host::render::in_a_live_room(), cx);
    root.update(cx, |root, cx| root.open(PAGE, cx));
    settles(cx);
    assert!(is_drawn("call", cx));
    assert_eq!(cx.debug_bounds("going-on"), None, "beside the call itself");
    press("write", cx);
    keyboard(300., &root, cx);
    assert!(!is_drawn("call", cx));
    let strip = cx.debug_bounds("going-on");
    let strip = strip.expect("nothing says its call goes on");
    cx.simulate_click(strip.center(), gpui_kit::Modifiers::none());
    settles(cx);
    assert!(is_drawn("call", cx), "the keyboard still hides it");
    assert_eq!(cx.debug_bounds("going-on"), None);
    keyboard(0., &root, cx);

    page_is_covered(true, &root, cx);
    assert!(!is_drawn("call", cx));
    let strip = cx.debug_bounds("going-on");
    let strip = strip.expect("nothing says its call goes on");
    cx.simulate_click(strip.center(), gpui_kit::Modifiers::none());
    settles(cx);
    assert!(is_drawn("call", cx), "the sheet still hides it");
}

fn page_is_covered(is_covered: bool, root: &Entity<Root>, cx: &mut VisualTestContext) {
    let tree = root.read_with(cx, |root, cx| root.seat_on_screen(cx)?.read(cx).tree());
    let tree = tree.expect("the page's tree");
    let mut page = one_button("write", div().left(px(16.)).top(px(16.)));
    if let wire::Node::Container(page) = &mut page {
        page.children.extend(is_covered.then(back_swipe::actions));
    }
    tree.update(cx, |tree, cx| tree.replace(page, &[], cx));
    settles(cx);
}

#[gpui_kit::test]
fn a_sheet_of_the_view_beneath_lies_over_it_as_one_of_the_shells_does(cx: &mut TestAppContext) {
    let (root, stack, shared, cx) = on_a_network(cx);
    let instance = seated(&stack, cx);
    listen_for_routes_for_test(&shared.net.network, CIRCLE, instance);
    let was_drawn = |cx: &mut VisualTestContext| {
        shared.seats.read_with(cx, |seats, cx| {
            let seat = seats.seat(instance).expect("its seat");
            !seat.read(cx).placed().hidden
        })
    };
    type Goes = fn(&mut Root, &mut Context<Root>);
    let screens: [(&str, Goes); 2] = [
        ("a tab's view", |root, cx| {
            root.go_to(Tab::Notifications, cx)
        }),
        ("a program", |root, cx| _ = root.open(PAGE, cx)),
    ];
    for (screen, goes) in screens {
        root.update(cx, goes);
        settles(cx);
        assert!(was_drawn(cx), "{screen}");
        page_is_covered(true, &root, cx);
        assert!(!was_drawn(cx), "{screen}: unheard of");
        assert!(!is_drawn("circle", cx), "{screen}: over the sheet");
        page_is_covered(false, &root, cx);
        assert!(was_drawn(cx), "{screen}: unheard as it went");
        assert!(is_drawn("circle", cx), "{screen}: gone with the sheet");
    }

    page_is_covered(true, &root, cx);
    root.update(cx, |root, cx| root.open_at(CIRCLE, "7", cx));
    settles(cx);
    let nowhere: [&str; 0] = [];
    let routes = routes_for_test(&shared.net.network, CIRCLE, instance);
    assert_eq!(routes, nowhere, "a link that opens where nobody sees it");
    assert_eq!(top(&stack, cx), Some(CIRCLE));
}

#[gpui_kit::test]
fn a_page_that_asks_one_thing_has_its_foot_to_itself(cx: &mut TestAppContext) {
    let person = TestPerson::checked_by(CheckWay::Face);
    let (root, _stack, _shared, cx) = on_a_network(cx);
    root.update(cx, |root, cx| root.show_checks(cx));
    settles(cx);
    assert!(!is_drawn("circle", cx), "it lies on the page's answer");

    person.chose(CheckChosen {
        way: CheckWay::Face,
        passcode_approves: true,
        at_open: Some(true),
    });
    guard::look_again();
    settles(cx);
    assert!(is_drawn("circle", cx), "the page asks nothing any more");
}

#[gpui_kit::test]
fn a_link_followed_on_a_page_that_asks_one_thing_opens_where_it_is_seen(cx: &mut TestAppContext) {
    let _person = TestPerson::checked_by(CheckWay::Face);
    let (root, stack, shared, cx) = on_a_network(cx);
    let instance = seated(&stack, cx);
    listen_for_routes_for_test(&shared.net.network, CIRCLE, instance);
    root.update(cx, |root, cx| root.show_checks(cx));
    settles(cx);
    root.update(cx, |root, cx| root.open_at(CIRCLE, "7", cx));
    settles(cx);
    let nowhere: [&str; 0] = [];
    let routes = routes_for_test(&shared.net.network, CIRCLE, instance);
    assert_eq!(routes, nowhere, "it went to the view the page hides");
    assert_eq!(top(&stack, cx), Some(CIRCLE));
    let page = root.read_with(cx, |root, cx| root.page(cx));
    assert!(page != Page::Check, "the page stays over it");
}

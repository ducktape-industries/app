use super::*;
use ducktape_host::backend::notices_view::NAME as LIST;
use ducktape_host::locale::Phrase;
use ducktape_host::runtime::{listen_for_routes_for_test, routes_for_test, take_route};
use gpui_kit::{Bounds, Modifiers, Pixels};
use view_wire::methods::Capability;

const CALL: &str = "phone-going-on-call";
const OTHER: &str = "phone-going-on-other";

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(ducktape_host::render::draw_frame);
    cx.debug_bounds(id)
}

fn header(cx: &mut VisualTestContext) -> Pixels {
    let networks = drawn("home/networks", cx).expect("Home is not on screen");
    networks.top()
}

fn in_a_call(root: &Entity<Root>, cx: &mut VisualTestContext) -> u64 {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let network = &shared.net.network;
    let live = ducktape_host::render::in_a_live_room();
    ducktape_host::runtime::seat_drawing_for_test(network, CALL, 320, live);
    ducktape_host::runtime::declare_for_test(network, CALL, &[Capability::Live]);
    let call = root.update(cx, |root, cx| root.open(CALL, cx));
    run_out(cx);
    let listed = Roster::listing(&[CALL, OTHER]);
    shared.rail.update(cx, |rail, cx| rail.read_off(listed, cx));
    run_out(cx);
    call
}

fn leave(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
}

fn press(at: Bounds<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_click(at.center(), Modifiers::default());
    run_out(cx);
}

#[gpui_kit::test]
fn a_call_left_is_said_on_every_screen_and_one_press_goes_back_to_it(cx: &mut TestAppContext) {
    let (root, stack, cx) = phone(cx);
    run_out(cx);
    let at_first = header(cx);
    let call = in_a_call(&root, cx);
    assert_eq!(drawn("going-on", cx), None, "over the call itself");
    leave(&root, cx);
    let strip = drawn("going-on", cx).expect("nothing says the call goes on");
    assert_eq!(header(cx), at_first + strip.size.height);
    type Goes = fn(&mut Root, &mut Context<Root>);
    let places: [(&str, Goes); 4] = [
        ("a tab", |root, cx| root.go_to(Tab::Account, cx)),
        ("another program", |root, cx| _ = root.open(OTHER, cx)),
        ("a page of the shell's", |root, cx| {
            root.show_about(OTHER, cx)
        }),
        ("the call's own page", |root, cx| root.show_about(CALL, cx)),
    ];
    for (place, goes) in places {
        root.update(cx, goes);
        run_out(cx);
        let strip = drawn("going-on", cx).unwrap_or_else(|| panic!("{place} hides the call"));
        press(strip, cx);
        let seen = stack.read_with(cx, |stack, _| stack.top_seat());
        assert_eq!(seen, Some((CALL, call)), "pressed over {place}");
        let page = root.read_with(cx, |root, cx| root.page(cx));
        assert_eq!(page.instance(), Some(call), "pressed over {place}");
        assert_eq!(drawn("going-on", cx), None, "back from {place}");
        leave(&root, cx);
    }
}

#[gpui_kit::test]
fn a_call_in_the_view_of_a_tab_is_said_on_the_others_and_gone_back_to(cx: &mut TestAppContext) {
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let network = &shared.net.network;
    let live = ducktape_host::render::in_a_live_room();
    ducktape_host::runtime::seat_drawing_for_test(network, LIST, 280, live);
    ducktape_host::runtime::declare_for_test(network, LIST, &[Capability::Live]);
    let listed = Roster::listing(&[OTHER]);
    shared.rail.update(cx, |rail, cx| rail.read_off(listed, cx));
    run_out(cx);
    click("tab/notifications", cx);
    assert_eq!(drawn("going-on", cx), None, "over the call itself");
    let list = stack.read_with(cx, |stack, _| stack.notices());
    let (_, instance) = list.expect("the tab's view");
    let by_the_tab = take_route(network, LIST, instance);
    assert_eq!(by_the_tab.as_deref(), Some(""));
    listen_for_routes_for_test(network, LIST, instance);
    click("tab/home", cx);
    let strip = drawn("going-on", cx).expect("nothing says the tab's call goes on");
    press(strip, cx);
    let page = root.read_with(cx, |root, cx| root.page(cx));
    assert_eq!(page, Page::Root(Tab::Notifications));
    assert_eq!(drawn("going-on", cx), None);
    let routes = routes_for_test(network, LIST, instance);
    assert!(
        routes.is_empty(),
        "sent elsewhere than the call: {routes:?}"
    );
}

#[gpui_kit::test]
fn a_form_over_every_page_says_the_call_goes_on_and_is_left_by_its_own_way_out(
    cx: &mut TestAppContext,
) {
    let (root, stack, cx) = phone(cx);
    let call = in_a_call(&root, cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let form = Screen::Account {
        step: ducktape_host::session::AccountStep::Name,
    };
    (shared.screen).update(cx, |screen, cx| screen.set(form, cx));
    run_out(cx);
    let strip = drawn("going-on", cx).expect("the form hides the call");
    press(strip, cx);
    let stands = (shared.screen).read_with(cx, |screen, _| *screen.get());
    assert_eq!(stands, form, "the press left the form");
    (shared.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    run_out(cx);
    let seen = stack.read_with(cx, |stack, _| stack.top_seat());
    assert_eq!(seen, Some((CALL, call)));
    assert_eq!(drawn("going-on", cx), None, "over the call itself");
}

#[gpui_kit::test]
fn what_failed_stands_under_what_goes_on_and_the_page_under_both(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    run_out(cx);
    let at_first = header(cx);
    in_a_call(&root, cx);
    leave(&root, cx);
    let toast = root.read_with(cx, |root, _| root.shared.toast.clone());
    toast.update(cx, |toast, cx| toast.failed(Phrase::as_is("No answer"), cx));
    cx.run_until_parked();
    run_out(cx);
    let strip = drawn("going-on", cx).expect("the failure hides the call");
    let notice = drawn("notice", cx).expect("the call hides the failure");
    assert_eq!(notice.top(), strip.bottom());
    let both = strip.size.height + notice.size.height;
    assert_eq!(header(cx), at_first + both);
}

#[gpui_kit::test]
fn a_view_that_stopped_out_of_sight_is_not_said_to_go_on(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let call = in_a_call(&root, cx);
    leave(&root, cx);
    assert!(drawn("going-on", cx).is_some());
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::fault_for_test(&shared.net.network, CALL, call);
    cx.run_until_parked();
    run_out(cx);
    assert_eq!(drawn("going-on", cx), None);
}

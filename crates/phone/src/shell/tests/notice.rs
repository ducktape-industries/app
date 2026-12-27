use super::*;
use ducktape_host::contract::testing::insets_for_test;
use ducktape_host::locale::Phrase;
use ducktape_host::render::{test_style, view_id};
use gpui_kit::{Bounds, Edges, Modifiers, Pixels, WindowInsets, size};
use view_wire as wire;

const SAID: &str = "Nothing answered at Dachshund (dachspond.byeongsu.dev). Check the address, and \
                    that the node is up and reachable from this phone's network.";
const NARROWEST: Pixels = px(320.);
const TALL: Pixels = px(640.);
const STATUS_BAR: Pixels = px(62.);
const HOME_INDICATOR: Pixels = px(34.);
const KEYBOARD: Pixels = px(302.);
const TILE: &str = "home/phone-root-test";

fn narrow(keyboard: Pixels, cx: &mut VisualTestContext) {
    insets_for_test(WindowInsets {
        safe_area: Edges {
            top: STATUS_BAR,
            bottom: HOME_INDICATOR,
            ..Default::default()
        },
        ime: Edges {
            bottom: keyboard,
            ..Default::default()
        },
        ..Default::default()
    });
    cx.simulate_resize(size(NARROWEST, TALL));
    run_out(cx);
}

fn say(root: &Entity<Root>, said: &str, cx: &mut VisualTestContext) {
    let toast = root.read_with(cx, |root, _| root.shared.toast.clone());
    toast.update(cx, |toast, cx| {
        toast.failed(Phrase::as_is(said.to_owned()), cx)
    });
    cx.run_until_parked();
    run_out(cx);
}

fn say_done(shared: &Shared, cx: &mut VisualTestContext) {
    let said = "The new device is on your account.";
    shared.toast.update(cx, |toast, cx| {
        toast.done(Phrase::as_is(said.to_owned()), cx)
    });
    cx.run_until_parked();
    run_out(cx);
}

fn composer(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    for _ in 0..4 {
        run_out(cx);
    }
    cx.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
        window.find(view_id("composer")).bounds()
    })
}

fn bounds(id: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(ducktape_host::render::draw_frame);
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not drawn"))
}

fn part(id: &str, style: gpui_kit::StyleRefinement, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(id.to_owned().into())),
        style: test_style(style),
        interactivity: Default::default(),
        children,
    })
}

fn thread() -> wire::Node {
    let messages = part("messages", div().w_full().flex_1().style().clone(), vec![]);
    let composer = part(
        "composer",
        div().w_full().h(px(90.)).style().clone(),
        vec![],
    );
    part(
        "thread",
        div().size_full().flex().flex_col().style().clone(),
        vec![messages, composer],
    )
}

/// The words lie whole within the narrowest phone, on as many lines as they need, and the view's
/// composer lies whole between them and the keyboard, whether or not that is up.
#[gpui_kit::test]
fn a_long_notice_is_read_whole_and_meets_no_composer(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_drawing_for_test(&shared.net.network, PROGRAM, 320, thread());
    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    for keyboard in [px(0.), KEYBOARD] {
        shared.toast.update(cx, |toast, cx| toast.dismiss(cx));
        narrow(keyboard, cx);
        let before = composer(cx);
        assert_eq!(before.bottom(), TALL - keyboard.max(HOME_INDICATOR));
        say(&root, "No", cx);
        let one_line = bounds("notice/words", cx).size.height;
        say(&root, SAID, cx);
        let after = composer(cx);
        let (notice, words) = (bounds("notice", cx), bounds("notice/words", cx));
        assert!(words.size.height > one_line * 2., "{words:?} is cut short");
        assert!(
            words.left() >= px(0.) && words.right() <= NARROWEST,
            "{words:?}"
        );
        assert!(notice.top() >= STATUS_BAR, "{notice:?}");
        assert_eq!(
            (notice.top(), notice.bottom()),
            (words.top(), words.bottom())
        );
        assert!(
            notice.bottom() <= after.top(),
            "{notice:?} is over {after:?}"
        );
        assert_eq!(after, before, "the notice moved the composer");
    }
}

/// The tabs, what is under the header and the join screens all end where the notice begins, and
/// its cross takes it down and gives the room back.
#[gpui_kit::test]
fn a_notice_takes_room_on_every_page_and_gives_it_back(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    narrow(px(0.), cx);
    let (header, tab) = (bounds("home/networks", cx), bounds("tab/home", cx));
    say(&root, SAID, cx);
    let notice = bounds("notice", cx);
    assert_eq!(
        bounds("home/networks", cx).top(),
        header.top() + notice.size.height
    );
    assert_eq!(bounds("tab/home", cx), tab);

    root.update(cx, |root, cx| root.show(Sheet::Switch, cx));
    run_out(cx);
    let cross = bounds("notice/dismiss", cx);
    assert!(cross.right() <= NARROWEST && cross.size.height >= px(look::HIT));
    cx.simulate_click(cross.center(), Modifiers::none());
    run_out(cx);
    assert!(cx.debug_bounds("notice").is_none(), "its cross is covered");
    root.update(cx, |root, cx| root.close_sheet(cx));
    run_out(cx);
    assert_eq!(bounds("home/networks", cx), header);

    let shared = root.read_with(cx, |root, _| root.shared.clone());
    shared
        .screen
        .update(cx, |screen, cx| screen.set(Screen::Connect, cx));
    run_out(cx);
    let connect = bounds("join/connect", cx);
    say(&root, SAID, cx);
    let notice = bounds("notice", cx);
    assert!(notice.bottom() <= bounds("join/connect", cx).top());
    assert!(connect.top() <= bounds("join/connect", cx).top());
}

#[gpui_kit::test]
fn what_was_done_lies_over_the_foot_clear_of_a_bar_there_and_moves_nothing(
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_drawing_for_test(&shared.net.network, PROGRAM, 320, thread());
    root.update(cx, |root, cx| root.open(PROGRAM, cx));
    narrow(KEYBOARD, cx);
    let before = composer(cx);
    say_done(&shared, cx);
    let passing = bounds("notice/passing", cx);
    let header = STATUS_BAR + px(look::HEADER);
    let bar = TALL - KEYBOARD - px(look::TAB_BAR);
    assert!(
        passing.top() >= header && passing.left() >= px(0.) && passing.right() <= NARROWEST,
        "{passing:?}"
    );
    assert!(
        passing.bottom() < bar && passing.bottom() > header + (bar - header) / 2.,
        "{passing:?} is not at the foot, above {bar:?}"
    );
    assert_eq!(composer(cx), before);
    assert!(cx.debug_bounds("notice").is_none());
}

/// A press on what was done reaches what is under it.
#[gpui_kit::test]
fn what_was_done_takes_no_press(cx: &mut TestAppContext) {
    let (root, stack, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(ducktape_host::runtime::Roster::listing(&[PROGRAM]), cx)
    });
    narrow(px(0.), cx);
    let foot = bounds(TILE, cx).bottom();
    cx.simulate_resize(size(NARROWEST, foot + px(look::TAB_BAR) + HOME_INDICATOR));
    run_out(cx);
    say_done(&shared, cx);
    let (passing, tile) = (bounds("notice/passing", cx), bounds(TILE, cx));
    let over = passing.intersect(&tile);
    assert!(!over.is_empty(), "{passing:?} is not over {tile:?}");
    cx.simulate_click(over.center(), Modifiers::none());
    run_out(cx);
    assert_eq!(top(&stack, cx), Some(PROGRAM), "the notice took the press");
}

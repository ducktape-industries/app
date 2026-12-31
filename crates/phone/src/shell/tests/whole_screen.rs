//! A view's modal marked the whole screen: under the clock and the home bar, the clock's colour its
//! own while it is up, and two fingers over it heard. A page that ends in a list goes on under the
//! home bar too, and never under the keyboard, with which it goes up and down.
use super::*;
use ducktape_host::contract::testing::{
    insets_for_test, tells_the_keyboard_ahead_for_test, touch_first_for_test,
};
use ducktape_host::render::{test_style, view_id};
use gpui_kit::{Bounds, Edges, WindowInsets, size};
use view_wire as wire;

const PHOTO: &str = "phone-photo-test";

fn named(id: &str) -> wire::ElementIdWire {
    wire::ElementIdWire::Name(id.into())
}

fn photo(dark: bool) -> wire::Node {
    let filling = || test_style(div().size_full().style().clone());
    let node = |id: &str, interactivity: wire::Interactivity, children| {
        wire::Node::Container(wire::ContainerNode {
            id: Some(named(id)),
            style: filling(),
            interactivity: Some(Box::new(interactivity)),
            children,
        })
    };
    let photo = wire::Interactivity {
        on_pinch: Some(9),
        full_bleed: Some(wire::FullBleed { dark }),
        ..Default::default()
    };
    let overlay = wire::Node::Overlay {
        id: named("whole"),
        label: None,
        on_dismiss: None,
        children: vec![
            node("under", Default::default(), Vec::new()),
            node("photo", photo, Vec::new()),
        ],
        style: filling(),
    };
    node("view", Default::default(), vec![overlay])
}

#[gpui_kit::test]
fn a_photo_goes_to_the_screens_edges_and_the_clock_is_its_own_until_it_is_left(
    cx: &mut TestAppContext,
) {
    touch_first_for_test(true);
    insets_for_test(WindowInsets {
        safe_area: Edges {
            top: px(62.),
            bottom: px(34.),
            ..Default::default()
        },
        ..Default::default()
    });
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(size(px(320.), px(640.)));
    let themes = cx.update(|_, cx| gpui_kit::component::Theme::global(cx).is_dark());
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let frame = wire::Frame {
        root: Some(photo(!themes)),
        ..Default::default()
    };
    ducktape_host::runtime::seat_ticking_for_test(&shared.net.network, PHOTO, 320, &[frame]);
    run_out(cx);
    let bars = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.dark_bars);
    assert_eq!(bars(cx), Some(themes));
    root.update(cx, |root, cx| root.open(PHOTO, cx));
    for _ in 0..4 {
        run_out(cx);
    }
    let drawn = cx.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
        window.find(view_id("photo")).bounds()
    });
    let screen = Bounds::new(point(px(0.), px(0.)), size(px(320.), px(640.)));
    assert_eq!(drawn, screen);
    assert_eq!(swipe::published().pinched, [screen]);
    run_out(cx);
    assert_eq!(bars(cx), Some(!themes));
    root.update(cx, |root, cx| root.back(cx));
    for _ in 0..4 {
        run_out(cx);
    }
    assert!(swipe::published().pinched.is_empty());
    assert_eq!(bars(cx), Some(themes));
    insets_for_test(WindowInsets::default());
    touch_first_for_test(false);
}

fn list_page() -> wire::Node {
    let node = |id: &str, mut style: gpui_kit::Div, children| {
        wire::Node::Container(wire::ContainerNode {
            id: Some(named(id)),
            style: test_style(style.style().clone()),
            interactivity: None,
            children,
        })
    };
    let row = |at: usize| {
        node(
            &format!("row-{at}"),
            div().h(px(40.)).flex_none(),
            Vec::new(),
        )
    };
    let mut list = div().flex_1().min_h_0().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let mut list = node("list", list, (0..40).map(row).collect());
    if let wire::Node::Container(wire::ContainerNode { interactivity, .. }) = &mut list {
        interactivity.get_or_insert_default().aria.label = Some("Rows".into());
    }
    node("view", div().size_full().flex().flex_col(), vec![list])
}

/// A phone that shows a page which ends in a list.
fn on_a_list(cx: &mut TestAppContext) -> (Entity<Root>, &mut VisualTestContext) {
    const LISTED: &str = "phone-list-test";
    touch_first_for_test(true);
    insets_for_test(with_the_keyboard(0.));
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(size(px(320.), px(640.)));
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let frame = wire::Frame {
        root: Some(list_page()),
        ..Default::default()
    };
    ducktape_host::runtime::seat_ticking_for_test(&shared.net.network, LISTED, 320, &[frame]);
    run_out(cx);
    root.update(cx, |root, cx| root.open(LISTED, cx));
    rests(cx);
    (root, cx)
}

fn with_the_keyboard(up: f32) -> WindowInsets {
    WindowInsets {
        safe_area: Edges {
            top: px(62.),
            bottom: px(34.),
            ..Default::default()
        },
        ime: Edges {
            bottom: px(up),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn keyboard_goes_to(up: f32, root: &Entity<Root>, cx: &mut VisualTestContext) {
    insets_for_test(with_the_keyboard(up));
    root.update(cx, |_, cx| cx.notify());
    frames(cx);
}

fn rests(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        run_out(cx);
    }
}

fn list_ends(cx: &mut VisualTestContext) -> f32 {
    cx.update(|window, cx| {
        ducktape_host::render::refresh_and_draw(window, cx);
        f32::from(window.find(view_id("list")).bounds().bottom())
    })
}

#[gpui_kit::test]
fn a_page_that_ends_in_a_list_goes_on_under_the_home_bar_and_not_the_keyboard(
    cx: &mut TestAppContext,
) {
    let (root, cx) = on_a_list(cx);
    assert_eq!(list_ends(cx), 640.);
    for (up, ends) in [(300., 340.), (0., 640.)] {
        keyboard_goes_to(up, &root, cx);
        rests(cx);
        assert_eq!(list_ends(cx), ends);
    }
    insets_for_test(WindowInsets::default());
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_goes_up_and_down_with_a_keyboard_told_ahead(cx: &mut TestAppContext) {
    tells_the_keyboard_ahead_for_test(true);
    let (root, cx) = on_a_list(cx);
    let on_the_way = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(motion::idiom().sheet.duration / 8);
        frames(cx);
        list_ends(cx)
    };
    keyboard_goes_to(300., &root, cx);
    let (first, then) = (on_the_way(cx), on_the_way(cx));
    assert!(
        640. > first && first > then && then > 340.,
        "{first} {then}"
    );
    keyboard_goes_to(0., &root, cx);
    let back = on_the_way(cx);
    assert!(
        then < back && back < 640.,
        "it turned from {then} to {back}"
    );
    rests(cx);
    assert_eq!(list_ends(cx), 640.);
    assert_eq!(frames(cx), 0, "a frame asked for after it came to rest");

    insets_for_test(with_the_keyboard(160.));
    cx.simulate_resize(size(px(640.), px(320.)));
    assert_eq!(
        list_ends(cx),
        160.,
        "a screen that was turned stands at once"
    );
    insets_for_test(WindowInsets::default());
    touch_first_for_test(false);
    tells_the_keyboard_ahead_for_test(false);
}

#[gpui_kit::test]
fn a_page_is_at_once_over_what_a_keyboard_covers_by_now(cx: &mut TestAppContext) {
    let (root, cx) = on_a_list(cx);
    for (up, ends) in [(120., 520.), (300., 340.), (0., 640.)] {
        keyboard_goes_to(up, &root, cx);
        assert_eq!(list_ends(cx), ends);
    }
    insets_for_test(WindowInsets::default());
    touch_first_for_test(false);
}

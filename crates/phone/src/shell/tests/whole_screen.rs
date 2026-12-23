//! A view's modal marked the whole screen: under the clock and the home bar, the clock's colour its
//! own while it is up, and two fingers over it heard.
use super::*;
use ducktape_host::contract::testing::{insets_for_test, touch_first_for_test};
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

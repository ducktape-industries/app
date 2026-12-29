//! What floats from a node (a menu, a dialog, a sheet) is drawn over the whole view, and is in that node
//! all the same: the keys in it are in the node, and each of them goes up through it.
use super::consumed_keys::{focus, press};
use super::embedded::{framed_in, page_with_frame, sharing_its_layer};
use super::keys::{NEAR, Shown, acts};
use super::*;

const HEARS: u32 = 8;

fn page(rows: usize, floats: Option<wire::Node>) -> wire::Node {
    let title = (0..rows).map(|row| text(&format!("row-{row}"), "Row"));
    let field = input("Words", false, false);
    let mut line = container("line", [field].into_iter().chain(floats));
    let hears = acts(&mut line);
    hears.on_focus_within = Some(NEAR);
    hears.on_key_down = Some(HEARS);
    let elsewhere = button("elsewhere", "Elsewhere");
    container("page", [container("title", title), line, elsewhere])
}

fn menu() -> wire::Node {
    let mut menu = container("menu", [button("bold", "Bold")]);
    acts(&mut menu).occlude = true;
    wire::Node::Deferred {
        priority: 1,
        content: Box::new(menu),
    }
}

fn dialog(label: &str, holds: wire::Node) -> wire::Node {
    wire::Node::Overlay {
        id: named_id("dialog"),
        label: Some(label.into()),
        style: crate::render::plain_style(),
        on_dismiss: None,
        children: vec![container("base", []), container("card", [holds])],
    }
}

fn sheet(holds: wire::Node) -> wire::Node {
    wire::Node::Sheet {
        id: named_id("sheet"),
        label: Some("Style".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        docks_below: None,
        child: Box::new(container("card", [holds])),
    }
}

/// Of each press the line heard, whether the keys were on something in it.
fn inside(events: &RefCell<Vec<wire::Event>>) -> Vec<bool> {
    let heard = events.take().into_iter().filter_map(|event| match event {
        wire::Event::KeyDown {
            handler: HEARS,
            event,
            ..
        } => Some(event.inside),
        _ => None,
    });
    heard.collect()
}

#[gpui_kit::test]
fn the_keys_in_what_floats_from_a_node_are_in_the_node(cx: &mut gpui_kit::TestAppContext) {
    let bold = || button("bold", "Bold");
    let floats: [(wire::Node, &[&str]); 5] = [
        (menu(), &["menu", "bold"]),
        (dialog("", bold()), &["dialog", "card", "bold"]),
        (dialog("Style", bold()), &["dialog", "card", "bold"]),
        (dialog("Style", menu()), &["dialog", "card", "menu", "bold"]),
        (sheet(bold()), &["sheet", "card", "bold"]),
    ];
    for (floats, on_it) in floats {
        let on_it = [&["page", "line"][..], on_it].concat();
        let at = on_it.join("/");
        let mut shown = Shown::new(page(0, None), cx);
        shown.focus(&["page", "line", "i"]);
        assert_eq!(shown.said(), [true]);
        shown.becomes(page(0, Some(floats)));
        shown.focus(&on_it);
        assert_eq!(shown.keys(), Some(at.clone()));
        assert!(shown.said().is_empty(), "{at} is in the line");
        let (events, _heard) = emitted(&shown.tree, &mut shown.native);
        press(&mut shown.native, "x");
        assert_eq!(inside(&events), [true], "a key at {at} goes up the line");
        shown.focus(&["page", "elsewhere"]);
        assert_eq!(shown.said(), [false], "{at} was left with the line");
    }
}

#[gpui_kit::test]
fn a_press_on_what_floats_from_a_node_leaves_the_keys_in_the_node(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(page(0, Some(menu())), cx);
    shown.focus(&["page", "line", "i"]);
    assert_eq!(shown.said(), [true]);
    let on_the_menu = gpui_kit::point(px(10.), px(10.));
    (shown.native).simulate_click(on_the_menu, gpui_kit::Modifiers::none());
    shown.drawn();
    assert_eq!(shown.keys().as_deref(), Some("page/line/menu/bold"));
    assert!(shown.said().is_empty(), "the menu is in the line");
}

#[gpui_kit::test]
fn what_floats_from_a_node_stays_in_it_as_the_rest_of_the_view_is_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(page(0, Some(menu())), cx);
    shown.focus(&["page", "line", "menu", "bold"]);
    assert_eq!(shown.said(), [true]);
    let (events, _heard) = emitted(&shown.tree, &mut shown.native);
    for rows in [3, 0, 5] {
        shown.becomes(page(rows, Some(menu())));
        shown.drawn();
        press(&mut shown.native, "x");
        assert_eq!(inside(&events), [true], "{rows} rows above it");
    }
    assert!(shown.said().is_empty());
    shown.focus(&["page", "elsewhere"]);
    assert_eq!(shown.said(), [false]);
}

#[gpui_kit::test]
fn what_floats_from_a_node_in_a_frame_is_in_it_whoever_draws_it(cx: &mut gpui_kit::TestAppContext) {
    let around = || page_with_frame(10., 10.);
    for (name, around) in [
        ("floats-in-its-frame", around()),
        ("floats-over-its-page", sharing_its_layer(around())),
    ] {
        let network = crate::runtime::Network::new();
        let drawing = page(0, Some(menu()));
        let (_, inner, mut native) = framed_in(&network, cx, name, drawing, around);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        let (events, _heard) = emitted(&inner, &mut native);
        focus(&inner, &["page", "line", "i"], &mut native);
        focus(&inner, &["page", "line", "menu", "bold"], &mut native);
        native.run_until_parked();
        let told: Vec<bool> = (events.borrow().iter())
            .filter_map(|event| match event {
                wire::Event::FocusWithin { within, .. } => Some(*within),
                _ => None,
            })
            .collect();
        assert_eq!(told, [true], "{name}");
        press(&mut native, "x");
        assert_eq!(inside(&events), [true], "{name}");
    }
}
